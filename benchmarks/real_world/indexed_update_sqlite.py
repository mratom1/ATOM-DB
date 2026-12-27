"""Equivalent durable SQLite 1000 indexed point updates on a new public copy."""
import argparse,sqlite3,json,time
from pathlib import Path
p=argparse.ArgumentParser();p.add_argument("source",type=Path);p.add_argument("destination",type=Path);p.add_argument("table");p.add_argument("id_column");p.add_argument("column");p.add_argument("value");p.add_argument("ids",type=Path);p.add_argument("--integer",action="store_true");a=p.parse_args()
if a.destination.exists():raise ValueError("new destination required")
for name in (a.table,a.id_column,a.column):
    if not name or not all(c.isascii() and (c.isalnum() or c=='_') for c in name):raise ValueError("identifier")
value=int(a.value) if a.integer else a.value
ids=[int(x) for x in a.ids.read_text().splitlines()];assert 1<=len(ids)<=1000 and len(set(ids))==len(ids)
src=sqlite3.connect("file:"+str(a.source)+"?mode=ro",uri=True)
db=sqlite3.connect(a.destination);src.backup(db);src.close()
db.execute("PRAGMA journal_mode=WAL");db.execute("PRAGMA synchronous=FULL")
before=a.destination.stat().st_size
query=f"UPDATE {a.table} SET {a.column}=? WHERE {a.id_column}=?"
with db:
    t=time.perf_counter()
    cur=db.executemany(query,[(value,i) for i in ids]);assert cur.rowcount==len(ids)
elapsed=time.perf_counter()-t
db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
after=a.destination.stat().st_size
for i in ids:assert db.execute(f"SELECT {a.column} FROM {a.table} WHERE {a.id_column}=?",(i,)).fetchall()==[(value,)]
assert db.execute("PRAGMA quick_check").fetchone()==("ok",)
print(json.dumps({"table":a.table,"exact":len(ids),"mutation_s":elapsed,"before_bytes":before,"after_bytes":after,"growth_bytes":after-before,"synchronous":"FULL","mode":"WAL","encrypted":False}))
db.close()
