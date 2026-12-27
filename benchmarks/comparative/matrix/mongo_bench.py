import json, sys, time
from bson import Binary, Int64
from pymongo import MongoClient, WriteConcern
mask = (1 << 64) - 1
def step(x):
    x ^= (x << 13) & mask
    x ^= x >> 7
    x ^= (x << 17) & mask
    return x & mask
def value(k, entropy):
    if not entropy:
        return k.to_bytes(8, "little") + bytes(56)
    x = k ^ 0x9e3779b97f4a7c15
    out = bytearray(k.to_bytes(8, "little"))
    for _ in range(7):
        x = step(x)
        out.extend(x.to_bytes(8, "little"))
    return bytes(out)
def run(port, n, entropy):
    client = MongoClient(f"mongodb://127.0.0.1:{port}", serverSelectionTimeoutMS=15000, directConnection=True)
    client.admin.command("ping")
    db=client["atom_benchmark"]
    coll=db["kv"].with_options(write_concern=WriteConcern(w=1,j=True))
    assert coll.write_concern.document == {"j": True, "w": 1}
    start=time.perf_counter()
    for i in range(0,n,10000):
        coll.insert_many([{"_id":Int64(k),"v":Binary(value(k,entropy))} for k in range(i,min(n,i+10000))],ordered=True)
    insert=time.perf_counter()-start
    client.admin.command({"fsync":1})
    client.close()
    client=MongoClient(f"mongodb://127.0.0.1:{port}",serverSelectionTimeoutMS=15000,directConnection=True)
    db=client["atom_benchmark"];coll=db["kv"]
    stats=db.command("collStats","kv")
    s=0x9e3779b97f4a7c15; samples=[]
    for _ in range(10000):
        s=step(s);k=s%n
        t=time.perf_counter_ns()
        row=coll.find_one({"_id":Int64(k)},{"v":1})
        samples.append((time.perf_counter_ns()-t)/1000)
        assert row is not None and row["_id"]==k and row["v"]==value(k,entropy)
    start=time.perf_counter();count=0
    for row in coll.find({},{"v":1}).sort("_id",1).batch_size(10000):
        assert row["_id"]==count and row["v"]==value(count,entropy)
        count+=1
    verify=time.perf_counter()-start
    assert count==n
    version=client.server_info()["version"]
    samples.sort()
    print(json.dumps(dict(engine=f"MongoDB {version} WiredTiger Snappy", records=n, entropy=entropy, data_bytes=stats["storageSize"]+stats["totalIndexSize"], insert_s=insert,lookup_p50_us=samples[4999],lookup_p95_us=samples[9499],lookup_p99_us=samples[9899],lookup_max_us=samples[-1],verify_s=verify,exact_verified=count,durability="w=1,j=true; 10000-doc batches; fsync before stats; storageSize+totalIndexSize; PyMongo client")))
    client.close()
if __name__=="__main__":run(int(sys.argv[1]),int(sys.argv[2]),int(sys.argv[3]))
