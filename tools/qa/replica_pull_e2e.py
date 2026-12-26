"""Real separate native server and follower CLI, strict PQ remote replica pull."""
import argparse, hashlib, os, pathlib, queue, subprocess, tempfile, threading
from pq_certificate_sdk_e2e import cert_pair, run, connect_remote, Unsigned, ROOT
from managed_dek_e2e import wait_line, send

def main():
    ap=argparse.ArgumentParser()
    ap.add_argument("--library",type=pathlib.Path,default=ROOT/"target/release/libatomdb.so")
    ap.add_argument("--server",type=pathlib.Path,default=ROOT/"target/release/atomdb-server")
    ap.add_argument("--cli",type=pathlib.Path,default=ROOT/"target/release/atomdb")
    a=ap.parse_args()
    old=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-replica-pull-") as td:
            p=pathlib.Path(td);db=p/"live.atomdb";arc=p/"archive";spool=p/"spool";spool.mkdir(mode=0o700)
            key=p/"archive.key";pw=p/"db.pw";auth=p/"auth.pw";base=p/"base.cp";head=p/"head.cp";rep=p/"replica";store=p/"users"
            pw.write_bytes(b"test-only database secret");auth.write_bytes(b"test-only account secret")
            run(a.cli,"pitr-key-generate",key)
            run(a.cli,"--encrypted",pw,"rel-journal-create",db)
            run(a.cli,"--encrypted",pw,"rel-journal-sql",db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,note TEXT); INSERT INTO t VALUES(1,'မြန်မာ')")
            run(a.cli,"--encrypted",pw,"rel-pitr-init",db,arc,key,base)
            identity=base.read_bytes()[24:40].hex()
            ca,rk=cert_pair(p,"root","ML-DSA-65");cert,tlskey=cert_pair(p,"leaf","ML-DSA-65",ca,rk)
            pin=hashlib.blake2b(subprocess.check_output(["openssl","x509","-in",str(cert),"-outform","DER"])).hexdigest()
            der=p/"owner.der";pub=p/"owner.pub"
            run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",der)
            run(a.server,"key-public",der,pub);run(a.server,"users-create-rel-key",store,identity,"owner","admin","-",auth,pub)
            args=[a.server,"serve-rel",db,pw,store,cert,tlskey,p/"audit","127.0.0.1:0","--rel-journal","--require-owner-keys","--strict-pq-certs","--pitr-archive-dir",arc,"--pitr-key-file",key,"--pitr-minimum-file",base,"--pitr-checkpoint-stdin","--replica-pull","owner",spool,16*1024*1024]
            proc=subprocess.Popen([str(x) for x in args],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,bufsize=1)
            q=queue.Queue()
            def collect():
                for line in proc.stdout:q.put(line.strip())
            threading.Thread(target=collect,daemon=True).start()
            def pull(prior,target,dest,leafpin=pin,budget=16*1024*1024,expect=True,archive_key=key):
                cmd=[a.server,"--strict-pq-certs","--key-login",identity,der,"client-pitr-pull",addr,"localhost",ca,"owner",auth,leafpin,prior,target,dest,archive_key,budget]
                result=subprocess.run([str(x) for x in cmd],capture_output=True,text=True,timeout=90)
                assert (result.returncode==0)==expect,(result.stdout,result.stderr)
                if expect:assert "replica_pull_verified=true" in result.stdout,result.stdout
                return result.stdout
            try:
                line=wait_line(q,proc,"ATOM DB TLS server listening")
                assert "ML-DSA-65 certificate chain and handshake" in line
                addr=next(x for x in line.split() if x.startswith("127.0.0.1:"))
                wait_line(q,proc,"PITR READY")
                pull("-",base,p/"bad-pin",leafpin="0"*128,expect=False);assert not (p/"bad-pin").exists()
                pull("-",base,p/"bad-budget",budget=256,expect=False);assert not (p/"bad-budget").exists()
                boot=pull("-",base,rep);assert "segments=1" in boot
                with connect_remote(address=addr,hostname="localhost",ca_file=ca,username="owner",password=auth.read_bytes(),db_identity=identity,private_key_der=der.read_bytes(),library=a.library.resolve(),require_pq_cert=True) as c:
                    for i in range(2,22):
                        c.execute_batch("INSERT INTO t VALUES(?,?)",(Unsigned(i),f"စာ-{i}"),lambda rows:None)
                send(proc,f"pitr-checkpoint\t{head}");assert "OK generation=" in wait_line(q,proc,"PITR-CONTROL ")
                suffix=pull(base,head,rep);assert "segments=20" in suffix
                pull(base,head,rep,expect=False)
                assert "head_generation="+str(int.from_bytes(head.read_bytes()[40:48],"big")) in run(a.cli,"pitr-inspect",rep,key,head)
                assert sorted(x.name for x in spool.iterdir())==["PULL.LOCK"]
            finally:
                proc.terminate();proc.wait(timeout=15)
                if proc.returncode not in (-15,0):print(proc.stderr.read())
            db.rename(p/"offline.atomdb");arc.rename(p/"offline-archive")
            out=p/"recovered.atomdb";generation=int.from_bytes(head.read_bytes()[40:48],"big")
            run(a.cli,"--encrypted",pw,"pitr-recover",rep,key,generation,out,head)
            assert "verified_rows=21" in run(a.cli,"--encrypted",pw,"rel-check",out)
            sql=run(a.cli,"--encrypted",pw,"sql",out,"SELECT note FROM t ORDER BY id")
            assert sql.splitlines()[1:22]==["မြန်မာ"]+[f"စာ-{i}" for i in range(2,22)],sql
            print("PASS strict PQ live primary -> independent follower CLI bootstrap/suffix, wrong pre-auth leaf and budget rejected, replay denied, 21 exact Unicode rows recovered with primary offline")
    finally:os.umask(old)
if __name__=="__main__":main()
