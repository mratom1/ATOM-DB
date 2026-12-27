"""Paired exact native encrypted group counts vs SQLite, retaining full source hashes."""
import argparse, json, sqlite3, statistics, time, shutil, tempfile, random
from pathlib import Path
from dml_public_projection import configs, digest, PW
from atomdb import Database, AtomError

def run(dataset, root, baseline, candidate):
    _, table, _, _, _ = configs(dataset, root)
    src = root / f"{dataset}-projection.atomdb"
    sqlite = root / f"{dataset}-projection.sqlite"
    original = (digest(src), digest(sqlite))
    groups = {"moma": (("artist_id", None),("artwork_id","ix_0")),
              "lahman": (("teamid",None),("stint",None)),
              "nyc": (("payment_type",None),("fare_amount",None))}[dataset]
    with tempfile.TemporaryDirectory(dir=root,prefix="group-count-") as work:
        for col,drop_index in groups:
            paths=[Path(work)/f"{i}.atomdb" for i in range(2)]
            for path in paths:
                shutil.copyfile(src,path)
                if drop_index:
                    with Database(baseline,path,password=PW) as db:
                        db.execute(f"DROP INDEX {drop_index}")
            hashes=[digest(p) for p in paths]
            sql=f"SELECT {col},COUNT(*) FROM {table} GROUP BY {col} ORDER BY {col}"
            q=sql.replace(f"FROM {table}",f"FROM {table} NOT INDEXED") if drop_index else sql
            with sqlite3.connect("file:"+str(sqlite)+"?mode=ro",uri=True) as sq:
                expected=list(sq.execute(q))
            wall=[[],[]];cpu=[[],[]];failures=[];sqlite_wall=[];sqlite_cpu=[]
            for i in range(3):
                # SQLite reference uses the same columns, ordering and
                # callback-equivalent row equality; it is plaintext.
                with sqlite3.connect("file:"+str(sqlite)+"?mode=ro",uri=True) as sq:
                    start=time.perf_counter();c0=time.process_time();n=0
                    for n,row in enumerate(sq.execute(q),1):assert row==expected[n-1]
                    sqlite_wall.append(time.perf_counter()-start);sqlite_cpu.append(time.process_time()-c0)
                    assert n==len(expected)
                for k in ((0,1) if i%2==0 else (1,0)):
                    with Database((baseline,candidate)[k],paths[k],password=PW) as db:
                        n=0
                        def compare(row):
                            nonlocal n
                            assert tuple(row)==expected[n], (dataset,col,n,row,expected[n])
                            n+=1
                        start=time.perf_counter();c0=time.process_time()
                        try:
                            db.execute(sql,on_row=compare)
                        except AtomError as e:
                            assert k==0 and n==0 and "aggregation memory budget exceeded" in str(e),(k,n,e)
                            failures.append(str(e));continue
                        wall[k].append(time.perf_counter()-start);cpu[k].append(time.process_time()-c0)
                        assert n==len(expected)
            assert [digest(p) for p in paths]==hashes
            print(json.dumps({"dataset":dataset,"column":col,"groups":len(expected),"counts_exact_against_sqlite":True,
                "baseline_budget_failure":len(failures),"baseline_wall_s":statistics.median(wall[0]) if wall[0] else None,
                "candidate_wall_s":statistics.median(wall[1]),"baseline_cpu_s":statistics.median(cpu[0]) if cpu[0] else None,
                "candidate_cpu_s":statistics.median(cpu[1]),"sqlite_plaintext_wall_s":statistics.median(sqlite_wall),"sqlite_plaintext_cpu_s":statistics.median(sqlite_cpu),"native_sources_unchanged":True}),flush=True)
            for p in paths:p.unlink()
    assert (digest(src),digest(sqlite))==original

def warm_controls(dataset,root,baseline,candidate,batch_stint=False):
    _,table,_,_,_=configs(dataset,root)
    src=root/f"{dataset}-projection.atomdb"; sqlite=root/f"{dataset}-projection.sqlite"
    before=(digest(src),digest(sqlite))
    groups={"moma":["artist_id"],"lahman":["teamid","stint"],"nyc":["payment_type","fare_amount"]}[dataset]
    if batch_stint:
        assert dataset=="lahman";groups=["stint"]
    with tempfile.TemporaryDirectory(dir=root,prefix="warm-group-") as work:
        paths=[Path(work)/f"{i}.atomdb" for i in range(2)]
        for path in paths:shutil.copyfile(src,path)
        hashes=[digest(p) for p in paths]
        db=[Database(lib,p,password=PW) for lib,p in zip((baseline,candidate),paths)]
        try:
            for col in groups:
                sql=f"SELECT {col},COUNT(*) FROM {table} GROUP BY {col} ORDER BY {col}"
                with sqlite3.connect("file:"+str(sqlite)+"?mode=ro",uri=True) as sq:expected=list(sq.execute(sql))
                def perform(i):
                    start=time.perf_counter();c0=time.process_time()
                    if batch_stint:
                        for _ in range(10):
                            got=[];db[i].execute(sql,on_row=got.append);assert [tuple(r) for r in got]==expected
                        wall=time.perf_counter()-start;cpu=time.process_time()-c0
                    else:
                        got=[];db[i].execute(sql,on_row=got.append)
                        wall=time.perf_counter()-start;cpu=time.process_time()-c0
                        assert [tuple(r) for r in got]==expected
                    return wall,cpu
                perform(0);perform(1)
                results=[[],[]];rng=random.Random(932 if batch_stint else 20261227)
                loops=9 if batch_stint else 15
                for _ in range(loops):
                    order=[0,1];rng.shuffle(order)
                    for i in order:results[i].append(perform(i))
                print(json.dumps({"dataset":dataset,"column":col,"groups":len(expected),"loops":loops,"queries_per_loop":10 if batch_stint else 1,"counts_exact_against_sqlite":True,
                    "baseline_wall_s":statistics.median(v[0] for v in results[0]),"candidate_wall_s":statistics.median(v[0] for v in results[1]),
                    "baseline_cpu_s":statistics.median(v[1] for v in results[0]),"candidate_cpu_s":statistics.median(v[1] for v in results[1]),
                    "paired_cpu_ratio_median":statistics.median(b[1]/a[1] for a,b in zip(*results)),"raw_pairs":results}),flush=True)
        finally:
            for d in db:d.close()
        assert [digest(p) for p in paths]==hashes
    assert (digest(src),digest(sqlite))==before

if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("dataset",choices=("moma","lahman","nyc"));p.add_argument("root",type=Path);p.add_argument("baseline");p.add_argument("candidate");p.add_argument("--warm-controls",action="store_true");p.add_argument("--batch-stint",action="store_true")
    a=p.parse_args()
    if a.warm_controls or a.batch_stint:warm_controls(a.dataset,a.root,a.baseline,a.candidate,batch_stint=a.batch_stint)
    else:run(a.dataset,a.root,a.baseline,a.candidate)
