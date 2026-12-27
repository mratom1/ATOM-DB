"""Same public taxi dataset, equal payment-type index, native exact checks."""
from native_typed_abi import *
import shutil,sqlite3,argparse,statistics
from pathlib import Path
p=argparse.ArgumentParser();p.add_argument('source',type=Path);p.add_argument('destination',type=Path);p.add_argument('sqlite_indexed',type=Path);p.add_argument('report',type=Path);a=p.parse_args()
assert not a.destination.exists()
shutil.copyfile(a.source,a.destination)
d=Native(a.destination,b'public benchmark only',False)
s=sqlite3.connect('file:'+str(a.sqlite_indexed)+'?mode=ro',uri=True)
try:
 t=time.monotonic();d.run('CREATE INDEX ix_payment_type ON trips(payment_type)');build=time.monotonic()-t
 print(json.dumps({'native_index_seconds':build,'bytes':a.destination.stat().st_size}),flush=True)
 t=time.monotonic();assert d.check()==(1,3475226);check=time.monotonic()-t
 q='SELECT payment_type,COUNT(*) FROM trips GROUP BY payment_type'
 expected=dict(s.execute(q));times=[];sqltimes=[]
 for _ in range(5):
  rows=[];t=time.monotonic();d.run(q,on_row=rows.append);times.append(time.monotonic()-t)
  assert expected=={(None if k.tag==0 else k.v):v.v for k,v in rows}
  t=time.monotonic();assert dict(s.execute(q))==expected;sqltimes.append(time.monotonic()-t)
 ex=[];d.run('EXPLAIN '+q,on_row=ex.append)
 result={'native_index_seconds':build,'native_integrity_seconds':check,'native_bytes':a.destination.stat().st_size,'sqlite_bytes':a.sqlite_indexed.stat().st_size,'native_group_seconds':times,'sqlite_group_seconds':sqltimes,'native_group_median_s':statistics.median(times),'sqlite_group_median_s':statistics.median(sqltimes),'groups':len(expected),'rows':sum(expected.values()),'plan':ex[0][0].v.decode()}
 print(json.dumps(result),flush=True);a.report.write_text(json.dumps(result,indent=2))
finally:d.close();s.close()
