"""Reproducible real native relational COW vs authenticated journal benchmark."""
import argparse, pathlib, tempfile, sys, time, resource
sys.path.insert(0,str(pathlib.Path(__file__).resolve().parents[2]/"sdk/python"))
from atomdb import Database,Unsigned
def run(lib,n,journaled):
    with tempfile.TemporaryDirectory(prefix="atomdb-journal-bench-") as tmp:
        p=pathlib.Path(tmp)/"data.atomdb";pw=b"benchmark fixture password"
        with Database(lib,p,create=True,password=pw,journaled=journaled) as db:
            db.execute("CREATE TABLE t(id UNSIGNED PRIMARY KEY,v INTEGER)")
            start=time.monotonic()
            for first in range(0,n,1000):
                ids=range(first,min(n,first+1000));q="INSERT INTO t VALUES "+",".join(["(?,?)"]*len(ids))
                db.execute(q,tuple(x for i in ids for x in (Unsigned(i),-i)))
            insert=time.monotonic()-start
            start=time.monotonic();db.execute("CREATE UNIQUE INDEX ix_v ON t(v)");index=time.monotonic()-start
            start=time.monotonic();seen=0
            def verify(row):
                nonlocal seen
                assert row==(Unsigned(seen),-seen),row
                seen+=1
            while seen<n:
                previous=seen;db.execute("SELECT id,v FROM t WHERE id >= ? ORDER BY id LIMIT 1000",(Unsigned(seen),),verify)
                assert seen>previous
            assert seen==n and db.check()==(1,n)
            assert not pathlib.Path(str(p)+".wal").exists()
            check=time.monotonic()-start
        with Database(lib,p,password=pw,journaled=journaled) as reopened:
            got=[];reopened.execute("SELECT id,v FROM t WHERE id=?",(Unsigned(n-1),),got.append);assert got==[(Unsigned(n-1),-(n-1))]
        print(f"rows={n} journaled={int(journaled)} insert_s={insert:.6f} index_s={index:.6f} verify_s={check:.6f} file_bytes={p.stat().st_size} peak_RSS_KiB={resource.getrusage(resource.RUSAGE_SELF).ru_maxrss} exact=true",flush=True)
if __name__=="__main__":
    a=argparse.ArgumentParser();a.add_argument("--library",required=True);a.add_argument("--rows",type=int,nargs="+",default=[100000,1000000]);a=a.parse_args()
    if any(n<1 for n in a.rows):a.error("positive row counts required")
    for n in a.rows:
        for j in (False,True):run(a.library,n,j)
