import sys,time,os,json,duckdb
from mongo_bench import value, step
path,n,entropy=sys.argv[1],int(sys.argv[2]),int(sys.argv[3])
fixture=path+".tsv"
with open(fixture,"x") as f:
    for i in range(n):
        f.write(f"{i}\t{value(i,entropy).hex()}\n")
c=duckdb.connect(path)
c.execute("SET memory_limit='256MB'")
c.execute("SET threads=1")
c.execute("CREATE TABLE kv(k UBIGINT PRIMARY KEY,v BLOB NOT NULL)")
start=time.perf_counter()
c.execute("BEGIN TRANSACTION")
c.execute("INSERT INTO kv SELECT k,unhex(s) FROM read_csv(?,delim='\t',header=false, columns={'k':'UBIGINT','s':'VARCHAR'})",[fixture])
c.execute("COMMIT")
ins=time.perf_counter()-start
c.execute("CHECKPOINT")
c.close()
size=os.stat(path).st_size
c=duckdb.connect(path)
c.execute("SET memory_limit='256MB'")
c.execute("SET threads=1")
seed=0x9e3779b97f4a7c15;samples=[]
for i in range(10000):
    seed=step(seed);k=seed%n
    t=time.perf_counter_ns()
    row=c.execute("SELECT v FROM kv WHERE k=?",[k]).fetchone()
    samples.append((time.perf_counter_ns()-t)/1000)
    assert row is not None and row[0]==value(k,entropy)
# Verify through bounded key ranges rather than one global ORDER BY,
# which exceeded the 256 MiB budget on the 10M run.
c.close()
c=duckdb.connect(path)
c.execute("SET memory_limit='256MB'")
c.execute("SET threads=1")
c.execute("SET preserve_insertion_order=false")
start=time.perf_counter();seen=0
for lo in range(0,n,100000):
    q=c.execute("SELECT k,v FROM kv WHERE k>=? AND k<? ORDER BY k",[lo,min(lo+100000,n)])
    while True:
        rows=q.fetchmany(10000)
        if not rows:break
        for k,v in rows:
            assert seen==k and v==value(k,entropy);seen+=1
assert seen==n
ver=time.perf_counter()-start
samples.sort()
print(json.dumps(dict(engine=f"DuckDB {duckdb.__version__}",records=n,entropy=entropy,data_bytes=size,insert_s=ins,lookup_p50_us=samples[4999],lookup_p95_us=samples[9499],lookup_p99_us=samples[9899],lookup_max_us=samples[-1],verify_s=ver,exact_verified=n,durability="single transaction; CHECKPOINT before file size; primary key; Python client; 256MB and one worker; bounded 100k range verification, global ORDER BY OOM in separate run")))
c.close()
