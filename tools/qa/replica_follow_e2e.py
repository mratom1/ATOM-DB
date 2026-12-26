"""Independent ML-DSA checkpoint authority + real restartable strict-PQ follower."""
import argparse, hashlib, os, pathlib, queue, subprocess, tempfile, threading, time
from pq_certificate_sdk_e2e import cert_pair, run, connect_remote, Unsigned, ROOT
from managed_dek_e2e import wait_line, send

def start(command):
    proc=subprocess.Popen([str(x) for x in command],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,bufsize=1)
    lines=queue.Queue()
    def collect():
        for line in proc.stdout:lines.put(line.strip())
    threading.Thread(target=collect,daemon=True).start()
    return proc,lines

def terminate(proc):
    if proc is not None and proc.poll() is None:
        proc.terminate();proc.wait(timeout=20)

def verified_gen(path):
    return int.from_bytes(path.read_bytes()[40:48],"big")

def main():
    args=argparse.ArgumentParser()
    args.add_argument("--library",type=pathlib.Path,default=ROOT/"target/release/libatomdb.so")
    args.add_argument("--server",type=pathlib.Path,default=ROOT/"target/release/atomdb-server")
    args.add_argument("--cli",type=pathlib.Path,default=ROOT/"target/release/atomdb")
    a=args.parse_args()
    old_umask=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-signed-follower-") as td:
            p=pathlib.Path(td);db=p/"live.atomdb";archive=p/"archive";replica=p/"replica"
            manifests=p/"signed-targets";manifests.mkdir(mode=0o700)
            conflict=p/"conflicting-targets";conflict.mkdir(mode=0o700)
            key=p/"archive.key";pw=p/"db.pw";auth=p/"auth.pw";base=p/"base.cp";store=p/"users"
            pw.write_bytes(b"fixture database password");auth.write_bytes(b"fixture account password")
            run(a.cli,"pitr-key-generate",key)
            run(a.cli,"--encrypted",pw,"rel-journal-create",db)
            run(a.cli,"--encrypted",pw,"rel-journal-sql",db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,note TEXT); INSERT INTO t VALUES(1,'မြန်မာ')")
            run(a.cli,"--encrypted",pw,"rel-pitr-init",db,archive,key,base)
            identity=base.read_bytes()[24:40].hex()
            ca,rk=cert_pair(p,"root","ML-DSA-65");cert,tlskey=cert_pair(p,"leaf","ML-DSA-65",ca,rk)
            leaf=hashlib.blake2b(subprocess.check_output(["openssl","x509","-in",str(cert),"-outform","DER"])).hexdigest()
            owner=p/"replica.der";ownerpub=p/"replica.pub";writer=p/"writer.der";writerpub=p/"writer.pub";authority=p/"authority.der";authoritypub=p/"authority.pub"
            for der,pub in [(owner,ownerpub),(writer,writerpub),(authority,authoritypub)]:
                run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",der);run(a.server,"key-public",der,pub)
            assert len({ownerpub.read_bytes(),writerpub.read_bytes(),authoritypub.read_bytes()})==3
            run(a.server,"users-create-rel-key",store,identity,"replicator","admin","-",auth,ownerpub,"writer","admin","-",auth,writerpub)
            policy="31"*16
            def primary(addr,minimum,label):
                spool=p/f"spool-{label}";spool.mkdir(mode=0o700)
                process,lines=start([a.server,"serve-rel",db,pw,store,cert,tlskey,p/f"audit-{label}",addr,"--rel-journal","--require-owner-keys","--strict-pq-certs","--pitr-archive-dir",archive,"--pitr-key-file",key,"--pitr-minimum-file",minimum,"--pitr-checkpoint-stdin","--account-reload-stdin","--replica-pull","replicator",spool,16*1024*1024])
                try:
                    line=wait_line(lines,process,"ATOM DB TLS server listening")
                    assert "ML-DSA-65 certificate chain and handshake" in line
                    actual=next(x for x in line.split() if x.startswith("127.0.0.1:"))
                    wait_line(lines,process,"AUTH3-CONTROL READY")
                    wait_line(lines,process,"PITR READY")
                    return process,lines,actual
                except BaseException:
                    terminate(process)
                    print(process.stderr.read())
                    raise
            def checkpoint(proc,lines,label):
                cp=p/f"{label}.cp"
                send(proc,f"pitr-checkpoint\t{cp}")
                assert "OK generation=" in wait_line(lines,proc,"PITR-CONTROL ")
                return cp
            def auth_prefix():
                return [a.server,"--strict-pq-certs","--key-login",identity,owner]
            def follow_command(addr,dir,polls=1,seconds=1,authority_key=authoritypub):
                return auth_prefix()+["client-pitr-follow",addr,"localhost",ca,"replicator",auth,leaf,policy,authority_key,base,dir,replica,key,16*1024*1024,seconds,polls]
            def sign(cp,dir=manifests):
                out=run(a.server,"pitr-sign-target",authority,policy,cp,dir)
                assert "replica_target_signed=true" in out
            def current_writer(addr):
                return connect_remote(address=addr,hostname="localhost",ca_file=ca,username="writer",password=auth.read_bytes(),db_identity=identity,private_key_der=writer.read_bytes(),library=a.library.resolve(),require_pq_cert=True)
            def inspect(cp):
                assert f"head_generation={verified_gen(cp)} " in run(a.cli,"pitr-inspect",replica,key,cp)
            proc=watch=retry=None
            try:
                proc,lines,addr=primary("127.0.0.1:0",base,"first")
                run(*auth_prefix(),"client-pitr-pull",addr,"localhost",ca,"replicator",auth,leaf,"-",base,replica,key,16*1024*1024)
                with current_writer(addr) as w:
                    w.execute_batch("INSERT INTO t VALUES(?,?)",(Unsigned(2),"စာ-2"),lambda rows:None)
                    first=checkpoint(proc,lines,"first")
                    w.execute_batch("INSERT INTO t VALUES(?,?)",(Unsigned(3),"စာ-3"),lambda rows:None)
                    second=checkpoint(proc,lines,"second")
                    # Keep the third exact checkpoint unpublished until the
                    # later offline/restart test. Do not reuse an idle SQL
                    # connection after the server's five-second I/O timeout.
                    w.execute_batch("INSERT INTO t VALUES(?,?)",(Unsigned(4),"စာ-4"),lambda rows:None)
                    third=checkpoint(proc,lines,"third")
                    wrong=p/"wrong-intermediate.cp"
                    corrupted=bytearray(first.read_bytes());corrupted[-1]^=1;wrong.write_bytes(corrupted)
                    sign(wrong,conflict);sign(second,conflict)
                    rejected=subprocess.run([str(x) for x in follow_command(addr,conflict)],capture_output=True,text=True,timeout=60)
                    assert rejected.returncode!=0 and "intermediate independently signed pin mismatch" in rejected.stderr,rejected.stderr
                    # Full staged suffix must not publish even the first segment.
                    inspect(base)
                    baseline=(p/"audit-first").read_text().count("\treplicator\tauth\tok\n")
                    watch,wq=start(follow_command(addr,manifests,polls=8,seconds=2))
                    wait_line(wq,watch,"replica_follow_ready=true")
                    time.sleep(2.1)
                    assert (p/"audit-first").read_text().count("\treplicator\tauth\tok\n")==baseline,"idle watcher authenticated unexpectedly"
                    sign(first)
                    assert f"generation={verified_gen(first)} " in wait_line(wq,watch,"replica_follow_applied=true")
                    sign(second)
                    assert f"generation={verified_gen(second)} " in wait_line(wq,watch,"replica_follow_applied=true")
                    wait_line(wq,watch,"replica_follow_stopped=true")
                    assert watch.wait(timeout=10)==0;watch=None
                    inspect(second)
                sign(third)
                # A live watcher retries a transient offline primary then
                # resumes without re-enrolling the existing replica.
                terminate(proc);proc=None
                retry,rq=start(follow_command(addr,manifests,polls=8,seconds=2))
                wait_line(rq,retry,"replica_follow_ready=true")
                wait_line(rq,retry,"replica_follow_retry=1")
                proc,lines,restarted=primary(addr,third,"restart");assert restarted==addr
                assert f"generation={verified_gen(third)} " in wait_line(rq,retry,"replica_follow_applied=true")
                wait_line(rq,retry,"replica_follow_stopped=true")
                assert retry.wait(timeout=10)==0;retry=None;inspect(third)
                with current_writer(addr) as w:
                    w.execute_batch("INSERT INTO t VALUES(?,?)",(Unsigned(5),"must not replicate after revoke"),lambda rows:None)
                    fourth=checkpoint(proc,lines,"fourth")
                sign(fourth)
                new_store=p/"revoked"
                fingerprint=run(a.server,"users-config-fingerprint",store)
                run(a.server,"users-revoke-key",store,new_store,"replicator")
                send(proc,f"reload\t{fingerprint}\t{new_store}")
                assert "OK epoch=2" in wait_line(lines,proc,"AUTH3-CONTROL ")
                rejected=subprocess.run([str(x) for x in follow_command(addr,manifests)],capture_output=True,text=True,timeout=60)
                assert rejected.returncode!=0,rejected.stdout;assert "replica_follow_applied=true" not in rejected.stdout
                inspect(third)
            finally:
                terminate(watch);terminate(retry);terminate(proc)
            db.rename(p/"offline.atomdb");archive.rename(p/"offline-archive")
            out=p/"recovered.atomdb"
            run(a.cli,"--encrypted",pw,"pitr-recover",replica,key,verified_gen(third),out,third)
            assert "verified_rows=4" in run(a.cli,"--encrypted",pw,"rel-check",out)
            l=run(a.cli,"--encrypted",pw,"sql",out,"SELECT note FROM t ORDER BY id").splitlines()
            assert l[1:5]==["မြန်မာ","စာ-2","စာ-3","စာ-4"],l
            print("PASS independent ML-DSA authority, conflicting signed intermediate rejected before publication, idle no auth, live two targets, transient offline retry and restart, revoked account denied subsequent target, exact source-offline recovery")
    finally:os.umask(old_umask)
if __name__=="__main__":main()
