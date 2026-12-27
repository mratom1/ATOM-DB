"""Actual strict PQ TLS + AUTH3 + native Python/C ABI remote snapshot."""
import os, pathlib, tempfile, subprocess, argparse, select
from pq_certificate_sdk_e2e import ROOT,run,cert_pair,connect_remote,AtomError,Unsigned

def main():
    p=argparse.ArgumentParser();p.add_argument("--library",type=pathlib.Path,required=True);p.add_argument("--server",type=pathlib.Path,required=True);p.add_argument("--cli",type=pathlib.Path,required=True);a=p.parse_args()
    mask=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-remote-snapshot-sdk-") as td:
            d=pathlib.Path(td);db=d/"db.atomdb";dbpw=d/"dbpw";dbpw.write_bytes(b"disposable storage fixture")
            run(a.cli,"--encrypted",dbpw,"rel-journal-create",db)
            run(a.cli,"--encrypted",dbpw,"rel-journal-sql",db,"CREATE TABLE items(id UNSIGNED PRIMARY KEY,label TEXT); CREATE TABLE secret(id UNSIGNED PRIMARY KEY,label TEXT); INSERT INTO items VALUES(1,'မြန်မာ original'); INSERT INTO secret VALUES(1,'private')")
            ident=run(a.server,"identity-rel",db,dbpw);users=d/"users";groups=[];accounts={}
            for name,role,acl in (("owner","admin","-"),("reader","readonly","items")):
                der=d/f"{name}.der";pub=d/f"{name}.pub";pw=d/f"{name}.pw";pw.write_bytes(f"fixture {name} password".encode())
                run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",der);run(a.server,"key-public",der,pub);groups.extend([name,role,acl,pw,pub])
                accounts[name]={"username":name,"password":pw.read_bytes(),"private_key_der":der.read_bytes()}
            run(a.server,"users-create-rel-key",users,ident,*groups)
            root,rk=cert_pair(d,"root","ML-DSA-65");crt,key=cert_pair(d,"leaf","ML-DSA-65",root,rk)
            proc=subprocess.Popen([str(x) for x in (a.server,"serve-rel",db,dbpw,users,crt,key,d/"audit","127.0.0.1:0","--require-owner-keys","--rel-journal","--strict-pq-certs")],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
            try:
                if not select.select([proc.stdout],[],[],30)[0]:raise RuntimeError("server startup timeout")
                line=proc.stdout.readline()
                if not line:raise RuntimeError(proc.stderr.read())
                addr=next(x for x in line.split() if x.startswith("127.0.0.1:"))
                common=dict(address=addr,hostname="localhost",ca_file=root,db_identity=ident,library=a.library.resolve(),require_pq_cert=True)
                with connect_remote(**common,**accounts["owner"]) as c,connect_remote(**common,**accounts["owner"]) as other:
                    c.begin_snapshot();rows=[];c.snapshot_each("SELECT label FROM items WHERE id=?",(Unsigned(1),),rows.append)
                    assert rows==[("မြန်မာ original",)]
                    other.execute("UPDATE secret SET label='disjoint' WHERE id=1")
                    assert c.snapshot_commit("UPDATE items SET label=? WHERE id=1; SELECT label FROM items",("new",))
                    c.begin_snapshot();other.execute("UPDATE items SET label='latest' WHERE id=1")
                    rows=[];c.snapshot_each("SELECT label FROM items",(),rows.append);assert rows==[("new",)]
                    assert c.snapshot_commit("UPDATE items SET label='stale' WHERE id=1") is False
                    assert c.query("SELECT label FROM items")==[("latest",)]
                    c.begin_snapshot();c.rollback_snapshot()
                with connect_remote(**common,**accounts["reader"]) as r:
                    r.begin_snapshot()
                    try:r.snapshot_each("SELECT label FROM secret",(),lambda row:None);raise AssertionError("reader unauthorized")
                    except AtomError as e:assert e.status==10,e
                    r.begin_snapshot()
                    try:r.snapshot_commit("DELETE FROM items WHERE id=1");raise AssertionError("reader write")
                    except AtomError as e:assert e.status==10,e
                    assert r.query("SELECT label FROM items")==[("latest",)]
                print("PASS actual Python/C ABI strict PQ AUTH3 remote snapshot across requests, disjoint commit, old snapshot read, definitive conflict, rollback and reader ACL")
            finally:proc.terminate();proc.wait(timeout=20)
            assert "verified_rows=2" in run(a.cli,"--encrypted",dbpw,"rel-check",db)
    finally:os.umask(mask)
if __name__=="__main__":main()
