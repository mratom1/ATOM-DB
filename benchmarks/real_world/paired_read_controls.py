"""Alternate same-process equal-cache read controls across two native ABIs.
Each DB is a separate exclusive file copy; never changes source data.
"""
import argparse,hashlib,json,math,random,shutil,sqlite3,sys,time,statistics,os
from pathlib import Path
sys.path.insert(0,os.environ["ATOMDB_PYTHON_SDK"])
from atomdb import Database,AtomError
from dml_public_projection import configs,digest,PW
def p95(v):return sorted(v)[math.ceil(.95*len(v))-1]/1e6
def run(d,root,base,candidate):
    _,table,_,_,_=configs(d,root)
    sp=root/f"{d}-projection.sqlite";ap=root/f"{d}-projection.atomdb"
    sh=[digest(x) for x in (sp,ap)]
    sq=sqlite3.connect("file:"+str(sp)+"?mode=ro",uri=True)
    total=sq.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0]
    ids=random.Random(7331).sample(range(1,total+1),5000)
    rows=[sq.execute(f"SELECT * FROM {table} WHERE id=?",(id,)).fetchone() for id in ids]
    if any(r is None for r in rows):
        ids=random.Random(7331).sample([r[0] for r in sq.execute(f"SELECT id FROM {table} ORDER BY id")],5000)
        rows=[sq.execute(f"SELECT * FROM {table} WHERE id=?",(id,)).fetchone() for id in ids]
    sq.close()
    files=[root/f"{d}-paired-{v}.atomdb" for v in ("baseline","candidate")]
    for x in files:assert not x.exists();shutil.copyfile(ap,x)
    db=[Database(lib,p,password=PW) for lib,p in zip((base,candidate),files)]
    wall=[[],[]];cpu=[[],[]]
    def get(k,id):
        got=[];db[k].execute(f"SELECT * FROM {table} WHERE id={id}",on_row=got.append)
        return tuple(got[0]) if got else None
    try:
        for id,want in zip(ids,rows):
            for k in (0,1):assert get(k,id)==want
        for i,(id,want) in enumerate(zip(ids,rows)):
            for k in ((0,1) if i%2==0 else (1,0)):
                start=time.perf_counter_ns();c0=time.process_time_ns();got=get(k,id)
                wall[k].append(time.perf_counter_ns()-start);cpu[k].append(time.process_time_ns()-c0)
                assert got==want
    finally:
        for x in db:x.close()
    assert [digest(x) for x in (sp,ap)]==sh
    print(json.dumps({"dataset":d,"exact_rows_per_native":len(ids),"lookup_wall_p95_ms_baseline":p95(wall[0]),"lookup_wall_p95_ms_candidate":p95(wall[1]),"lookup_cpu_p95_ms_baseline":p95(cpu[0]),"lookup_cpu_p95_ms_candidate":p95(cpu[1]),"source_unchanged":True}),flush=True)
    # Read identical post-update copies for paired grouping. MoMA control
    # dropped artwork_id index after the update on both native variants.
    control=[root/f"{d}-control-{v}-cache-r3.atomdb" for v in ("baseline","candidate")]
    hashes=[digest(x) for x in control]
    db=[Database(lib,p,password=PW) for lib,p in zip((base,candidate),control)]
    indexed,unindexed={"moma":("artist_id","artwork_id"),"lahman":("teamid","stint"),"nyc":("payment_type","fare_amount")}[d]
    try:
        for col,bounded in ((indexed,False),(unindexed,False),(unindexed,True)):
            q=f"SELECT {col},COUNT(*) FROM {table}"+(" WHERE id<=1000" if bounded else "")+f" GROUP BY {col}"
            all_times=[[],[]];all_cpu=[[],[]];wanted=None;failure=[]
            for i in range(3):
                for k in ((0,1) if i%2==0 else (1,0)):
                    got={};start=time.perf_counter();c0=time.process_time()
                    try:db[k].execute(q,on_row=lambda x:got.__setitem__(x[0],x[1]))
                    except AtomError as e:failure.append((k,str(e)));continue
                    all_times[k].append(time.perf_counter()-start);all_cpu[k].append(time.process_time()-c0)
                    if wanted is None:wanted=got
                    else:assert got==wanted
            if failure:
                assert len(failure)==6 and all("aggregation memory budget exceeded" in msg for _,msg in failure)
            print(json.dumps({"dataset":d,"column":col,"bounded":bounded,"wall_baseline":statistics.median(all_times[0]) if all_times[0] else None,"wall_candidate":statistics.median(all_times[1]) if all_times[1] else None,"cpu_baseline":statistics.median(all_cpu[0]) if all_cpu[0] else None,"cpu_candidate":statistics.median(all_cpu[1]) if all_cpu[1] else None,"all_results_exact":not failure,"matching_budget_failure":bool(failure)}),flush=True)
    finally:
        for x in db:x.close()
    assert [digest(x) for x in control]==hashes
if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("dataset",choices=("moma","lahman","nyc"));p.add_argument("root",type=Path);p.add_argument("baseline");p.add_argument("candidate");a=p.parse_args();run(a.dataset,a.root,a.baseline,a.candidate)
