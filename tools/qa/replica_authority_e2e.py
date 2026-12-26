"""Separate primary, independent verifying authority and follower processes."""
import argparse, hashlib, os, pathlib, subprocess, tempfile
from pq_certificate_sdk_e2e import cert_pair, run, connect_remote, Unsigned, ROOT
from replica_follow_e2e import start, terminate, verified_gen
from managed_dek_e2e import wait_line, send

def main():
    args=argparse.ArgumentParser()
    args.add_argument("--library",type=pathlib.Path,default=ROOT/"target/release/libatomdb.so")
    args.add_argument("--server",type=pathlib.Path,default=ROOT/"target/release/atomdb-server")
    args.add_argument("--cli",type=pathlib.Path,default=ROOT/"target/release/atomdb")
    a=args.parse_args(); old_umask=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-auto-authority-") as td:
            p=pathlib.Path(td);db=p/"live.atomdb";archive=p/"primary-archive";verification=p/"authority-archive";replica=p/"follower-archive"
            manifests=p/"signed";manifests.mkdir(mode=0o700)
            key=p/"archive.key";pw=p/"db.pw";auth=p/"auth.pw";base=p/"base.cp";store=p/"users";limit=16*1024*1024
            pw.write_bytes(b"fixture database password");auth.write_bytes(b"fixture account password")
            run(a.cli,"pitr-key-generate",key);run(a.cli,"--encrypted",pw,"rel-journal-create",db)
            run(a.cli,"--encrypted",pw,"rel-journal-sql",db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,note TEXT); INSERT INTO t VALUES(1,'မြန်မာ')")
            run(a.cli,"--encrypted",pw,"rel-pitr-init",db,archive,key,base)
            bundle=p/"bootstrap";run(a.cli,"pitr-export-bundle",archive,key,"-",base,bundle,limit)
            for dest in [verification,replica]:run(a.cli,"pitr-import-bundle",dest,key,"-",base,bundle,limit)
            first=p/"first.cp";run(a.cli,"--encrypted",pw,"rel-pitr-sql",db,archive,key,base,first,"INSERT INTO t VALUES(2,'စာ-2')")
            identity=base.read_bytes()[24:40].hex()
            ca,rk=cert_pair(p,"root","ML-DSA-65");cert,tlskey=cert_pair(p,"leaf","ML-DSA-65",ca,rk)
            leaf=hashlib.blake2b(subprocess.check_output(["openssl","x509","-in",str(cert),"-outform","DER"])).hexdigest()
            login=p/"replica.der";loginpub=p/"replica.pub";writer=p/"writer.der";writerpub=p/"writer.pub";signer=p/"authority.der";signerpub=p/"authority.pub"
            for der,pub in [(login,loginpub),(writer,writerpub),(signer,signerpub)]:
                run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",der);run(a.server,"key-public",der,pub)
            assert len({loginpub.read_bytes(),writerpub.read_bytes(),signerpub.read_bytes()})==3
            run(a.server,"users-create-rel-key",store,identity,"replicator","admin","-",auth,loginpub,"writer","admin","-",auth,writerpub)
            policy="61"*16;prefix=[a.server,"--strict-pq-certs","--key-login",identity,login]
            def primary(address,minimum,label):
                spool=p/f"spool-{label}";spool.mkdir(mode=0o700)
                proc,q=start([a.server,"serve-rel",db,pw,store,cert,tlskey,p/f"audit-{label}",address,"--rel-journal","--require-owner-keys","--strict-pq-certs","--pitr-archive-dir",archive,"--pitr-key-file",key,"--pitr-minimum-file",minimum,"--pitr-checkpoint-stdin","--account-reload-stdin","--replica-pull","replicator",spool,limit])
                try:
                    line=wait_line(q,proc,"ATOM DB TLS server listening");assert "ML-DSA-65 certificate chain and handshake" in line
                    addr=next(x for x in line.split() if x.startswith("127.0.0.1:"))
                    wait_line(q,proc,"AUTH3-CONTROL READY");wait_line(q,proc,"PITR READY")
                    return proc,q,addr
                except BaseException:
                    terminate(proc);raise
            def authority_cmd(addr,polls=1,private=signer):
                return prefix+["client-pitr-authority",addr,"localhost",ca,"replicator",auth,leaf,policy,private,base,manifests,verification,key,limit,15,polls]
            def follow(addr):
                return run(*prefix,"client-pitr-follow",addr,"localhost",ca,"replicator",auth,leaf,policy,signerpub,base,manifests,replica,key,limit,1,1)
            def checkpoint(proc,q,label):
                cp=p/f"{label}.cp";send(proc,f"pitr-checkpoint\t{cp}");assert "OK generation=" in wait_line(q,proc,"PITR-CONTROL ");return cp
            def mutate(addr,id):
                with connect_remote(address=addr,hostname="localhost",ca_file=ca,username="writer",password=auth.read_bytes(),db_identity=identity,private_key_der=writer.read_bytes(),library=a.library.resolve(),require_pq_cert=True) as w:
                    w.execute_batch("INSERT INTO t VALUES(?,?)",(Unsigned(id),f"စာ-{id}"),lambda rows:None)
            def inspect(dest,cp):
                assert f"head_generation={verified_gen(cp)} " in run(a.cli,"pitr-inspect",dest,key,cp)
            def reject(cmd):
                res=subprocess.run([str(x) for x in cmd],capture_output=True,text=True,timeout=60)
                assert res.returncode!=0 and "replica_authority_published=true" not in res.stdout,(res.stdout,res.stderr)
            proc=aut=None
            try:
                proc,q,addr=primary("127.0.0.1:0",first,"first")
                reject(authority_cmd(addr,private=login))
                aut,aq=start(authority_cmd(addr,2))
                wait_line(aq,aut,"replica_authority_ready=true")
                assert f"generation={verified_gen(first)} imported=true" in wait_line(aq,aut,"replica_authority_published=true")
                assert f"generation={verified_gen(first)} " in follow(addr);inspect(verification,first);inspect(replica,first)
                mutate(addr,3);second=checkpoint(proc,q,"second")
                assert f"generation={verified_gen(second)} imported=true" in wait_line(aq,aut,"replica_authority_published=true",timeout=60)
                wait_line(aq,aut,"replica_authority_stopped=true");assert aut.wait(timeout=10)==0;aut=None
                assert f"generation={verified_gen(second)} " in follow(addr);inspect(verification,second);inspect(replica,second)
                # Simulate a process stopping after durable native import but
                # before it signed. The independent authority can recover its
                # own verified prefix even with no running primary.
                terminate(proc);proc=None
                third=p/"third.cp";run(a.cli,"--encrypted",pw,"rel-pitr-sql",db,archive,key,second,third,"INSERT INTO t VALUES(4,'စာ-4')")
                suffix=p/"unsigned-suffix";run(a.cli,"pitr-export-bundle",archive,key,second,third,suffix,limit)
                run(a.cli,"pitr-import-bundle",verification,key,second,third,suffix,limit)
                out=run(*authority_cmd(addr));assert f"generation={verified_gen(third)} imported=false" in out
                proc,q,addr=primary(addr,third,"restart")
                assert f"generation={verified_gen(third)} " in follow(addr)
                mutate(addr,5);fourth=checkpoint(proc,q,"fourth")
                fingerprint=run(a.server,"users-config-fingerprint",store);revoked=p/"revoked"
                run(a.server,"users-revoke-key",store,revoked,"replicator")
                send(proc,f"reload\t{fingerprint}\t{revoked}");assert "OK epoch=2" in wait_line(q,proc,"AUTH3-CONTROL ")
                reject(authority_cmd(addr))
                assert len(list(manifests.glob("*.pin")))==3
                inspect(verification,third);inspect(replica,third)
                assert not (manifests/f"generation-{verified_gen(fourth):020}.pin").exists()
            finally:terminate(aut);terminate(proc)
            db.rename(p/"offline.atomdb");archive.rename(p/"offline-archive")
            for source,label in [(verification,"authority"),(replica,"follower")]:
                out=p/f"{label}-recovered.atomdb";run(a.cli,"--encrypted",pw,"pitr-recover",source,key,verified_gen(third),out,third)
                assert "verified_rows=4" in run(a.cli,"--encrypted",pw,"rel-check",out)
                rows=run(a.cli,"--encrypted",pw,"sql",out,"SELECT note FROM t ORDER BY id").splitlines()
                assert rows[1:5]==["မြန်မာ","စာ-2","စာ-3","စာ-4"],rows
            print("PASS separate strict-PQ primary, verifying authority and follower; two automatic signed targets, distinct keys, offline unsigned durable-prefix recovery, revocation refused, exact source-offline rows")
    finally:os.umask(old_umask)
if __name__=="__main__":main()
