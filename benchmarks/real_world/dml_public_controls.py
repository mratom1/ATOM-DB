"""Regression controls for projected COW workload, no competing tasks."""
import argparse,hashlib,json,os,random,resource,shutil,sqlite3,sys,time,math
from pathlib import Path
sys.path.insert(0,os.environ["ATOMDB_PYTHON_SDK"])
from atomdb import Database,AtomError
from dml_public_projection import configs,digest,literal,PW
def p95_ms(values):
    return sorted(values)[math.ceil(len(values)*.95)-1]/1e6
def run(d,root,variant,tag=""):
    _,t,cols,_,_=configs(d,root)
    indexed,unindexed,newvalue={
        "moma":("artist_id","artwork_id",424242),
        "lahman":("teamid","stint","ATOM_QA_TEST"),
        "nyc":("payment_type","fare_amount",99)
    }[d]
    a_path=root/f"{d}-projection.atomdb";s_path=root/f"{d}-projection.sqlite"
    original=[digest(p) for p in (s_path,a_path)]
    src=sqlite3.connect("file:"+str(s_path)+"?mode=ro",uri=True)
    total=src.execute(f"SELECT COUNT(*) FROM {t}").fetchone()[0]
    ids=random.Random(7421).sample(range(1,total+1),1000)
    expected=[src.execute(f"SELECT * FROM {t} WHERE id=?",(id,)).fetchone() for id in ids]
    if any(r is None for r in expected):
        ids=random.Random(7421).sample([r[0] for r in src.execute(f"SELECT id FROM {t} ORDER BY id")],1000)
        expected=[src.execute(f"SELECT * FROM {t} WHERE id=?",(id,)).fetchone() for id in ids]
    assert all(r is not None for r in expected)
    def group_sql(col,bounded=False):return f"SELECT {col},COUNT(*) FROM {t}"+(" WHERE id<=1000" if bounded else "")+f" GROUP BY {col}"
    groups={col:dict(src.execute(group_sql(col)).fetchall()) for col in (indexed,unindexed)};bounded_groups=dict(src.execute(group_sql(unindexed,True)).fetchall())
    sqlite=variant=="sqlite";dest=root/f"{d}-control-{variant}{tag}.{ 'sqlite' if sqlite else 'atomdb'}"
    assert not dest.exists()
    if sqlite:
        db=sqlite3.connect(dest);src.backup(db);db.execute("PRAGMA journal_mode=WAL");db.execute("PRAGMA synchronous=FULL")
        def row(id):return db.execute(f"SELECT * FROM {t} WHERE id=?",(id,)).fetchone()
        def group(col,bounded=False):return dict(db.execute(group_sql(col,bounded)).fetchall())
    else:
        shutil.copyfile(a_path,dest);db=Database(None,dest,password=PW)
        def row(id):
            got=[];db.execute(f"SELECT * FROM {t} WHERE id={id}",on_row=got.append);return tuple(got[0]) if got else None
        def group(col,bounded=False):
            got={};db.execute(group_sql(col,bounded),on_row=lambda x:got.__setitem__(x[0],x[1]));return got
    src.close()
    for id,want in zip(ids,expected):assert row(id)==want
    times=[]
    for id,want in zip(ids,expected):
        start=time.perf_counter_ns();actual=row(id);times.append(time.perf_counter_ns()-start);assert actual==want
    start=time.monotonic();cpu0=time.process_time();g=group(indexed);indexed_s=time.monotonic()-start;indexed_cpu=time.process_time()-cpu0;assert g==groups[indexed]
    before=dest.stat().st_size
    sql=";".join(f"UPDATE {t} SET {indexed}={literal(newvalue)} WHERE id={id}" for id in ids)
    start=time.monotonic();cpu0=time.process_time()
    if sqlite:db.executescript("BEGIN;"+sql+";COMMIT;")
    else:db.execute("BEGIN;"+sql+";COMMIT;")
    update_s=time.monotonic()-start;update_cpu=time.process_time()-cpu0
    if sqlite:db.execute("PRAGMA wal_checkpoint(TRUNCATE)");db.close();db=sqlite3.connect(dest)
    else:db.close();db=Database(None,dest,password=PW)
    after_update=dest.stat().st_size
    pos=1+[n for n,_ in cols].index(indexed)
    for id,old in zip(ids,expected):
        want=list(old);want[pos]=newvalue;assert row(id)==tuple(want)
    if sqlite:assert db.execute("PRAGMA quick_check").fetchone()==("ok",) and db.execute(f"SELECT COUNT(*) FROM {t}").fetchone()[0]==total
    else:assert db.check()==(1,total)
    # MoMA has two indexed value columns. Drop artwork_id's index on this
    # disposable copy only, after measuring writes; group it without index.
    if d=="moma":
        if sqlite:db.execute("DROP INDEX ix_0");db.commit()
        else:db.execute("DROP INDEX ix_0")
    full_group_error=None;start=time.monotonic();cpu0=time.process_time()
    try:
        g=group(unindexed);full_group_s=time.monotonic()-start;full_group_cpu=time.process_time()-cpu0;assert g==groups[unindexed]
    except AtomError as e:
        full_group_s=None;full_group_cpu=None;full_group_error=str(e)
    start=time.monotonic();cpu0=time.process_time();g=group(unindexed,True);unindexed_s=time.monotonic()-start;unindexed_cpu=time.process_time()-cpu0;assert g==bounded_groups
    db.close()
    assert [digest(p) for p in (s_path,a_path)]==original
    print(json.dumps({"dataset":d,"variant":variant,"run_tag":tag,"rows":total,"lookup_p95_ms":p95_ms(times),"indexed_group":indexed,"indexed_group_s":indexed_s,"indexed_group_cpu_s":indexed_cpu,"unindexed_group":unindexed,"unindexed_group_full_s":full_group_s,"unindexed_group_full_cpu_s":full_group_cpu,"unindexed_group_full_error":full_group_error,"unindexed_group_bounded_id_le_1000_s":unindexed_s,"unindexed_group_bounded_cpu_s":unindexed_cpu,"update_1000_s":update_s,"update_1000_cpu_s":update_cpu,"update_growth_bytes":after_update-before,"peak_rss_kib_linux":resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,"exact_lookup_rows":len(ids),"exact_updated_rows":len(ids),"exact_indexed_and_bounded_groups":True,"exact_full_unindexed_group":full_group_error is None,"reopen_integrity":True,"source_unchanged":True}),flush=True)
if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("dataset",choices=("moma","lahman","nyc"));p.add_argument("root",type=Path);p.add_argument("variant",choices=("sqlite","baseline","candidate"));p.add_argument("--tag",default="");a=p.parse_args();run(a.dataset,a.root,a.variant,a.tag)
