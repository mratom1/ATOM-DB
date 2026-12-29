"""Disposable PostgreSQL fixture: same variable-width workload as native and SQLite.
Requires explicitly designated loopback QA DB, never production. Reports client
wall times incl driver/TCP, PostgreSQL relation sizes, and exact row verification.
"""
import argparse, os, threading, time, json, statistics, uuid
from urllib.parse import urlsplit
import psycopg
from psycopg import sql

MASK=(1<<64)-1
def next64(state):
    state=(state+0x9e3779b97f4a7c15)&MASK
    z=state;z=((z^(z>>30))*0xbf58476d1ce4e5b9)&MASK;z=((z^(z>>27))*0x94d049bb133111eb)&MASK
    return state,z^(z>>31)
def fixture(id,changed=False):
    s=id^(0x165667b19e3779f9 if changed else 0xa5a55a5af1f20d17)
    s,a=next64(s);s,b=next64(s);length=48+b%464
    data=bytearray()
    while len(data)<length:
        s,v=next64(s);data.extend(v.to_bytes(8,"little"))
    return id,a%1024,f"မြန်မာ-{id}-{int(changed)}",bytes(data[:length])
def latency(v):
    v=sorted(v)
    return {f"p{p}_us":v[max(0,(len(v)*p+99)//100-1)]/1000 for p in (50,95,99,100)}
def elapsed(s):return time.monotonic()-s
def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument("records",type=int);p.add_argument("mutations",type=int)
    a=p.parse_args();n=a.records;m=a.mutations
    assert 1024<=n<=10_000_000 and 0<m<=100_000 and n>=m*2
    dsn=os.environ["ATOMDB_POSTGRES_TEST_DSN"];u=urlsplit(dsn)
    if u.hostname not in ("127.0.0.1","::1") or u.path!="/atomqa" or u.username!="atomqa" or os.environ.get("ATOMDB_DISPOSABLE_BENCH")!="1":
        raise ValueError("only explicit disposable loopback atomqa fixture allowed")
    schema="atom_bench_"+uuid.uuid4().hex
    table=sql.Identifier(schema,"events")
    q=lambda text:sql.SQL(text).format(table)
    conn=psycopg.connect(dsn)
    try:
        with conn.cursor() as c:
            c.execute("SHOW fsync");assert c.fetchone()[0]=="on"
            c.execute("SHOW synchronous_commit");assert c.fetchone()[0]=="on"
            c.execute("SHOW full_page_writes");assert c.fetchone()[0]=="on"
            c.execute("SHOW server_version");version=c.fetchone()[0]
            c.execute(sql.SQL("CREATE SCHEMA {}").format(sql.Identifier(schema)))
            c.execute(q("CREATE TABLE {}(id bigint PRIMARY KEY, group_id integer NOT NULL,label text NOT NULL,payload bytea NOT NULL)"))
        conn.commit()
        start=time.monotonic()
        with conn.cursor() as c,c.copy(q("COPY {}(id,group_id,label,payload) FROM STDIN")) as copy:
            for id in range(n):copy.write_row(fixture(id))
        conn.commit();bulk_s=elapsed(start)
        start=time.monotonic()
        with conn.cursor() as c:c.execute(q("CREATE INDEX ix_group ON {}(group_id)"))
        conn.commit();index_s=elapsed(start)
        def size():
            with conn.cursor() as c:
                c.execute("SELECT pg_total_relation_size(%s::regclass)",(schema+".events",));return c.fetchone()[0]
        before=size()
        def verify(changed):
            start=time.monotonic();checked=0;id=0
            with conn.cursor(name="exact_"+uuid.uuid4().hex) as c:
                c.execute(q("SELECT id,group_id,label,payload FROM {} ORDER BY id"))
                for row in c:
                    while changed and id in deletes:id+=1
                    assert tuple(row)==fixture(id,changed and id in updates),f"row {id} mismatch"
                    checked+=1;id+=1
            assert checked==n and id==n+(m if changed else 0)
            conn.commit();return elapsed(start)
        initial_verify_s=verify(False)
        stride=n//(2*m);updates={2*i*stride for i in range(m)};deletes={i+1 for i in updates};sorted_updates=sorted(updates)
        gate=threading.Barrier(3,timeout=60);writer_done=threading.Event();out=[None,None];errors=[]
        def reader(i):
            try:
                with psycopg.connect(dsn,autocommit=True) as r,r.cursor() as c:
                    c.execute("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
                    c.execute("SHOW transaction_isolation");assert c.fetchone()[0]=="repeatable read"
                    c.execute("SHOW transaction_read_only");assert c.fetchone()[0]=="on"
                    # Pin the snapshot before any writer starts.
                    c.execute(q("SELECT id FROM {} WHERE id=0"));assert c.fetchone()==(0,)
                    seed=501+i;times=[];gate.wait()
                    for _ in range(10000):
                        seed,z=next64(seed);id=z%n;t=time.monotonic_ns()
                        c.execute(q("SELECT id,group_id,label,payload FROM {} WHERE id=%s"),(id,))
                        row=c.fetchone();times.append(time.monotonic_ns()-t);assert tuple(row)==fixture(id)
                    assert writer_done.wait(600)
                    out[i]=latency(times)
                    c.execute("ROLLBACK")
            except BaseException as e:
                errors.append(str(e));gate.abort();writer_done.set()
        threads=[threading.Thread(target=reader,args=(i,)) for i in (0,1)]
        for t in threads:t.start()
        start=time.monotonic();gate.wait();batches=[]
        try:
            for off in range(0,m,100):
                t=time.monotonic_ns()
                with conn.cursor() as c:
                    for j,id in enumerate(sorted_updates[off:off+100]):
                        _,g,label,payload=fixture(id,True);c.execute(q("UPDATE {} SET group_id=%s,label=%s,payload=%s WHERE id=%s"),(g,label,payload,id));assert c.rowcount==1
                        c.execute(q("DELETE FROM {} WHERE id=%s"),(id+1,));assert c.rowcount==1
                        c.execute(q("INSERT INTO {} VALUES(%s,%s,%s,%s)"),fixture(n+off+j));assert c.rowcount==1
                conn.commit();batches.append(time.monotonic_ns()-t)
            write_s=elapsed(start);pinned_bytes=size();conn.commit()
        finally:
            writer_done.set()
            for t in threads:t.join(620)
        assert not errors and all(x is not None for x in out),errors
        concurrent_s=elapsed(start);final_verify_s=verify(True);after=size();conn.commit()
        print(json.dumps(dict(server_version=version,records=n,mutation_triplets=m,final_verified=n,old_snapshot_reads=20000,encryption=False,synchronous_commit="on",fsync="on",full_page_writes="on",before_relation_bytes=before,pinned_relation_bytes=pinned_bytes,after_relation_bytes=after,bulk_s=bulk_s,index_s=index_s,initial_verify_s=initial_verify_s,writer_s=write_s,concurrent_wall_s=concurrent_s,final_verify_s=final_verify_s,batch_commit=latency(batches),reader_0=out[0],reader_1=out[1],scope="relation+indexes+TOAST; excludes cluster WAL; loopback TCP client including Python/driver overhead"),indent=2))
    finally:
        conn.rollback()
        with conn.cursor() as c:c.execute(sql.SQL("DROP SCHEMA IF EXISTS {} CASCADE").format(sql.Identifier(schema)))
        conn.commit();conn.close()
if __name__=="__main__":main()
