"""Strict, streaming SQLite -> independent ATOM DB migration (development).
Never overwrites an existing destination; unsupported schemas fail closed.
"""
from __future__ import annotations
import argparse, getpass, math, os, re, sqlite3, struct, sys, tempfile, time
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[2]/"sdk/python"))
from atomdb import Database, Unsigned

IDENT=r'[A-Za-z_][A-Za-z0-9_]{0,62}'
COL=re.compile(rf'\s*({IDENT})\s+(INTEGER|REAL|TEXT|BLOB)(?:\s+(PRIMARY\s+KEY|NOT\s+NULL))?\s*',re.I)
TABLE=re.compile(rf'CREATE\s+TABLE\s+({IDENT})\s*\((.*)\)\s*',re.I|re.S)
BATCH=1024
MAX_BATCH_BYTES=2*1024*1024
MAX_ROW_BYTES=16*1024*1024-4096
def q(name):
    if not re.fullmatch(IDENT,name): raise ValueError(f"unsupported identifier {name!r}")
    return '"'+name+'"'
def scalar_bytes(x):
    if isinstance(x,str):return len(x.encode("utf-8"))
    if isinstance(x,bytes):return len(x)
    return 16
def schema(conn):
    result=[]
    for name,kind,ddl in conn.execute("SELECT name,type,sql FROM sqlite_schema WHERE lower(substr(name,1,7)) != 'sqlite_' AND type!='index' ORDER BY name"):
        if kind!="table" or not ddl:raise ValueError(f"unsupported schema object {kind}: {name}")
        m=TABLE.fullmatch(ddl)
        if not m or m[1]!=name:raise ValueError(f"unsupported table definition: {name}")
        cols=[]
        for part in m[2].split(","):
            match=COL.fullmatch(part)
            if not match:raise ValueError(f"unsupported column definition in {name}: {part.strip()}")
            n,t,rule=match.groups()
            cols.append((n,t.upper()," ".join(rule.upper().split()) if rule else ""))
        if not cols or cols[0] != ("id","INTEGER","PRIMARY KEY") or len(cols)<2:
            raise ValueError(f"{name}: requires first column id INTEGER PRIMARY KEY and at least one other column")
        if any(rule=="PRIMARY KEY" for _,_,rule in cols[1:]):raise ValueError("composite key unsupported")
        if len({n.lower() for n,_,_ in cols})!=len(cols):raise ValueError("duplicate normalized column")
        for n,_,_ in cols:q(n)
        actual=list(conn.execute(f"PRAGMA table_xinfo({q(name)})"))
        if len(actual)!=len(cols) or any(row[6]!=0 for row in actual):raise ValueError("hidden/generated columns unsupported")
        indexes=[]
        for row in conn.execute(f"PRAGMA index_list({q(name)})"):
            _, idx, unique, origin, partial=row
            q(idx)
            if origin!="c" or partial:raise ValueError(f"unsupported index type: {idx}")
            detail=list(conn.execute(f"PRAGMA index_xinfo({q(idx)})"))
            keys=[r for r in detail if r[5]]
            if len(keys)!=1 or keys[0][1]<0 or keys[0][3] or keys[0][4].upper()!="BINARY":
                raise ValueError(f"unsupported composite/expression/collation index {idx}")
            col=keys[0][2]
            if col=="id" or next((t for n,t,_ in cols if n==col),None) not in {"INTEGER","TEXT"}:
                raise ValueError(f"unsupported index column {idx}")
            indexes.append((idx,bool(unique),col))
        result.append((name,cols,indexes))
    if not result:raise ValueError("source has no supported tables")
    return result

def normalize(row,cols):
    out=[]
    for i,(x,(_,t,rule)) in enumerate(zip(row,cols,strict=True)):
        if i==0:
            if type(x)!=int or x<0:raise ValueError("negative/non-integer primary ID unsupported")
            out.append(Unsigned(x));continue
        if x is None:
            if rule=="NOT NULL":raise ValueError("NULL in non-null source column")
        elif t=="INTEGER" and type(x)==int:pass
        elif t=="REAL" and type(x)==float and math.isfinite(x):pass
        elif t=="TEXT" and isinstance(x,str):pass
        elif t=="BLOB" and isinstance(x,bytes):pass
        else:raise ValueError(f"SQLite dynamic value incompatible with declared {t}; refusing lossy conversion")
        out.append(x)
    if sum(scalar_bytes(x) for x in out)>MAX_ROW_BYTES:raise ValueError("row exceeds native migration bound")
    return tuple(out)

def exact_rows(left,right):
    if len(left)!=len(right):return False
    for a,b in zip(left,right):
        if len(a)!=len(b):return False
        for x,y in zip(a,b):
            if type(x)!=type(y):return False
            if isinstance(x,float):
                if struct.pack(">d",x)!=struct.pack(">d",y):return False
            elif x!=y:return False
    return True

