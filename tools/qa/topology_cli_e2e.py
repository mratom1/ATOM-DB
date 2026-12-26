"""Real two-process signed partition provisioning and routing. Disposable loopback only."""
import argparse
import hashlib
import os
import pathlib
import select
import subprocess
import tempfile
from distributed_client_e2e import run, stop

ROOT = pathlib.Path(__file__).resolve().parents[2]
def provision(root, name, cli, server, ca, ca_key):
    p=root/name;p.mkdir()
    db,pw,account,der,pub,users,key,cert,csr,ext,audit,cfg=[p/x for x in
        ("data.atomdb","db.pw","account.pw","account.der","account.pub","users","tls.key","tls.pem","tls.csr","tls.ext","audit","node.conf")]
    pw.write_bytes(b"temporary storage password");account.write_bytes(b"temporary account password")
    run(cli,"--encrypted",pw,"create",db)
    ident=run(server,"identity-raw",db,pw)[0].decode().strip()
    run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",der)
    run(server,"key-public",der,pub);run(server,"users-create-key",users,ident,"writer","writer",account,pub)
    host=name+".local"
    run("openssl","req","-new","-newkey","ML-DSA-65","-nodes","-subj",f"/CN={host}","-keyout",key,"-out",csr)
    ext.write_text(f"subjectAltName=DNS:{host}\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\n")
    run("openssl","x509","-req","-in",csr,"-CA",ca,"-CAkey",ca_key,"-CAcreateserial","-days","2","-extfile",ext,"-out",cert)
    pin=hashlib.blake2b(run("openssl","x509","-in",cert,"-outform","DER")[0]).hexdigest()
    return dict(db=db,pw=pw,account=account,der=der,users=users,key=key,cert=cert,audit=audit,cfg=cfg,id=ident,pin=pin,host=host)
def serve_args(server,n):
    return [server,"serve",n["db"],n["pw"],n["users"],n["cert"],n["key"],n["audit"],"127.0.0.1:0","--require-owner-keys","--strict-pq-certs"]
def start(server,n,manifest):
    if n["audit"].exists():
        n["segment"]=n.get("segment",0)+1
        n["audit"]=n["db"].parent/("audit."+str(n["segment"]))
    proc=subprocess.Popen([str(x) for x in (*serve_args(server,n),"--partition-topology",*manifest)],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    try:
        if not select.select([proc.stdout],[],[],30)[0]:raise RuntimeError("startup timeout")
        line=proc.stdout.readline()
        if "listening at" not in line:
            raise RuntimeError(f"server did not start: {line!r} {proc.stderr.read()[-1000:]}")
        addr=next(s for s in line.split() if s.startswith("127.0.0.1:"))
        n["addr"]=addr
        n["cfg"].write_text(f'{n["id"]}\n{addr}\n{n["host"]}\n../ca.pem\n{n["pin"]}\nwriter\naccount.pw\naccount.der\n')
        return proc
    except BaseException:
        stop(proc);raise
def direct(server,n,ca,command,k,*args,ok=True):
    return run(server,"--strict-pq-certs","--key-login",n["id"],n["der"],command,n["addr"],n["host"],ca,"writer",n["account"],k,*args,ok=ok)[0]
def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--cli",type=pathlib.Path,default=ROOT/"target/release/atomdb")
    parser.add_argument("--server",type=pathlib.Path,default=ROOT/"target/release/atomdb-server")
    parser.add_argument("--example",type=pathlib.Path,default=ROOT/"target/release/examples/distributed_client")
    a=parser.parse_args()
    old=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-topology-qa-") as d:
            p=pathlib.Path(d);ca=p/"ca.pem";ca_key=p/"ca.key";signer=p/"authority.der";public=p/"authority.pub"
            run("openssl","req","-x509","-newkey","ML-DSA-65","-nodes","-days","2","-subj","/CN=Topology QA","-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign,cRLSign","-keyout",ca_key,"-out",ca)
            run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",signer);run(a.server,"key-public",signer,public)
            left=provision(p,"left",a.cli,a.server,ca,ca_key);right=provision(p,"right",a.cli,a.server,ca,ca_key)
            assignments=p/"assignments";signed=p/"topology";cluster="12"*32;epoch="1"
            assignments.write_text(f'0 9 {left["id"]} {left["pin"]}\n10 {2**64-1} {right["id"]} {right["pin"]}\n')
            out=run(a.server,"topology-sign",signer,cluster,epoch,assignments,signed)[0]
            digest=hashlib.blake2b(signed.read_bytes()).hexdigest();assert f"exact_digest={digest}".encode() in out
            manifest=[signed,public,cluster,epoch,digest]
            for n in (left,right):
                saved=n["db"].read_bytes()
                run(a.server,"topology-enroll",n["db"],n["pw"],*manifest)
                assert n["db"].read_bytes()==saved
                assert n["id"].encode() in run(a.server,"topology-inspect",n["db"],n["pw"],*manifest)[0]
                run(a.server,"topology-inspect",n["db"],n["pw"],signed,public,cluster,epoch,"ff"*64,ok=False)
                run(a.cli,"--encrypted",n["pw"],"check",n["db"],ok=False)
                run(*serve_args(a.server,n),ok=False)
            lp=start(a.server,left,manifest);rp=None
            try:
                rp=start(a.server,right,manifest)
                v=p/"value";v.write_bytes("မြန်မာ".encode()+b"\x00\xff")
                cmd=lambda *args,ok=True:run(a.example,"--signed-topology",*manifest,9,left["cfg"],right["cfg"],*args,ok=ok)
                cmd("put",9,v);cmd("put",10,v);assert cmd("get",9)[0]==v.read_bytes();assert cmd("get",10)[0]==v.read_bytes()
                for n,k in ((left,10),(right,9)):
                    direct(a.server,n,ca,"client-get",k,ok=False)
                    direct(a.server,n,ca,"client-put",k,v,ok=False)
                    direct(a.server,n,ca,"client-delete",k,ok=False)
                for n in (left,right):
                    assert n["audit"].read_text().count("\tpartition_denied\n")==3
                # The normal CLI rate limit is five attempts per minute.
                # Restart both controlled QA processes rather than bypass it.
                stop(lp);lp=start(a.server,left,manifest)
                stop(rp);rp=start(a.server,right,manifest)
                assert direct(a.server,left,ca,"client-get",9).strip()==v.read_bytes().hex().encode()
                assert direct(a.server,right,ca,"client-get",10).strip()==v.read_bytes().hex().encode()
                stop(rp);rp=start(a.server,right,manifest)
                assert cmd("get",10)[0]==v.read_bytes();cmd("delete",10);cmd("get",10,ok=False)
                stop(rp);rp=None;cmd("put",10,v,ok=False);assert cmd("get",9)[0]==v.read_bytes()
            finally:
                if rp is not None:stop(rp)
                stop(lp)
            print("PASS: signed exact manifest CLI; native durable enrollment; ordinary open refused; signed Rust router; real strict-PQ TLS processes; direct cross-shard GET/PUT/DELETE denied; restart preserves ownership and records; unavailable shard no fallback.")
    finally:os.umask(old)
if __name__=="__main__":main()
