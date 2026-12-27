"""Deterministic wide-row workloads, same indexed encrypted copies."""
import argparse,hashlib,json,os,random,resource,shutil,sqlite3,sys,time
from pathlib import Path
sys.path.insert(0,os.environ["ATOMDB_PYTHON_SDK"])
from atomdb import Database
from dml_public_projection import digest,literal,PW
def row(id,width):
    return (id,id%31,f"tag{id%257:03d}",hashlib.shake_256(id.to_bytes(8,"little")).hexdigest(width//2))
def run(root,width,total,count,baseline,candidate):
    p=root/f"wide-{width}.sqlite";a=root/f"wide-{width}.atomdb"
    assert not p.exists() and not a.exists()
    s=sqlite3.connect(p);s.execute("PRAGMA journal_mode=WAL");s.execute("PRAGMA synchronous=FULL")
    s.execute("CREATE TABLE t(id INTEGER PRIMARY KEY,g INTEGER,tag TEXT,payload TEXT)")
    with s:s.executemany("INSERT INTO t VALUES(?,?,?,?)",(row(i,width) for i in range(1,total+1)))
    db=Database(baseline,a,create=True,password=PW)
    db.execute("CREATE TABLE t(id UNSIGNED PRIMARY KEY,g INTEGER,tag TEXT,payload TEXT)")
    assert db.bulk_insert_sorted("t",s.execute("SELECT * FROM t ORDER BY id"))==total
    for q in ("CREATE INDEX ig ON t(g)","CREATE INDEX it ON t(tag)","CREATE INDEX ic ON t(g,tag)"):
        s.execute(q);db.execute(q)
    s.commit();s.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    expected=iter(s.execute("SELECT * FROM t ORDER BY id"));n=0
    def compare(r):
        nonlocal n
        assert tuple(r)==next(expected);n+=1
    db.execute("SELECT * FROM t ORDER BY id",on_row=compare);assert next(expected,None) is None and n==total
    assert db.check()==(1,total);db.close();s.close()
    sh=[digest(p),digest(a)];ids=random.Random(442).sample(range(1,total+1),count)
    data=[row(i,width) for i in ids]
    dele=";".join(f"DELETE FROM t WHERE id={i}" for i in ids)
    ins=";".join("INSERT INTO t VALUES("+",".join(literal(v) for v in r)+")" for r in data)
    assert len(ins.encode())<1024*1024
    for variant,lib in (("baseline",baseline),("candidate",candidate)):
        dest=root/f"wide-{width}-{variant}.atomdb";assert not dest.exists();shutil.copyfile(a,dest)
        db=Database(lib,dest,password=PW);before=dest.stat().st_size
        def get(id):
            out=[];db.execute(f"SELECT * FROM t WHERE id={id}",on_row=out.append);return tuple(out[0]) if out else None
        assert all(get(i)==r for i,r in zip(ids,data))
        t=time.monotonic();cpu=time.process_time();db.execute("BEGIN;"+dele+";COMMIT;");d=time.monotonic()-t;dc=time.process_time()-cpu
        assert all(get(i) is None for i in ids)
        t=time.monotonic();cpu=time.process_time();db.execute("BEGIN;"+ins+";COMMIT;");i=time.monotonic()-t;ic=time.process_time()-cpu
        db.close();db=Database(lib,dest,password=PW)
        assert all(get(id)==r for id,r in zip(ids,data)) and db.check()==(1,total)
        db.close();assert [digest(p),digest(a)]==sh
        print(json.dumps({"width_bytes":width,"rows":total,"mode":variant,"exact_deleted_restored_rows":count,"delete_insert_s":d+i,"cpu_s":dc+ic,"growth_bytes":dest.stat().st_size-before,"peak_process_rss_kib_linux":resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,"source_unchanged":True,"reopened_integrity":True}),flush=True)
if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("root",type=Path);p.add_argument("baseline");p.add_argument("candidate");a=p.parse_args()
    run(a.root,4096,20000,100,a.baseline,a.candidate)
    run(a.root,65536,2000,12,a.baseline,a.candidate)