def chunks(rows,cols):
    batch=[];size=0
    row_limit=min(BATCH,max(1,40000//(len(cols)+1)))  # below SQL token/parameter caps
    for row in rows:
        row=normalize(row,cols);n=sum(scalar_bytes(x) for x in row)
        if batch and (len(batch)>=row_limit or size+n>MAX_BATCH_BYTES):
            yield batch;batch=[];size=0
        batch.append(row);size+=n
    if batch:yield batch

def inspect_source(source):
    source=Path(source).resolve(strict=True)
    conn=sqlite3.connect(source.as_uri()+"?mode=ro",uri=True)
    try:
        conn.execute("PRAGMA query_only=ON")
        return [{"table":name,"columns":cols,"indexes":idx} for name,cols,idx in schema(conn)]
    finally:conn.close()

def migrate(source,destination,library,*,password=None,key=None,progress=print):
    source=Path(source).resolve(strict=True);destination=Path(destination).absolute()
    if destination.exists() or destination.is_symlink():raise FileExistsError(destination)
    if source==destination.resolve():raise ValueError("source and destination must differ")
    parent=destination.parent.resolve(strict=True)
    conn=sqlite3.connect(source.as_uri()+"?mode=ro",uri=True)
    try:
        conn.execute("PRAGMA query_only=ON")
        conn.setlimit(sqlite3.SQLITE_LIMIT_LENGTH,16*1024*1024)
        conn.execute("BEGIN")  # one consistent source snapshot across copy and verification
        specs=schema(conn)
        with tempfile.TemporaryDirectory(prefix=".atomdb-migrate-",dir=parent) as tmp:
            stage=Path(tmp)/"verified.atomdb"
            total=0
            with Database(library,stage,create=True,password=password,key=key) as db:
                for table,cols,indexes in specs:
                    names=",".join(n for n,_,_ in cols)
                    source_sql="SELECT "+",".join(q(n) for n,_,_ in cols)+f" FROM {q(table)} ORDER BY id"
                    definition="id UNSIGNED PRIMARY KEY,"+",".join(n+" "+t+(" NOT NULL" if rule=="NOT NULL" else "") for n,t,rule in cols[1:])
                    db.execute(f"CREATE TABLE {table} ({definition})")
                    n=0
                    slot="("+",".join("?" for _ in cols)+")"
                    for batch in chunks(conn.execute(source_sql),cols):
                        sql=f"INSERT INTO {table} ({names}) VALUES "+",".join([slot]*len(batch))
                        db.execute(sql,tuple(x for row in batch for x in row));n+=len(batch)
                        if n%16384==0:progress(f"{table}: {n} rows copied")
                    for idx,unique,col in indexes:
                        db.execute(f"CREATE {'UNIQUE ' if unique else ''}INDEX {idx} ON {table}({col})")
                    # Exact, bounded keyset verification against the consistent source.
                    verified=0;last=None
                    for batch in chunks(conn.execute(source_sql),cols):
                        got=[]
                        query=f"SELECT {names} FROM {table}"+(" WHERE id > ?" if last is not None else "")+f" ORDER BY id LIMIT {len(batch)}"
                        db.execute(query,() if last is None else (Unsigned(last),),got.append)
                        if not exact_rows(got,batch):raise RuntimeError(f"exact data verification failed for {table} at row {verified}")
                        verified+=len(got);last=got[-1][0]
                    extras=[]
                    db.execute(f"SELECT id FROM {table}"+(" WHERE id > ?" if last is not None else "")+" LIMIT 1",() if last is None else (Unsigned(last),),extras.append)
                    if extras or verified!=n:raise RuntimeError(f"count mismatch for {table}")
                    total+=verified;progress(f"{table}: {verified} rows verified; {len(indexes)} indexes")
                checked_tables,checked_rows=db.check()
                if checked_tables!=len(specs) or checked_rows!=total:raise RuntimeError("native integrity totals differ")
            with Database(library,stage,password=password,key=key) as reopened:
                if reopened.check()!=(len(specs),total):raise RuntimeError("reopen integrity totals differ")
            # Publish only a closed, fully verified file. Hard link is atomic
            # no-clobber on supported filesystems; never fall back to overwrite.
            with stage.open("r+b") as f:os.fsync(f.fileno())
            os.link(stage,destination)
            if os.name=="posix":
                fd=os.open(parent,os.O_RDONLY|os.O_DIRECTORY)
                try:os.fsync(fd)
                finally:os.close(fd)
        return {"tables":len(specs),"records":total,"bytes":destination.stat().st_size}
    finally:conn.close()

if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("source");p.add_argument("destination",nargs="?");p.add_argument("--library")
    p.add_argument("--plan",action="store_true",help="inspect compatible schema without writing a database")
    p.add_argument("--plaintext",action="store_true",help="explicit opt-out of encryption (not for private data)")
    p.add_argument("--key-file")
    a=p.parse_args()
    if a.plan:
        import json
        print(json.dumps(inspect_source(a.source),ensure_ascii=False,indent=2))
        sys.exit(0)
    if not a.destination or not a.library:p.error("destination and --library required for migration")
    if a.plaintext and a.key_file:p.error("key file requires encryption")
    password=None if a.plaintext else getpass.getpass("New ATOM DB password: ").encode("utf-8")
    if not a.plaintext and not password:p.error("password required")
    key=None
    if a.key_file:
        with Path(a.key_file).open("rb") as k:key=k.read(33)
        if len(key)!=32:p.error("key file must be exactly 32 bytes")
    start=time.monotonic()
    print(migrate(a.source,a.destination,a.library,password=password,key=key))
    print(f"Verified migration elapsed {time.monotonic()-start:.3f}s")
