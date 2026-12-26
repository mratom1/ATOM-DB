"""Actual combined strict PQ managed data-key rotation + durable AUTH3 revocation.

Local disposable fixture; trusted stdin operator only. Verifies restart with
old config is denied and with latest config succeeds. No mock or cloud spend.
"""
import argparse
import hashlib
import os
import pathlib
import queue
import re
import subprocess
import tempfile
import threading
import concurrent.futures
from pq_certificate_sdk_e2e import cert_pair,run,connect_remote,AtomError,Unsigned,ROOT
from managed_dek_e2e import wait_line,send

def start(cmd,expected):
    proc=subprocess.Popen([str(x) for x in cmd],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,bufsize=1)
    lines=queue.Queue()
    def collect():
        for line in proc.stdout:lines.put(line.strip())
    threading.Thread(target=collect,daemon=True).start()
    try:
        started=wait_line(lines,proc,"ATOM DB TLS server listening")
        assert "ML-DSA-65 certificate chain and handshake" in started
        activation=wait_line(lines,proc,"AUTH3-ACTIVATION READY")
        assert f"epoch={expected} " in activation,activation
        status=wait_line(lines,proc,"AUTH3-CONTROL READY")
        assert f"epoch={expected} " in status,status
        wait_line(lines,proc,"DEK-CONTROL READY")
        return proc,lines,next(x for x in started.split() if x.startswith("127.0.0.1:"))
    except BaseException:
        proc.terminate();proc.wait(timeout=15);raise

