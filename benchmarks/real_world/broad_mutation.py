"""Public real-data update/delete/insert benchmark on disposable copies.
Source databases are never mutated. Explicit durable SQLite & native transactions.
"""
import argparse,hashlib,json,os,random,shutil,sqlite3,sys,time
from pathlib import Path
sys.path.insert(0,os.environ["ATOMDB_PYTHON_SDK"])
from atomdb import Database

def digest(p):
    h=hashlib.sha256()
    with p.open("rb") as f:
        for b in iter(lambda:f.read(1024*1024),b""):h.update(b)
    return h.hexdigest()

def run(name,source_s,source_a,copy_s,copy_a,out,n,reuse=False):
    assert not copy_s.exists() and not copy_a.exists() and not out.exists()
    old_s,old_a=digest(source_s),digest(source_a)
    src=sqlite3.connect("file:"+str(source_s)+"?mode=ro",uri=True)
    s=sqlite3.connect(copy_s);src.backup(s);src.close()
    shutil.copyfile(source_a,copy_a)
    s.execute("PRAGMA journal_mode=WAL");s.execute("PRAGMA synchronous=FULL")
    a=Database(None,copy_a,password=b"public benchmark only")
    enable_seconds=0.0;reuse_report=None
    try:
        if reuse:
            t=time.monotonic();a.enable_page_reuse(refresh_growth_pages=1);enable_seconds=time.monotonic()-t
        if name=="moma":
            table="links";pk="id";scol="artist_id";acol="artist_id";value="424242";columns="id,artwork_id,artist_id"
            source_rows=s.execute("SELECT id,artwork_id FROM links ORDER BY id").fetchall()
            ids,artwork=dict(source_rows),[r[0] for r in source_rows]
            sel_sql="SELECT id,artwork_id,artist_id FROM links WHERE artist_id=424242 ORDER BY id"
            sel_native=sel_sql
        else:
            table="batting";pk="rowid";scol="teamid";acol="teamid";value="'ATOM_QA_TEST'";columns="rowid,playerid,yearid,stint,teamid"
            ids=[r[0] for r in s.execute("SELECT rowid FROM batting ORDER BY rowid")];artwork=ids
            sel_sql="SELECT rowid,playerid,yearid,stint,teamid FROM batting WHERE teamid='ATOM_QA_TEST' ORDER BY rowid"
            sel_native="SELECT id,playerid,yearid,stint,teamid FROM batting WHERE teamid='ATOM_QA_TEST' ORDER BY id"
        rng=random.Random(7421)
        old_ids=rng.sample(artwork,2*n);update,delete=old_ids[:n],old_ids[n:]
        maxid=max(artwork);newids=[maxid+i+1 for i in range(n)]
        sqlite_ops=[f"UPDATE {table} SET {scol}={value} WHERE {pk}={i}" for i in update]+[f"DELETE FROM {table} WHERE {pk}={i}" for i in delete]
        native_ops=[f"UPDATE {table} SET {acol}={value} WHERE id={i}" for i in update]+[f"DELETE FROM {table} WHERE id={i}" for i in delete]
        for ix,i in enumerate(newids):
            if name=="moma":
                v=f"({i},{ids[update[ix]]},{value})";sqlite_ops.append(f"INSERT INTO links VALUES {v}");native_ops.append(f"INSERT INTO links VALUES {v}")
            else:
                v=f"({i},'atomqa{i}',2099,1,{value})";sqlite_ops.append(f"INSERT INTO batting(rowid,playerid,yearid,stint,teamid) VALUES {v}");native_ops.append(f"INSERT INTO batting(id,playerid,yearid,stint,teamid) VALUES {v}")
        before_s, before_a=copy_s.stat().st_size,copy_a.stat().st_size
        t=time.monotonic();s.executescript("BEGIN;"+';'.join(sqlite_ops)+";COMMIT;");sqlite_seconds=time.monotonic()-t
        t=time.monotonic();a.execute("BEGIN;"+';'.join(native_ops)+";COMMIT;");native_seconds=time.monotonic()-t
        if reuse:reuse_report=a.reuse_stats()
        a.close();a=Database(None,copy_a,password=b"public benchmark only")
        exp=s.execute(sel_sql).fetchall();got=[];a.execute(sel_native,on_row=got.append);assert got==exp and len(got)>=2*n
        for i in delete:
            g=[];a.execute(f"SELECT id FROM {table} WHERE id={i}",on_row=g.append);assert not g and not s.execute(f"SELECT {pk} FROM {table} WHERE {pk}={i}").fetchall()
        # Rollback must not change the newly committed exact value.
        i=newids[0];a.execute(f"BEGIN; UPDATE {table} SET {acol}=NULL WHERE id={i}; ROLLBACK;") if name=="lahman" else a.execute(f"BEGIN; UPDATE {table} SET {acol}=42 WHERE id={i}; ROLLBACK;")
        got=[];a.execute(sel_native,on_row=got.append);assert got==exp
        expected_tables,expected_rows=(3,354029) if name=="moma" else (27,610197)
        assert a.check()==(expected_tables,expected_rows)
        assert s.execute("PRAGMA quick_check").fetchone()==("ok",)
        s.execute("PRAGMA wal_checkpoint(TRUNCATE)")
        result={"dataset":name,"update":n,"delete":n,"insert":n,"matched_changed_index_rows":len(exp),"native_seconds":native_seconds,"sqlite_seconds":sqlite_seconds,"native_before_bytes":before_a,"native_after_bytes":copy_a.stat().st_size,"sqlite_before_bytes":before_s,"sqlite_after_bytes":copy_s.stat().st_size,"native_total_rows":expected_rows,"rollback_checked":True,"source_unchanged":digest(source_s)==old_s and digest(source_a)==old_a,"reuse_enabled":reuse,"reuse_enable_seconds":enable_seconds,"reuse_stats":reuse_report}
        assert result["source_unchanged"]
        print(json.dumps(result),flush=True);out.write_text(json.dumps(result,indent=2))
    finally:a.close();s.close()
if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("dataset",choices=("moma","lahman"));p.add_argument("sqlite",type=Path);p.add_argument("native",type=Path);p.add_argument("sqlite_copy",type=Path);p.add_argument("native_copy",type=Path);p.add_argument("out",type=Path);p.add_argument("--count",type=int,default=100);p.add_argument("--reuse",action="store_true");a=p.parse_args()
    if not 1<=a.count<=1000:raise ValueError("bounded count 1..1000")
    run(a.dataset,a.sqlite,a.native,a.sqlite_copy,a.native_copy,a.out,a.count,a.reuse)
