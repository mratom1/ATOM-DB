"""Public-table projected DML comparison. Full row counts, explicit projected columns.
Each engine uses the same durable work; native encrypted, SQLite plaintext WAL FULL.
"""
import argparse,csv,hashlib,json,math,os,random,shutil,sqlite3,sys,time
try: import resource
except ImportError: resource=None
from pathlib import Path
sys.path.insert(0,os.environ["ATOMDB_PYTHON_SDK"])
from atomdb import Database
PW=b"public benchmark only"
def digest(path):
    with path.open("rb") as f:return hashlib.file_digest(f,"sha256").hexdigest()
def configs(dataset,root):
    if dataset=="moma":
        p=root/"Artworks.data.csv"
        def rows():
            i=0
            with p.open(encoding="utf-8-sig",newline="") as f:
                for v in csv.DictReader(f):
                    for a in v["ConstituentID"].split(","):
                        a=a.strip()
                        if a.isdigit():
                            i+=1;yield i,int(v["ObjectID"]),int(a)
        return p,"links",[("artwork_id","INTEGER"),("artist_id","INTEGER")],["artwork_id","artist_id"],rows
    if dataset=="lahman":
        p=root/"lahman.sqlite"
        def rows():
            s=sqlite3.connect("file:"+str(p)+"?mode=ro",uri=True)
            try:yield from s.execute("SELECT rowid,playerid,yearid,stint,teamid FROM batting ORDER BY rowid")
            finally:s.close()
        return p,"batting",[("playerid","TEXT"),("yearid","INTEGER"),("stint","INTEGER"),("teamid","TEXT")],["teamid","playerid,yearid"],rows
    if dataset=="nyc":
        import pyarrow.parquet as pq
        p=root/"yellow-2025-01.parquet"
        def rows():
            f=pq.ParquetFile(p); names={n.lower():n for n in f.schema_arrow.names}
            i=0
            for b in f.iter_batches(batch_size=8192,columns=[names[n] for n in cols]):
                for r in zip(*(b.column(j).to_pylist() for j in range(len(cols)))):
                    i+=1;yield i,*r
        cols=["vendorid","payment_type","trip_distance","fare_amount","store_and_fwd_flag"]
        return p,"trips",[(cols[0],"INTEGER"),(cols[1],"INTEGER"),(cols[2],"REAL"),(cols[3],"REAL"),(cols[4],"TEXT")],["payment_type","vendorid","store_and_fwd_flag"],rows
    raise ValueError(dataset)
def prep(d,root):
    source,t,cols,indexes,rows=configs(d,root);sha=digest(source)
    s_path=root/f"{d}-projection.sqlite";a_path=root/f"{d}-projection.atomdb"
    assert not s_path.exists() and not a_path.exists()
    s=sqlite3.connect(s_path);s.execute("PRAGMA journal_mode=WAL");s.execute("PRAGMA synchronous=FULL")
    a=Database(None,a_path,create=True,password=PW)
    fields=",".join(f"{n} {typ}" for n,typ in cols)
    s.execute(f"CREATE TABLE {t}(id INTEGER PRIMARY KEY,{fields})")
    a.execute(f"CREATE TABLE {t}(id UNSIGNED PRIMARY KEY,{fields})")
    with s:s.executemany(f"INSERT INTO {t} VALUES("+",".join("?" for _ in range(len(cols)+1))+")",rows())
    total=s.execute(f"SELECT COUNT(*) FROM {t}").fetchone()[0]
    assert a.bulk_insert_sorted(t,s.execute(f"SELECT * FROM {t} ORDER BY id"))==total
    for i,index in enumerate(indexes):
        q=f"CREATE INDEX ix_{i} ON {t}({index})"
        s.execute(q);a.execute(q)
    s.commit();s.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    a.close();a=Database(None,a_path,password=PW)
    expected=iter(s.execute(f"SELECT * FROM {t} ORDER BY id"));count=0
    def verify(r):
        nonlocal count
        v=next(expected)
        if tuple(r)!=v:raise AssertionError((v,tuple(r)))
        count+=1
    a.execute(f"SELECT * FROM {t} ORDER BY id",on_row=verify)
    assert next(expected,None) is None and count==total and a.check()==(1,total)
    a.close();s.close();assert digest(source)==sha
    print(json.dumps({"dataset":d,"projected_columns":[n for n,_ in cols],"rows":total,"source_sha256":sha,"source_unchanged":True,"exact_all_rows":True,"native_indexes":indexes,"native_bytes":a_path.stat().st_size,"sqlite_bytes":s_path.stat().st_size}),flush=True)
def literal(v):
    if v is None:return "NULL"
    if isinstance(v,str):return "'"+v.replace("'","''")+"'"
    if isinstance(v,int):return str(v)
    if isinstance(v,float) and math.isfinite(v):return repr(v)
    raise ValueError("unsupported value")
