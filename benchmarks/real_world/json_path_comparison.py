import argparse,json,sqlite3,time,statistics,math,sys,os,pathlib
sys.path.insert(0,str(pathlib.Path(__file__).resolve().parents[2]/'sdk/python'))
from atomdb import Database,Unsigned,JsonText
parser=argparse.ArgumentParser(description='Synthetic exact JSON path comparison; encrypted native ATOM DB vs SQLite plaintext JSON1. All files newly created.')
parser.add_argument('--work-dir',required=True,type=pathlib.Path);parser.add_argument('--rows',type=int,default=100000);parser.add_argument('--repeat',type=int,default=9);args=parser.parse_args()
p=args.work_dir;p.mkdir(parents=True,exist_ok=True)
lib=os.environ.get('ATOMDB_NATIVE_LIBRARY');n=args.rows
if n<1 or args.repeat<3:parser.error('positive rows and at least 3 repetitions required')
def row(i):
    return (i, i%128, json.dumps({'category':'a' if i%3==0 else 'b','nested':{'seq':i,'label':'မြန်မာ'}},ensure_ascii=False,separators=(',',':')))
path=p/'atom-json.atomdb';sp=p/'sqlite-json.db'
if path.exists() or sp.exists():raise FileExistsError('benchmark files must not exist')
db=Database(lib,path,create=True,password=b'public synthetic fixture');db.configure_buffers(32*1024**2,8*1024**2)
db.execute_typed('CREATE TABLE items(id UNSIGNED PRIMARY KEY,bucket INTEGER,doc JSON)')
a=time.monotonic();assert db.bulk_insert_sorted('items',((Unsigned(i),b,JsonText(d)) for i,b,d in map(row,range(n))),typed=True)==n;atom_insert=time.monotonic()-a
db.execute('CREATE INDEX ix_bucket ON items(bucket)')
sq=sqlite3.connect(sp);sq.execute('PRAGMA journal_mode=WAL');sq.execute('PRAGMA synchronous=FULL');sq.execute('CREATE TABLE items(id INTEGER PRIMARY KEY,bucket INTEGER,doc TEXT)')
a=time.monotonic();sq.executemany('INSERT INTO items VALUES(?,?,?)',map(row,range(n)));sq.commit();sqlite_insert=time.monotonic()-a
sq.execute('CREATE INDEX ix_bucket ON items(bucket)');sq.commit();sq.execute('PRAGMA wal_checkpoint(TRUNCATE)')
print('rows,bytes,insert_s',n,path.stat().st_size,sp.stat().st_size,atom_insert,sqlite_insert,flush=True)
tests=[("scan","SELECT COUNT(*) FROM items WHERE JSON_VALUE(doc,'$.category')='a'","SELECT COUNT(*) FROM items WHERE json_extract(doc,'$.category')='a'",()),("indexed_residual","SELECT COUNT(*) FROM items WHERE bucket=? AND JSON_VALUE(doc,'$.category')='a'","SELECT COUNT(*) FROM items WHERE bucket=? AND json_extract(doc,'$.category')='a'",(17,)),("primary_projection","SELECT JSON_VALUE(doc,'$.nested.label') FROM items WHERE id=?","SELECT json_extract(doc,'$.nested.label') FROM items WHERE id=?",(min(54321,n-1),))]
for name,ap,ss,params in tests:
    if name=='primary_projection':params=(Unsigned(params[0]),)
    p2=tuple(int(v) if isinstance(v,Unsigned) else v for v in params)
    a=[];s=[]
    for i in range(args.repeat):
        if i%2==0:
            t=time.perf_counter_ns();r=db.query_typed(ap,params);a.append((time.perf_counter_ns()-t)/1e6)
            t=time.perf_counter_ns();q=sq.execute(ss,p2).fetchall();s.append((time.perf_counter_ns()-t)/1e6)
        else:
            t=time.perf_counter_ns();q=sq.execute(ss,p2).fetchall();s.append((time.perf_counter_ns()-t)/1e6)
            t=time.perf_counter_ns();r=db.query_typed(ap,params);a.append((time.perf_counter_ns()-t)/1e6)
        assert r==q, (name,r,q)
    print(json.dumps({'case':name,'exact_result':r,'atom_p50_ms':statistics.median(a),'sqlite_p50_ms':statistics.median(s),'atom_p95_ms':sorted(a)[math.ceil(.95*len(a))-1],'sqlite_p95_ms':sorted(s)[math.ceil(.95*len(s))-1],'atom_plan':db.query_typed('EXPLAIN '+ap,params)},ensure_ascii=False),flush=True)
assert db.check()==(1,n)
db.close();sq.close()