def main():
    ap=argparse.ArgumentParser();ap.add_argument("--library",type=pathlib.Path,default=ROOT/"target/release/libatomdb.so");ap.add_argument("--server",type=pathlib.Path,default=ROOT/"target/release/atomdb-server");ap.add_argument("--cli",type=pathlib.Path,default=ROOT/"target/release/atomdb");a=ap.parse_args()
    umask=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-durable-managed-qa-") as td:
            p=pathlib.Path(td);db=p/"managed";mg=p/"data-manager.key";ak=p/"auth-manager.key";journal=p/"auth-journal";cp1=p/"epoch1.checkpoint";cp2=p/"epoch2.checkpoint";dekcp=p/"dek.checkpoint";dekcp2=p/"dek2.checkpoint";third=p/"third.pw"
            old=p/"old.pw";new=p/"new.pw";ownerpw=p/"owner.pw";old.write_bytes(b"disposable old database secret");new.write_bytes(b"disposable new database secret");ownerpw.write_bytes(b"disposable owner secret");third.write_bytes(b"disposable third database secret")
            run(a.cli,"managed-key-generate",mg);run(a.cli,"managed-key-generate",ak)
            identity=re.search(r"identity=([0-9a-f]{32})",run(a.cli,"--encrypted",old,"managed-rel-create",db,mg)).group(1)
            run(a.cli,"--encrypted",old,"managed-rel-sql",db,mg,"CREATE TABLE items(id UNSIGNED PRIMARY KEY,label TEXT)")
            root,rkey=cert_pair(p,"pq-root","ML-DSA-65");cert,tlskey=cert_pair(p,"pq-leaf","ML-DSA-65",root,rkey)
            key1,key2,pub1,pub2,users1,users2,request,proof=[p/n for n in ("owner1.der","owner2.der","owner1.pub","owner2.pub","users1","users2","req","proof")]
            for k,pub in ((key1,pub1),(key2,pub2)):
                run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",k)
                run(a.server,"key-public",k,pub)
            run(a.server,"users-create-rel-key",users1,identity,"owner","admin","-",ownerpw,pub1)
            run(a.server,"users-key-request",users1,"rotate","owner",pub2,request)
            run(a.server,"key-sign-request",key2,request,proof)
            run(a.server,"users-rotate-key",users1,users2,"owner",pub2,request,proof)
            fp1=re.search(r"[0-9a-f]{64}",run(a.server,"users-config-fingerprint",users1)).group(0)
            run(a.server,"account-activation-init",journal,users1,ak,cp1)
            assert int.from_bytes(cp1.read_bytes()[40:48],"big")==1
            def command(pw,users,cp,audit):
                cmd=(a.server,"serve-rel",db,pw,users,cert,tlskey,p/audit,"127.0.0.1:0","--managed-key-file",mg,"--require-owner-keys","--strict-pq-certs","--data-key-rotation-stdin","--account-reload-stdin","--account-activation-dir",journal,"--account-activation-key-file",ak,"--account-activation-minimum-file",cp)
                if dekcp2.exists():cmd+=("--managed-minimum-checkpoint-file",dekcp2)
                elif dekcp.exists():cmd+=("--managed-minimum-checkpoint-file",dekcp)
                return cmd
            proc,lines,addr=start(command(old,users1,cp1,"audit"),1)
            common=dict(hostname="localhost",ca_file=root,username="owner",password=ownerpw.read_bytes(),db_identity=identity,library=a.library.resolve(),require_pq_cert=True)
            try:
                with connect_remote(address=addr,private_key_der=key1.read_bytes(),**common) as client:
                    client.execute("INSERT INTO items VALUES(?,?)",(Unsigned(1),"မြန်မာ"))
                    send(proc,f"rekey\t0\t{new}");assert "OK epoch=1" in wait_line(lines,proc,"DEK-CONTROL ")
                    assert client.query("SELECT label FROM items")==[("မြန်မာ",)]
                    send(proc,f"rekey-checkpoint\t{dekcp}")
                    assert "checkpoint_epoch=1" in wait_line(lines,proc,"DEK-CONTROL ")
                    assert int.from_bytes(dekcp.read_bytes()[16:],"little")==1
                    send(proc,f"reload\t{fp1}\t{users2}")
                    assert "OK epoch=2" in wait_line(lines,proc,"AUTH3-CONTROL ")
                    try: client.execute("INSERT INTO items VALUES(2,'denied')");raise AssertionError("revoked old live session wrote")
                    except AtomError: pass
                send(proc,f"checkpoint\t{cp2}")
                assert "CHECKPOINT epoch=2" in wait_line(lines,proc,"AUTH3-CONTROL ")
                assert int.from_bytes(cp2.read_bytes()[40:48],"big")==2
                barrier=threading.Barrier(5)
                admission_lock=threading.Lock()
                def load(worker):
                    # Default admission deliberately caps simultaneous password KDFs.
                    # Establish authenticated sessions sequentially, then exercise concurrent writes.
                    try:
                        with admission_lock:
                            client=connect_remote(address=addr,private_key_der=key2.read_bytes(),**common)
                        with client:
                            if worker==0:
                                assert client.query("SELECT label FROM items")==[("မြန်မာ",)]
                                client.execute("INSERT INTO items VALUES(2,'new account')")
                            barrier.wait(timeout=20)
                            for i in range(50):
                                ident=100+worker*50+i;row=[]
                                client.execute_batch("INSERT INTO items VALUES(?,?); SELECT label FROM items WHERE id=?",
                                    (Unsigned(ident),f"worker-{worker}-{i}",Unsigned(ident)),row.append)
                                assert row==[(f"worker-{worker}-{i}",)]
                    except BaseException:
                        barrier.abort()
                        raise
                    return 50
                with concurrent.futures.ThreadPoolExecutor(max_workers=4) as executor:
                    futures=[executor.submit(load,w) for w in range(4)]
                    try: barrier.wait(timeout=20)
                    except threading.BrokenBarrierError:
                        for f in futures:
                            if f.done() and f.exception():raise f.exception()
                        raise
                    send(proc,f"rekey\t1\t{third}")
                    assert "OK epoch=2" in wait_line(lines,proc,"DEK-CONTROL ")
                    assert sum(f.result(timeout=60) for f in futures)==200
                send(proc,f"rekey-checkpoint\t{dekcp2}")
                assert "checkpoint_epoch=2" in wait_line(lines,proc,"DEK-CONTROL ")
            finally:
                proc.terminate();proc.wait(timeout=15)
            # Old config cannot start even with correct new storage password.
            bad=subprocess.run([str(x) for x in command(third,users1,cp2,"audit-denied")],capture_output=True,text=True,timeout=30)
            assert bad.returncode!=0 and "listening at" not in bad.stdout,(bad.stdout,bad.stderr)
            # Activation journal is authoritative. Latest file + trusted cp2 starts.
            proc,lines,addr=start(command(third,users2,cp2,"audit-restart"),2)
            try:
                try:
                    with connect_remote(address=addr,private_key_der=key1.read_bytes(),**common):raise AssertionError("revoked login after restart")
                except AtomError:pass
                with connect_remote(address=addr,private_key_der=key2.read_bytes(),**common) as c:
                    rows=c.query("SELECT label FROM items ORDER BY id",limit=1000)
                    assert rows[:2]==[("မြန်မာ",),("new account",)]
                    assert rows[2:]==[(f"worker-{w}-{i}",) for w in range(4) for i in range(50)]
                    assert len(rows)==202
            finally:
                proc.terminate();proc.wait(timeout=15)
            print("PASS: strict PQ live DEK cutover + authenticated durable AUTH3 live key revocation; exact data, old live session denied, old config startup denied, latest store/checkpoint restart and new account successful; four concurrently authenticated clients committed 200 exact rows across second rekey.")
    finally:os.umask(umask)
if __name__=="__main__":main()