def run(d,root,variant,tag=""):
    _,t,_,_,_=configs(d,root)
    s_path=root/f"{d}-projection.sqlite";a_path=root/f"{d}-projection.atomdb"
    sh=[digest(x) for x in (s_path,a_path)]
    s=sqlite3.connect("file:"+str(s_path)+"?mode=ro",uri=True);total=s.execute(f"SELECT COUNT(*) FROM {t}").fetchone()[0]
    # Public fixture uses sequential IDs; Lahman rowid can have gaps.
    ids=random.Random(7421).sample(range(1,total+1),1000)
    rows=[s.execute(f"SELECT * FROM {t} WHERE id=?",(id,)).fetchone() for id in ids]
    if any(r is None for r in rows):
        ids=random.Random(7421).sample([r[0] for r in s.execute(f"SELECT id FROM {t} ORDER BY id")],1000)
        rows=[s.execute(f"SELECT * FROM {t} WHERE id=?",(id,)).fetchone() for id in ids]
    assert all(r is not None for r in rows)
    dele=";".join(f"DELETE FROM {t} WHERE id={id}" for id in ids)
    ins=";".join(f"INSERT INTO {t} VALUES("+",".join(literal(v) for v in r)+")" for r in rows)
    if variant=="sqlite":
        dest=root/f"{d}-projection-{variant}{tag}.sqlite";assert not dest.exists()
        db=sqlite3.connect(dest);s.backup(db);s.close();db.execute("PRAGMA journal_mode=WAL");db.execute("PRAGMA synchronous=FULL")
        before=dest.stat().st_size
        t0=time.monotonic();c0=time.process_time();db.executescript("BEGIN;"+dele+";COMMIT;");delete_s=time.monotonic()-t0;delete_cpu=time.process_time()-c0
        assert all(db.execute(f"SELECT id FROM {t} WHERE id=?",(id,)).fetchone() is None for id in ids)
        t0=time.monotonic();c0=time.process_time();db.executescript("BEGIN;"+ins+";COMMIT;");insert_s=time.monotonic()-t0;insert_cpu=time.process_time()-c0
        db.execute("PRAGMA wal_checkpoint(TRUNCATE)");db.close();db=sqlite3.connect(dest)
        assert all(db.execute(f"SELECT * FROM {t} WHERE id=?",(id,)).fetchone()==r for id,r in zip(ids,rows))
        assert db.execute("PRAGMA quick_check").fetchone()==("ok",) and db.execute(f"SELECT COUNT(*) FROM {t}").fetchone()[0]==total
        db.close()
    else:
        dest=root/f"{d}-projection-{variant}{tag}.atomdb";assert not dest.exists()
        s.close();shutil.copyfile(a_path,dest);db=Database(None,dest,password=PW)
        before=dest.stat().st_size
        def get(id):
            result=[];db.execute(f"SELECT * FROM {t} WHERE id={id}",on_row=result.append)
            return tuple(result[0]) if result else None
        assert all(get(id)==r for id,r in zip(ids,rows))
        t0=time.monotonic();c0=time.process_time();db.execute("BEGIN;"+dele+";COMMIT;");delete_s=time.monotonic()-t0;delete_cpu=time.process_time()-c0
        assert all(get(id) is None for id in ids)
        t0=time.monotonic();c0=time.process_time();db.execute("BEGIN;"+ins+";COMMIT;");insert_s=time.monotonic()-t0;insert_cpu=time.process_time()-c0
        db.close();db=Database(None,dest,password=PW)
        assert all(get(id)==r for id,r in zip(ids,rows)) and db.check()==(1,total)
        db.close()
    assert [digest(x) for x in (s_path,a_path)]==sh
    print(json.dumps({"dataset":d,"mode":variant,"run_tag":tag,"rows":total,"exact_changed_rows":len(ids),"delete_seconds":delete_s,"insert_seconds":insert_s,"delete_cpu_seconds":delete_cpu,"insert_cpu_seconds":insert_cpu,"before_bytes":before,"after_bytes":dest.stat().st_size,"growth_bytes":dest.stat().st_size-before,"source_unchanged":True,"reopened_integrity":True,"peak_rss_kib_linux":resource.getrusage(resource.RUSAGE_SELF).ru_maxrss if resource and sys.platform.startswith("linux") else None}),flush=True)
if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("dataset",choices=("moma","lahman","nyc"));p.add_argument("root",type=Path);p.add_argument("variant",choices=("prep","sqlite","old","new","baseline","candidate"));p.add_argument("--tag",default="");a=p.parse_args()
    if a.variant=="prep":prep(a.dataset,a.root)
    else:run(a.dataset,a.root,a.variant,a.tag)
