"""Actual strict PQ remote ATOM DB relational PITR with local checkpoints."""
import argparse,os,pathlib,re,queue,subprocess,tempfile,threading,concurrent.futures,hashlib
from pq_certificate_sdk_e2e import cert_pair,run,connect_remote,AtomError,Unsigned,ROOT
from managed_dek_e2e import wait_line,send
def main():
    ap=argparse.ArgumentParser();ap.add_argument("--library",type=pathlib.Path,default=ROOT/"target/release/libatomdb.so");ap.add_argument("--server",type=pathlib.Path,default=ROOT/"target/release/atomdb-server");ap.add_argument("--cli",type=pathlib.Path,default=ROOT/"target/release/atomdb");a=ap.parse_args()
    old=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-pitr-server-") as td:
            p=pathlib.Path(td);db=p/"live.atomdb";archive=p/"archive";key=p/"archive.key";pw=p/"db.pw";owner=p/"owner.pw";outpw=p/"recover.pw";first=p/"base.checkpoint";latest=p/"latest.checkpoint";ak=p/"activation.key";actdir=p/"activation";actcp=p/"activation.checkpoint";actcp2=p/"activation2.checkpoint"
            pw.write_bytes(b"disposable source secret");owner.write_bytes(b"disposable account secret");outpw.write_bytes(b"disposable recovery secret")
            run(a.cli,"pitr-key-generate",key);run(a.cli,"managed-key-generate",ak)
            run(a.cli,"--encrypted",pw,"rel-journal-create",db)
            run(a.cli,"--encrypted",pw,"rel-journal-sql",db,"CREATE TABLE items(id UNSIGNED PRIMARY KEY,label TEXT); CREATE UNIQUE INDEX ux ON items(label); INSERT INTO items VALUES(1,'base')")
            run(a.cli,"--encrypted",pw,"rel-pitr-init",db,archive,key,first)
            identity=first.read_bytes()[24:40].hex()
            root,rkey=cert_pair(p,"pq-root","ML-DSA-65");cert,tlskey=cert_pair(p,"pq-leaf","ML-DSA-65",root,rkey)
            der=p/"owner.der";pub=p/"owner.pub";store=p/"users"
            run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",der)
            run(a.server,"key-public",der,pub);run(a.server,"users-create-rel-key",store,identity,"owner","admin","-",owner,pub)
            run(a.server,"account-activation-init",actdir,store,ak,actcp)
            def cmd(cp,act):
                return [str(x) for x in (a.server,"serve-rel",db,pw,store,cert,tlskey,p/f"audit-{cp.name}","127.0.0.1:0","--rel-journal","--require-owner-keys","--strict-pq-certs","--pitr-archive-dir",archive,"--pitr-key-file",key,"--pitr-minimum-file",cp,"--pitr-checkpoint-stdin","--account-reload-stdin","--account-activation-dir",actdir,"--account-activation-key-file",ak,"--account-activation-minimum-file",act)]
            def start(cp,act):
                proc=subprocess.Popen(cmd(cp,act),stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,bufsize=1)
                q=queue.Queue()
                def collect():
                    for line in proc.stdout:q.put(line.strip())
                threading.Thread(target=collect,daemon=True).start()
                try:
                    line=wait_line(q,proc,"ATOM DB TLS server listening")
                    assert "ML-DSA-65 certificate chain and handshake" in line
                    wait_line(q,proc,"AUTH3-ACTIVATION READY");wait_line(q,proc,"AUTH3-CONTROL READY")
                    ready=wait_line(q,proc,"PITR READY");assert f"generation={gen(cp)}" in ready
                    return proc,q,next(x for x in line.split() if x.startswith("127.0.0.1:"))
                except BaseException:
                    proc.terminate();proc.wait(timeout=15);print(proc.stderr.read());raise
            def gen(cp):return int.from_bytes(cp.read_bytes()[40:48],"big")
            proc,lines,addr=start(first,actcp)
            replica=p/"replica-archive";bundle0=p/"base.bundle";bundle1=p/"suffix.bundle";max_bytes=64*1024*1024
            common=dict(hostname="localhost",ca_file=root,username="owner",password=owner.read_bytes(),db_identity=identity,private_key_der=der.read_bytes(),library=a.library.resolve(),require_pq_cert=True)
            try:
                send(proc,f"pitr-export-bundle\t-\t{first}\t{bundle0}\t{max_bytes}")
                assert f"BUNDLE generation={gen(first)} segments=1" in wait_line(lines,proc,"PITR-CONTROL ")
                run(a.cli,"pitr-import-bundle",replica,key,"-",first,bundle0,max_bytes)
                barrier=threading.Barrier(5);admission=threading.Lock()
                def worker(w):
                    try:
                        with admission:client=connect_remote(address=addr,**common)
                        with client:
                            barrier.wait(timeout=30)
                            for i in range(10):
                                k=100+w*10+i;expected=f"မြန်မာ-{k}";rows=[]
                                client.execute_batch("INSERT INTO items VALUES(?,?); SELECT label FROM items WHERE id=?",(Unsigned(k),expected,Unsigned(k)),rows.append)
                                assert rows==[(expected,)]
                        return 10
                    except BaseException:barrier.abort();raise
                with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
                    fs=[pool.submit(worker,i) for i in range(4)]
                    barrier.wait(timeout=30);assert sum(f.result(timeout=60) for f in fs)==40
                send(proc,"pitr-status");assert "OK generation=" in wait_line(lines,proc,"PITR-CONTROL ")
                send(proc,f"pitr-checkpoint\t{archive}/bad.cp");assert "ERROR" in wait_line(lines,proc,"PITR-CONTROL ");assert not (archive/"bad.cp").exists()
                send(proc,f"pitr-checkpoint\t{latest}");assert "OK generation=" in wait_line(lines,proc,"PITR-CONTROL ")
                assert gen(latest)==gen(first)+40
                middle=p/"middle.cp";send(proc,f"pitr-checkpoint-at\t{gen(first)+20}\t{middle}")
                assert f"OK generation={gen(first)+20}" in wait_line(lines,proc,"PITR-CONTROL ")
                assert gen(middle)==gen(first)+20
                send(proc,f"pitr-export-bundle\t{first}\t{latest}\t{bundle1}\t{max_bytes}")
                assert f"BUNDLE generation={gen(latest)} segments=40" in wait_line(lines,proc,"PITR-CONTROL ")
                run(a.cli,"pitr-import-bundle",replica,key,first,latest,bundle1,max_bytes)
                assert f"head_generation={gen(latest)}" in run(a.cli,"pitr-inspect",replica,key,latest)
                send(proc,f"checkpoint\t{actcp2}");assert "CHECKPOINT epoch=1" in wait_line(lines,proc,"AUTH3-CONTROL ")
                with connect_remote(address=addr,**common) as client:assert len(client.query("SELECT label FROM items ORDER BY id"))==41
            finally:proc.terminate();proc.wait(timeout=15)
            # Explicit historical recover independent source credentials.
            before=hashlib.sha256(db.read_bytes()).hexdigest();history=p/"historical.atomdb";head=p/"head.atomdb"
            info=dict(x.split("=",1) for x in run(a.cli,"pitr-inspect",replica,key,latest).split() if "=" in x)
            assert info["archive_format"]=="ATPITR02"
            base_time,head_time=info["base_recorded_ms"],info["head_recorded_ms"]
            assert int(base_time)<int(head_time)
            run(a.cli,"--encrypted",outpw,"pitr-recover-time",replica,key,base_time,history,latest)
            run(a.cli,"--encrypted",outpw,"pitr-recover-time",replica,key,head_time,head,latest)
            assert hashlib.sha256(db.read_bytes()).hexdigest()==before
            assert "verified_rows=1" in run(a.cli,"--encrypted",outpw,"rel-check",history)
            assert "verified_rows=41" in run(a.cli,"--encrypted",outpw,"rel-check",head)
            expected=["base"]+[f"မြန်မာ-{k}" for k in range(100,140)]
            sql=run(a.cli,"--encrypted",outpw,"sql",head,"SELECT label FROM items ORDER BY id")
            assert sql.splitlines()[1:1+41]==expected,sql
            proc,lines,addr=start(latest,actcp2)
            try:
                with connect_remote(address=addr,**common) as c:assert c.query("SELECT label FROM items ORDER BY id")==[(x,) for x in expected]
            finally:proc.terminate();proc.wait(timeout=15)
            print("PASS strict PQ native server PITR archive with 4 concurrent authenticated clients, 40 exact archived commits, live local authenticated bundle export, independent replica import, historical/current replica recorded-time recovery exact source unchanged, durable AUTH3 control and restart")
    finally:os.umask(old)
if __name__=="__main__":main()
