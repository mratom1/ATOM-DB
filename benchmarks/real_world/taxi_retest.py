"""Identical public real NYC query comparisons, native and SQLite."""
from taxi_bench import typed,Native,V
from pathlib import Path
import sqlite3,random,time,json
root=Path(__file__).resolve().parent
def bench(paths,sqlite_file,out):
 s=sqlite3.connect('file:'+str(sqlite_file)+'?mode=ro',uri=True)
 native=[Native(p,b'public benchmark only',False) for p in paths]
 try:
  keys=random.Random(1827).sample(range(1,3475227),1000)
  report={'lookup':[],'groups':[]}
  for repeat in range(2):
   st=[];ats=[[] for _ in native]
   for k in keys:
    t=time.perf_counter_ns();left=s.execute('SELECT * FROM trips WHERE id=?',(k,)).fetchone();st.append(time.perf_counter_ns()-t)
    expected=typed(left)
    for d,stats in zip(native,ats):
     rows=[];t=time.perf_counter_ns();d.run('SELECT * FROM trips WHERE id=?',(V(2,k),),on_row=rows.append);stats.append(time.perf_counter_ns()-t);assert rows==[expected]
   result={'run':repeat,'queries':len(keys),'sqlite_p95_ms':sorted(st)[949]/1e6,'native_p95_ms':{p.name:sorted(t)[949]/1e6 for p,t in zip(paths,ats)}}
   report['lookup'].append(result);print(json.dumps(result),flush=True)
  t=time.monotonic();g=dict(s.execute('SELECT payment_type,COUNT(*) FROM trips GROUP BY payment_type'));ss=time.monotonic()-t
  assert sum(g.values())==3475226
  result={'sqlite_seconds':ss,'native':{}}
  for p,d in zip(paths,native):
   rows=[];t=time.monotonic();d.run('SELECT payment_type,COUNT(*) FROM trips GROUP BY payment_type',on_row=rows.append);elapsed=time.monotonic()-t
   assert g=={(None if k.tag==0 else k.v):v.v for k,v in rows}
   explain=[];d.run('EXPLAIN SELECT payment_type,COUNT(*) FROM trips GROUP BY payment_type',on_row=explain.append)
   result['native'][p.name]={'seconds':elapsed,'groups':len(g),'plan':explain[0][0].v.decode(),'file_bytes':p.stat().st_size}
  report['groups'].append(result);print(json.dumps(result),flush=True)
  report['sqlite_bytes']=sqlite_file.stat().st_size
  out.write_text(json.dumps(report,indent=2))
 finally:
  for d in native:d.close()
  s.close()
if __name__=='__main__':
 import argparse
 p=argparse.ArgumentParser();p.add_argument('--sqlite',required=True,type=Path);p.add_argument('--out',required=True,type=Path);p.add_argument('native',nargs='+',type=Path);a=p.parse_args()
 bench(a.native,a.sqlite,a.out)
