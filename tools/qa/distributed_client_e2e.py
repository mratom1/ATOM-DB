"""Two separate real native server processes; path-driven distributed Rust app.
Requires OpenSSL ML-DSA-65 and a local release server-pq build.
All keys, DBs, logs, and fixture files are temporary. Loopback only.
"""
import argparse
import hashlib
import pathlib
import os
import select
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]

def run(*args, ok=True):
    o = subprocess.run([str(x) for x in args], capture_output=True, timeout=45)
    if ok != (o.returncode == 0):
        raise RuntimeError(f"unexpected command status {o.returncode}: {args[0]}: {o.stderr[-1000:]}")
    return o.stdout, o.stderr

def node(p, label, cli, server, ca, ca_key):
    root = p / label
    root.mkdir()
    db,pw,owner_pw,owner_der,pub,users,key,cert,csr,ext,audit,config = [
        root/x for x in ("data.atomdb","storage.pw","owner.pw","owner.der","owner.pub","users",
                        "tls.key","tls.pem","tls.csr","tls.ext","audit","node.conf")]
    pw.write_bytes(b"temporary raw QA storage password")
    owner_pw.write_bytes(("temporary account password "+label).encode())
    run(cli,"--encrypted",pw,"create",db)
    ident = run(server,"identity-raw",db,pw)[0].decode().strip()
    run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",owner_der)
    run(server,"key-public",owner_der,pub)
    run(server,"users-create-key",users,ident,"writer","writer",owner_pw,pub)
    host=label+".local"
    run("openssl","req","-new","-newkey","ML-DSA-65","-nodes","-subj",f"/CN={host}",
        "-keyout",key,"-out",csr)
    ext.write_text(f"subjectAltName=DNS:{host}\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\n")
    run("openssl","x509","-req","-in",csr,"-CA",ca,"-CAkey",ca_key,"-CAcreateserial","-days","2","-extfile",ext,"-out",cert)
    proc=subprocess.Popen([str(x) for x in (server,"serve",db,pw,users,cert,key,audit,"127.0.0.1:0","--strict-pq-certs","--require-owner-keys")],
        stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    try:
        if not select.select([proc.stdout],[],[],20)[0]:
            raise RuntimeError("server startup timeout")
        line=proc.stdout.readline()
        if "ML-DSA-65 certificate chain and handshake" not in line:
            raise RuntimeError("strict server startup failed")
        addr=next(s for s in line.split() if s.startswith("127.0.0.1:"))
        der=run("openssl","x509","-in",cert,"-outform","DER")[0]
        pin=hashlib.blake2b(der,digest_size=64).hexdigest()
        config.write_text(f"{ident}\n{addr}\n{host}\n../ca.pem\n{pin}\nwriter\nowner.pw\nowner.der\n")
        return proc,config,db,pw
    except BaseException:
        proc.terminate();proc.wait(timeout=10);raise

def stop(proc):
    if proc.poll() is None:proc.terminate()
    proc.wait(timeout=10)

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--cli",type=pathlib.Path,default=ROOT/"target/release/atomdb")
    parser.add_argument("--server",type=pathlib.Path,default=ROOT/"target/release/atomdb-server")
    parser.add_argument("--example",type=pathlib.Path,default=ROOT/"target/release/examples/distributed_client")
    args=parser.parse_args()
    for label in ("cli","server","example"):
        path=getattr(args,label).resolve()
        if not path.is_file() or not os.access(path,os.X_OK):
            parser.error(f"{label} binary missing or not executable: {path}")
        setattr(args,label,path)
    old=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-distributed-qa-") as d:
            p=pathlib.Path(d);ca=p/"ca.pem";ca_key=p/"ca.key"
            run("openssl","req","-x509","-newkey","ML-DSA-65","-nodes","-days","2","-subj","/CN=Shard QA",
                "-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign,cRLSign","-keyout",ca_key,"-out",ca)
            left=node(p,"left",args.cli,args.server,ca,ca_key)
            try:
                right=node(p,"right",args.cli,args.server,ca,ca_key)
                try:
                    a,b=left[1],right[1]
                    example=lambda *command,ok=True:run(args.example,9,a,b,*command,ok=ok)
                    one=p/"one.dat";two=p/"two.dat"
                    one.write_bytes("မြန်မာ left shard".encode());two.write_bytes(b"right boundary\x00\xff")
                    assert b"boundary absent" in example("probe",0)[0]
                    assert b"committed" in example("put",9,one)[0]
                    assert example("get",9)[0]==one.read_bytes()
                    # Distinct pins in the map: corrupt the left pin while
                    # retaining its valid endpoint, CA and hostname.
                    wrong_lines=a.read_text().splitlines()
                    wrong_lines[4]="ff"*64
                    wrong_cfg=a.parent/"wrong.conf";wrong_cfg.write_text("\n".join(wrong_lines)+"\n")
                    audit=left[2].parent/"audit";before=audit.read_bytes()
                    assert b"does not match independent pin" in run(args.example,9,wrong_cfg,b,"get",9,ok=False)[1]
                    additional=audit.read_bytes()[len(before):]
                    assert b"\tauth\t" not in additional and b"\tkey_auth\t" not in additional
                    assert b"committed" in example("put",10,two)[0]
                    assert b"boundary present" in example("probe",10)[0]
                    assert example("get",10)[0]==two.read_bytes()
                    assert b"deleted=true" in example("delete",10)[0]
                    assert b"committed" in example("put",10,two)[0]
                    # Separate process is stopped, and a fresh invocation cannot
                    # reach it. Failure must not route to the still-live neighbor.
                    stop(right[0])
                    assert b"cannot reach or verify shard" in example("probe",10,ok=False)[1]
                    assert b"cannot reach or verify shard" in example("put",10,one,ok=False)[1]
                    assert example("get",9)[0]==one.read_bytes()
                finally:
                    stop(right[0])
            finally:
                stop(left[0])
            assert b"verified_records=1" in run(args.cli,"--encrypted",left[3],"check",left[2])[0]
            assert b"verified_records=1" in run(args.cli,"--encrypted",right[3],"check",right[2])[0]
            # No cross-placement; exact persisted values after process termination.
            run(args.cli,"--encrypted",left[3],"get",left[2],10,ok=False)
            run(args.cli,"--encrypted",right[3],"get",right[2],9,ok=False)
            assert one.read_bytes().hex().encode() in run(args.cli,"--encrypted",left[3],"get",left[2],9)[0]
            assert two.read_bytes().hex().encode() in run(args.cli,"--encrypted",right[3],"get",right[2],10)[0]
            print("PASS: separate native TLS server processes, config-file Rust client, exact Unicode/binary CRUD, pre-auth leaf pin mismatch, read-only liveness present/absent, stopped-shard rejection, no fallback, exact reopened per-node data")
    finally:
        os.umask(old)

if __name__=="__main__":
    main()
