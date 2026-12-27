"""Public NYC taxi SQLite reference with equivalent scalar column values."""
from taxi_bench import *
import sqlite3
p=root/'nyc-taxi.sqlite'
if p.exists():raise FileExistsError(p)
db=sqlite3.connect(p)
try:
 db.execute('PRAGMA journal_mode=WAL')
 db.execute('PRAGMA synchronous=FULL')
 sqltypes=['INTEGER' if t=='TIMESTAMP' else t for t in types]
 db.execute('CREATE TABLE trips(id INTEGER PRIMARY KEY,'+','.join(c+' '+t for c,t in zip(cols,sqltypes))+')')
 h=hashlib.sha256();n=0
 def feed():
  global n
  for row in source_rows():
   n+=1
   update_hash(h,typed(row));yield tuple(int(x) if isinstance(x,TimestampMicros) else x for x in row)
 start=time.monotonic()
 with db:db.executemany('INSERT INTO trips VALUES('+','.join('?' for _ in range(len(cols)+1))+')',feed())
 seconds=time.monotonic()-start
 db.execute('PRAGMA wal_checkpoint(TRUNCATE)')
 db.close();db=sqlite3.connect('file:'+str(p)+'?mode=ro',uri=True)
 got=hashlib.sha256();m=0;start=time.monotonic()
 for row in db.execute('SELECT * FROM trips ORDER BY id'):
  update_hash(got,typed(row));m+=1
 assert m==n and got.digest()==h.digest()
 verify_s=time.monotonic()-start
 assert db.execute('PRAGMA quick_check').fetchone()[0]=='ok'
 keyset=random.Random(11).sample(range(1,n+1),100);times=[]
 for k in keyset:
  t=time.perf_counter_ns();row=db.execute('SELECT * FROM trips WHERE id=?',(k,)).fetchone();times.append(time.perf_counter_ns()-t);assert row[0]==k
 start=time.monotonic();g=db.execute('SELECT payment_type,COUNT(*) FROM trips GROUP BY payment_type').fetchall();group_s=time.monotonic()-start
 result={'rows':n,'sqlite_bytes':p.stat().st_size,'bulk_seconds':seconds,'exact_reopen_seconds':verify_s,'point_p95_ms':sorted(times)[94]/1e6,'group_count_seconds':group_s,'group_keys':len(g),'caveat':'SQLite unencrypted; timestamp microseconds stored as integer'}
 print(json.dumps(result),flush=True);(root/'taxi-sqlite-report.json').write_text(json.dumps(result,indent=2))
finally:db.close()
