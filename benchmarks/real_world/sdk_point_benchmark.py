"""Paired existing prepared SDK SQL vs additive local primary key ABI."""
import argparse,hashlib,json,math,os,random,sqlite3,statistics,sys,shutil,tempfile,time
from pathlib import Path
sys.path.insert(0,os.environ["ATOMDB_PYTHON_SDK"])
from atomdb import Database,Unsigned
def digest(p):
 with p.open('rb') as f:return hashlib.file_digest(f,'sha256').hexdigest()
def run(ds,root,baseline,candidate,ids):
 table={'moma':'links','lahman':'batting','nyc':'trips'}[ds];q=f'SELECT * FROM {table} WHERE id=?'
 src=root/f'{ds}-projection.atomdb';sp=root/f'{ds}-projection.sqlite';before=(digest(src),digest(sp))
 sq=sqlite3.connect('file:'+str(sp)+'?mode=ro',uri=True);expected=[sq.execute(q,(n,)).fetchone() for n in ids];sq.close()
 for cap in [8,32]:
  with tempfile.TemporaryDirectory(dir=root,prefix='sdk-point-') as tmp:
   paths=[Path(tmp)/str(i) for i in range(3)]
   for p in paths:shutil.copyfile(src,p)
   hashes=[digest(p) for p in paths]
   db=[Database(l,p,password=b'public benchmark only') for l,p in zip([baseline,candidate,candidate],paths)]
   try:
    for d in db:d.configure_buffers(cap*1024**2,8*1024**2)
    def get(i,n):
     if i==2:return db[i].get(table,n)
     got=[];db[i].execute(q,(Unsigned(n),),on_row=got.append);return tuple(got[0]) if len(got)==1 else None
    for n,want in zip(ids,expected):
     for i in range(3):assert get(i,n)==want
    wall=[[],[],[]];cpu=[[],[],[]];rng=random.Random(int(os.environ.get("ATOMDB_POINT_RUN_SEED","4327")))
    for n,want in zip(ids,expected):
     order=[0,1,2];rng.shuffle(order)
     for i in order:
      t=time.perf_counter_ns();c=time.process_time_ns();got=get(i,n)
      wall[i].append(time.perf_counter_ns()-t);cpu[i].append(time.process_time_ns()-c);assert got==want
    for i,name in enumerate(['baseline_prepared','candidate_prepared','candidate_direct']):
     print(json.dumps({'dataset':ds,'cache_mib':cap,'mode':name,'exact_rows':len(ids),'p50_ms':statistics.median(wall[i])/1e6,'p95_ms':sorted(wall[i])[math.ceil(.95*len(ids))-1]/1e6,'cpu_p50_ms':statistics.median(cpu[i])/1e6,'cpu_p95_ms':sorted(cpu[i])[math.ceil(.95*len(ids))-1]/1e6}),flush=True)
   finally:
    for d in db:d.close()
   assert [digest(p) for p in paths]==hashes
 assert (digest(src),digest(sp))==before
if __name__=='__main__':
 p=argparse.ArgumentParser();p.add_argument('ds');p.add_argument('root',type=Path);p.add_argument('baseline');p.add_argument('candidate');p.add_argument("ids",type=Path,nargs="?");a=p.parse_args()
 if a.ids:ids=[int(x) for x in a.ids.read_text().splitlines()]
 else:
  table={'moma':'links','lahman':'batting','nyc':'trips'}[a.ds]
  sq=sqlite3.connect('file:'+str(a.root/f'{a.ds}-projection.sqlite')+'?mode=ro',uri=True);rng=random.Random(7331)
  n=sq.execute(f'SELECT COUNT(*) FROM {table}').fetchone()[0];ids=rng.sample(range(1,n+1),5000)
  if any(sq.execute(f'SELECT id FROM {table} WHERE id=?',(x,)).fetchone() is None for x in ids):
   ids=rng.sample([r[0] for r in sq.execute(f'SELECT id FROM {table} ORDER BY id')],5000)
  sq.close()
 run(a.ds,a.root,a.baseline,a.candidate,ids)
