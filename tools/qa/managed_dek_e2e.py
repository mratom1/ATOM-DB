"""Actual strict PQ TLS relational service continues across fresh-DEK cutover.
Uses only private disposable local fixtures; no external server or paid service.
"""
import argparse
import hashlib
import os
import pathlib
import re
import subprocess
import tempfile
import time
import threading
import queue

from pq_certificate_sdk_e2e import cert_pair, run, connect_remote, AtomError, Unsigned, ROOT

def wait_line(lines, proc, prefix, timeout=40):
    stop=time.monotonic()+timeout
    while time.monotonic()<stop:
        try: line=lines.get(timeout=min(1,max(.01,stop-time.monotonic())))
        except queue.Empty:
            if proc.poll() is not None: raise RuntimeError("managed server exited prematurely")
            continue
        if line.startswith(prefix): return line
    raise RuntimeError(f"managed server response missing: {prefix}")

def start(args, directory, dbpw, mg, users, cert, tlskey, audit):
    proc=subprocess.Popen([str(x) for x in (args.server,"serve-rel",directory,dbpw,users,cert,tlskey,audit,
        "127.0.0.1:0","--managed-key-file",mg,"--require-owner-keys","--strict-pq-certs","--data-key-rotation-stdin","--account-reload-stdin")],
        stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,bufsize=1)
    lines=queue.Queue()
    def collect():
        for line in proc.stdout: lines.put(line.strip())
    threading.Thread(target=collect,daemon=True).start()
    startup=wait_line(lines,proc,"ATOM DB TLS server listening")
    assert "ML-DSA-65 certificate chain and handshake" in startup
    wait_line(lines,proc,"AUTH3-CONTROL READY");ready=wait_line(lines,proc,"DEK-CONTROL READY")
    addr=next(x for x in startup.split() if x.startswith("127.0.0.1:"))
    return proc,lines,addr,ready

def send(proc,text):
    proc.stdin.write(text+"\n");proc.stdin.flush()

def main():
    ap=argparse.ArgumentParser()
    ap.add_argument("--library",type=pathlib.Path,default=ROOT/"target/release/libatomdb.so")
    ap.add_argument("--server",type=pathlib.Path,default=ROOT/"target/release/atomdb-server")
    ap.add_argument("--cli",type=pathlib.Path,default=ROOT/"target/release/atomdb")
    a=ap.parse_args()
    umask=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-managed-dek-qa-") as td:
            p=pathlib.Path(td);db=p/"managed";mg=p/"manager.key";old=p/"old.pw";new=p/"new.pw";owner=p/"owner.pw"
            old.write_bytes(b"fixture storage old");new.write_bytes(b"fixture storage new");owner.write_bytes(b"fixture admin account")
            run(a.cli,"managed-key-generate",mg)
            init=run(a.cli,"--encrypted",old,"managed-rel-create",db,mg)
            ident=re.search(r"identity=([0-9a-f]{32})",init).group(1)
            run(a.cli,"--encrypted",old,"managed-rel-sql",db,mg,"CREATE TABLE items(id UNSIGNED PRIMARY KEY,label TEXT); CREATE UNIQUE INDEX ix_label ON items(label)")
            old_active=next(db.glob("epoch-0000000000000000-*.atomdb"))
            root,rkey=cert_pair(p,"pq-root","ML-DSA-65");cert,tlskey=cert_pair(p,"pq-leaf","ML-DSA-65",root,rkey)
            userkey=p/"owner.der";pub=p/"owner.pub";users=p/"users"
            run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",userkey)
            run(a.server,"key-public",userkey,pub)
            run(a.server,"users-create-rel-key",users,ident,"owner","admin","-",owner,pub)
            proc,lines,addr,ready=start(a,db,old,mg,users,cert,tlskey,p/"audit")
            try:
                assert ready.endswith("epoch=0")
                common=dict(hostname="localhost",ca_file=root,username="owner",password=owner.read_bytes(),db_identity=ident,private_key_der=userkey.read_bytes(),library=a.library.resolve(),require_pq_cert=True)
                # The same authenticated live remote connection must work
                # before and after the managed data key changes.
                with connect_remote(address=addr,**common) as client:
                    client.execute("INSERT INTO items VALUES(?,?)",(Unsigned(1),"မြန်မာ"))
                    before=hashlib.sha256(old_active.read_bytes()).hexdigest()
                    send(proc,f"rekey\t0\t{new}")
                    reply=wait_line(lines,proc,"DEK-CONTROL ")
                    assert "OK epoch=1" in reply and "identity_preserved=true" in reply,reply
                    assert client.query("SELECT label FROM items WHERE id=1")==[("မြန်မာ",)]
                    client.execute("INSERT INTO items VALUES(?,?)",(Unsigned(2),"after rekey"))
                    assert client.query("SELECT COUNT(*) FROM items")==[(Unsigned(2),)]
                    assert hashlib.sha256(old_active.read_bytes()).hexdigest()==before
                    send(proc,f"rekey\t0\t{old}")
                    assert "ERROR" in wait_line(lines,proc,"DEK-CONTROL ")
                    send(proc,"status")
                    assert "AUTH3-CONTROL OK" in wait_line(lines,proc,"AUTH3-CONTROL ")
            finally:
                proc.terminate();proc.wait(timeout=15)
            r=subprocess.run([str(a.cli),"--encrypted",str(old),"managed-rel-status",str(db),str(mg)],capture_output=True,text=True,timeout=15)
            assert r.returncode!=0
            result=run(a.cli,"--encrypted",new,"managed-rel-check",db,mg)
            assert "verified_rows=2" in result,result
            result=run(a.cli,"--encrypted",old,"rel-check",old_active)
            assert "verified_rows=1" in result,result
            proc,lines,addr,ready=start(a,db,new,mg,users,cert,tlskey,p/"audit-restart")
            try:
                assert ready.endswith("epoch=1")
                with connect_remote(address=addr,**common) as client:
                    assert client.query("SELECT label FROM items ORDER BY id")==[("မြန်မာ",),("after rekey",)]
            finally:
                proc.terminate();proc.wait(timeout=15)
            print("PASS: real strict PQ owner-auth remote session survives fresh DEK rotation, exact rows, source unchanged, stale epoch denied, old credential rejected on managed restart, new credential reopened.")
    finally: os.umask(umask)

if __name__=="__main__":main()
