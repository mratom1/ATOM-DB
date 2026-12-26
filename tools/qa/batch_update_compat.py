"""Cross-binary compatibility: prior and new native CLI, no format conversion."""
import argparse,pathlib,subprocess,tempfile,os
def run(binary,*args):
    r=subprocess.run([str(binary),*[str(x) for x in args]],capture_output=True,text=True,timeout=60)
    if r.returncode:raise RuntimeError(r.stderr)
    return r.stdout.strip()
def main():
    ap=argparse.ArgumentParser();ap.add_argument("--prior",required=True);ap.add_argument("--current",required=True);a=ap.parse_args()
    old=pathlib.Path(a.prior).resolve();new=pathlib.Path(a.current).resolve()
    last=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-update-compat-") as td:
            p=pathlib.Path(td);pw=p/"fixture.pw";pw.write_bytes(b"disposable compatibility password")
            for protected in (False,True):
                prefix=["--encrypted",pw] if protected else []
                create="rel-journal-create" if protected else "rel-create"
                write="rel-journal-sql" if protected else "sql"
                path=p/("encrypted.atomdb" if protected else "plain.atomdb")
                run(old,*prefix,create,path)
                run(old,*prefix,write,path,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v INTEGER,w TEXT); INSERT INTO t VALUES(1,1,'old'),(2,2,'old')")
                out=run(new,*prefix,write,path,"BEGIN; UPDATE t SET v=11 WHERE id=1; UPDATE t SET w='မြန်မာ' WHERE id=1; UPDATE t SET v=22 WHERE id=2; COMMIT;")
                assert out.count("affected=1")==3,out
                result=run(old,*prefix,"sql",path,"SELECT v,w FROM t WHERE id=1").splitlines()
                assert "11\tမြန်မာ" in result,result
                assert "22\told" in run(old,*prefix,"sql",path,"SELECT v,w FROM t WHERE id=2").splitlines()
                run(old,*prefix,write,path,"UPDATE t SET v=33 WHERE id=2")
                assert "33\told" in run(new,*prefix,"sql",path,"SELECT v,w FROM t WHERE id=2").splitlines()
                for cli in (old,new):assert "verified_tables=1 verified_rows=2" in run(cli,*prefix,"rel-check",path)
            print("PASS prior binary creates plain/encrypted journaled v2, current coalesced SQL updates, prior exact Unicode reads and integrity, prior further write read by current; no format migration")
    finally:os.umask(last)
if __name__=="__main__":main()
