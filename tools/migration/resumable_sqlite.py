"""Resumable explicit immutable SQLite snapshot -> independent encrypted ATOM DB.

Strict multi-table schema path only. No live database cursor is trusted after
process death. A separate opt-in backup command can create a consistent
snapshot using SQLite's read-only backup interface.
"""
from __future__ import annotations
import argparse
import fcntl
import hmac
import hashlib
import json
import os
from pathlib import Path
import secrets
import sqlite3
import stat
import sys
import tempfile

from records import Database, Unsigned, _credentials, _destination, _regular, _file_digest, _exact, _row_bytes, _verify_schema, _publish, validate_schema
import sqlite_to_atomdb as strict
from resumable_jsonl import canonical, sha, sign, secure_read, write_anchor, sync_dir, row_bytes, ZERO, MAX_STATE, enforce_generation, bind_next_generation

META="atom_import_checkpoint"
MAX_TABLES=128
MAX_ROWS=512
MAX_BOUND_BYTES=12*1024*1024

def ensure_snapshot_file(path):
    path=_regular(path)
    for ext in ("-wal","-shm","-journal"):
        side=Path(str(path)+ext)
        if side.exists() or side.is_symlink():
            raise ValueError("SQLite source must be a closed consistent snapshot without WAL/journal sidecars")
    return path

def create_snapshot(source,destination,*,allow_plaintext=False):
    """Copy a consistent SQLite snapshot without modifying the source."""
    if not allow_plaintext:raise ValueError("explicit plaintext snapshot consent required; use a protected/encrypted filesystem")
    source=_regular(source);dest=_destination(destination)
    with tempfile.TemporaryDirectory(prefix=".atomdb-sqlite-snapshot-",dir=dest.parent) as tmp:
        path=Path(tmp)/"source.sqlite"
        src=sqlite3.connect(source.as_uri()+"?mode=ro",uri=True);out=sqlite3.connect(path)
        try:
            src.execute("PRAGMA query_only=ON");src.backup(out,pages=256,sleep=.05)
            result=out.execute("PRAGMA quick_check").fetchall()
            if result!=[("ok",)]:raise ValueError("SQLite snapshot integrity check failed")
        finally:out.close();src.close()
        ensure_snapshot_file(path);path.chmod(0o600)
        _publish(path,dest)
    return {"bytes":dest.stat().st_size,"source_snapshot":True}

def plan(conn):
    specs=[]
    for table,cols,indexes in strict.schema(conn):
        spec=validate_schema({"table":table.lower(),"columns":[
            {"name":name.lower(),"type":"UNSIGNED" if i==0 else ty,"nullable":i!=0 and rule!="NOT NULL"}
            for i,(name,ty,rule) in enumerate(cols)],
            "indexes":sorted([{"name":idx.lower(),"column":col.lower(),"unique":unique}
                for idx,unique,col in indexes],key=lambda i:i["name"])})
        if spec["table"]==META:raise ValueError("reserved checkpoint table")
        specs.append((table,cols,spec))
    if not 1<=len(specs)<=MAX_TABLES:raise ValueError("strict resumable SQLite table bound")
    return specs

def state_decode(blob,key,context,table_count):
    if not isinstance(blob,bytes) or len(blob)>MAX_STATE:raise ValueError("checkpoint size")
    obj=json.loads(blob.decode("utf8"))
    if not isinstance(obj,dict) or set(obj)!={"state","tag"} or not isinstance(obj["state"],dict):raise ValueError("checkpoint format")
    s=obj["state"]
    fields=set(context)|{"seq","attempt","previous","import_id","rows","table_index","last_id","counts","output_digest","batch_digest","phase","native_generation"}
    if set(s)!=fields or any(s[k]!=v for k,v in context.items()):raise ValueError("different immutable SQLite snapshot, schema or destination")
    if not hmac.compare_digest(sign(s,key),blob):raise ValueError("checkpoint authentication failed")
    if any(type(s[k]) is not int or not 0<=s[k]<2**64 for k in ("seq","rows","table_index","native_generation")) or s["table_index"]>table_count:
        raise ValueError("checkpoint counter bounds")
    if not isinstance(s["counts"],list) or len(s["counts"])!=table_count or any(type(x) is not int or not 0<=x<2**64 for x in s["counts"]) or sum(s["counts"])!=s["rows"]:
        raise ValueError("checkpoint table row counts")
    if s["last_id"] is not None and (type(s["last_id"]) is not int or not 0<=s["last_id"]<2**63):raise ValueError("checkpoint primary key cursor")
    if s["phase"] not in ("loading","verified") or (s["phase"]=="verified" and s["table_index"]!=table_count):
        raise ValueError("checkpoint phase")
    for k in ("attempt","previous","import_id","output_digest","batch_digest"):
        if not isinstance(s[k],str) or len(s[k])!=64 or any(c not in "0123456789abcdef" for c in s[k]):raise ValueError("checkpoint digest")
    return s,obj["tag"]

def source_batches(conn,table,cols,last=None):
    names=",".join(strict.q(c[0]) for c in cols)
    while True:
        sql=f"SELECT {names} FROM {strict.q(table)}"+(" WHERE id>?" if last is not None else "")+f" ORDER BY id LIMIT {MAX_ROWS}"
        batch=[];size=0
        for record in conn.execute(sql,() if last is None else (last,)):
            row=strict.normalize(record,cols);n=_row_bytes(row)
            if n>8*1024*1024:raise ValueError("row exceeds resumable SQLite value budget")
            if batch and size+n>MAX_BOUND_BYTES:break
            batch.append(row);size+=n
        if not batch:return
        yield batch
        last=int(batch[-1][0])

def digest_row(previous,table,row):
    return sha(bytes.fromhex(previous)+table.encode()+b"\0"+row_bytes(row))

def verify_all(db,conn,specs,expected):
    total=0;digest=ZERO
    for i,(table,cols,spec) in enumerate(specs):
        _verify_schema(db,spec,verify_indexes=True)
        count=0;last=None;names=",".join(c["name"] for c in spec["columns"])
        for batch in source_batches(conn,table,cols):
            idx=0
            def compare(actual):
                nonlocal idx
                if idx>=len(batch) or not _exact(actual,batch[idx]):raise ValueError("SQLite exact row verification failed")
                idx+=1
            db.each(f"SELECT {names} FROM {spec['table']}"+(" WHERE id>?" if last is not None else "")+f" ORDER BY id LIMIT {len(batch)}",() if last is None else (last,),compare)
            if idx!=len(batch):raise ValueError("SQLite native verification row count mismatch")
            for row in batch:digest=digest_row(digest,spec["table"],row)
            count+=len(batch);last=batch[-1][0]
        if count!=expected["counts"][i]:raise ValueError("native SQLite table count mismatch")
        total+=count
    if total!=expected["rows"] or digest!=expected["output_digest"]:raise ValueError("SQLite output digest mismatch")
    return total

def resume_sqlite(source,destination,stage_dir,anchor,key,library=None,*,password,db_key=None,resume=False,
                  progress=print,fault=lambda _:None):
    if os.name!="posix":raise ValueError("Unix resume storage required")
    if not isinstance(key,bytes) or len(key)!=32 or not any(key) or key==db_key or key==password:raise ValueError("independent checkpoint key required")
    _credentials(password,db_key,False)
    source=ensure_snapshot_file(source);dest=_destination(destination)
    stage_dir=Path(stage_dir).absolute();stage_dir=stage_dir.parent.resolve(strict=True)/stage_dir.name
    anchor=Path(anchor).absolute();anchor=anchor.parent.resolve(strict=True)/anchor.name
    if stage_dir==anchor or stage_dir in anchor.parents or anchor==dest or source==dest:raise ValueError("invalid destination or anchor")
    if stage_dir.parent.stat().st_dev!=dest.parent.stat().st_dev:raise ValueError("stage and destination filesystem differ")
    if resume:
        st=stage_dir.lstat()
        if not stat.S_ISDIR(st.st_mode) or st.st_mode&0o077 or st.st_uid!=os.getuid():raise ValueError("private stage directory required")
    else:
        if anchor.exists() or anchor.is_symlink():raise FileExistsError(anchor)
        stage_dir.mkdir(mode=0o700);sync_dir(stage_dir.parent)
    fd=os.open(stage_dir/"import.lock",os.O_CREAT|os.O_RDWR|os.O_NOFOLLOW,0o600)
    stage=stage_dir/"data.atomdb"
    try:
        fcntl.flock(fd,fcntl.LOCK_EX|fcntl.LOCK_NB)
        with source.open("rb") as raw:
            st=os.fstat(raw.fileno());source_hash=_file_digest(raw).hexdigest()
            def verify_source():
                current=ensure_snapshot_file(source).stat()
                if (st.st_dev,st.st_ino,st.st_size)!=(current.st_dev,current.st_ino,current.st_size) or _file_digest(raw).hexdigest()!=source_hash:
                    raise ValueError("immutable SQLite snapshot changed")
            conn=sqlite3.connect(source.as_uri()+"?mode=ro&immutable=1",uri=True)
            try:
                conn.execute("PRAGMA query_only=ON");conn.setlimit(sqlite3.SQLITE_LIMIT_LENGTH,16*1024*1024)
                specs=plan(conn);verify_source()
                context={"version":1,"kind":"sqlite-immutable-snapshot","source_sha256":source_hash,"source_size":st.st_size,
                    "schema_sha256":sha(canonical(specs)),"stage_sha256":sha(os.fsencode(stage_dir)),"destination_sha256":sha(os.fsencode(dest))}
                if resume:
                    if not stage.is_file() or stage.is_symlink():raise ValueError("missing stage")
                    a,atag=state_decode(secure_read(anchor),key,context,len(specs))
                else:
                    s={**context,"seq":0,"attempt":secrets.token_hex(32),"previous":ZERO,"import_id":secrets.token_hex(32),
                       "rows":0,"table_index":0,"last_id":None,"counts":[0]*len(specs),"output_digest":ZERO,"batch_digest":ZERO,"phase":"loading"}
                    ddl=[]
                    for _,_,spec in specs:
                        definition="id UNSIGNED PRIMARY KEY,"+",".join(c["name"]+" "+c["type"]+("" if c["nullable"] else " NOT NULL") for c in spec["columns"][1:])
                        ddl.append(f"CREATE TABLE {spec['table']} ({definition})")
                    ddl.append(f"CREATE TABLE {META} (id UNSIGNED PRIMARY KEY,state BLOB NOT NULL)")
                    ddl.append(f"INSERT INTO {META} VALUES (1,?)")
                    with Database(library,stage,create=True,password=password,key=db_key) as db:
                        if not hasattr(db.lib,"atomdb_relational_generation"):raise ValueError("updated native generation API required")
                        s=bind_next_generation(db,s);blob=sign(s,key)
                        db.execute_atomic_batch(";".join(ddl),(blob,));enforce_generation(db,s)
                    sync_dir(stage_dir);write_anchor(anchor,blob,create=True);a,atag=state_decode(blob,key,context,len(specs))
                with Database(library,stage,password=password,key=db_key) as db:
                    verified_here=False
                    if not hasattr(db.lib,"atomdb_sql_batch_with_types"):raise ValueError("updated native atomic batch required")
                    if any(row[1]==META for row in db.query("SHOW TABLES")):
                        rows=db.query(f"SELECT state FROM {META} WHERE id=1")
                        if len(rows)!=1:raise ValueError("native checkpoint missing")
                        blob=rows[0][0];s,tag=state_decode(blob,key,context,len(specs));enforce_generation(db,s)
                        if s["seq"]==a["seq"] and tag==atag:pass
                        elif s["seq"]==a["seq"]+1 and s["previous"]==atag and s["import_id"]==a["import_id"]:write_anchor(anchor,blob)
                        else:raise ValueError("SQLite checkpoint rollback or divergence")
                        def commit(changes,sql,params,label):
                            nonlocal s,tag
                            new={**s,**changes,"seq":s["seq"]+1,"previous":tag,"attempt":secrets.token_hex(32)}
                            new=bind_next_generation(db,new);new_blob=sign(new,key)
                            db.execute_atomic_batch((sql+";" if sql else "")+f" UPDATE {META} SET state=? WHERE id=1",(*params,new_blob))
                            enforce_generation(db,new);fault(label+"-after-native-commit");write_anchor(anchor,new_blob)
                            s,tag=state_decode(new_blob,key,context,len(specs));fault(label+"-after-anchor")
                        while s["table_index"]<len(specs):
                            i=s["table_index"];table,cols,spec=specs[i]
                            name=spec["table"];fields=",".join(c["name"] for c in spec["columns"])
                            slot="("+",".join("?" for _ in cols)+")"
                            for batch in source_batches(conn,table,cols,s["last_id"]):
                                dg=s["output_digest"];bh=hashlib.sha256()
                                for row in batch:dg=digest_row(dg,name,row);bh.update(row_bytes(row))
                                counts=list(s["counts"]);counts[i]+=len(batch)
                                commit({"rows":s["rows"]+len(batch),"last_id":int(batch[-1][0]),"counts":counts,"output_digest":dg,"batch_digest":bh.hexdigest()},
                                    f"INSERT INTO {name} ({fields}) VALUES "+",".join([slot]*len(batch)),tuple(x for row in batch for x in row),"batch")
                                progress(f"{name}: {counts[i]} committed")
                            sql=";".join(f"CREATE {'UNIQUE ' if x['unique'] else ''}INDEX {x['name']} ON {name}({x['column']})" for x in spec["indexes"])
                            commit({"table_index":i+1,"last_id":None},sql,(),"table")
                        if s["phase"]=="loading":
                            count=verify_all(db,conn,specs,s)
                            if db.check()!=(len(specs)+1,count+1):raise ValueError("SQLite native integrity mismatch")
                            verify_source();commit({"phase":"verified"},"",(),"verified");verified_here=True
                        db.execute(f"DROP TABLE {META}");fault("after-checkpoint-drop")
                    else:
                        if a["phase"]!="verified":raise ValueError("missing checkpoint before verification")
                        s=a
                    enforce_generation(db,s,after_drop=True)
                    total=s["rows"] if verified_here else verify_all(db,conn,specs,s)
                    if db.check()!=(len(specs),total):raise ValueError("native final integrity mismatch")
                    verify_source()
                fault("before-publish");_publish(stage,dest);stage.unlink();sync_dir(stage_dir)
                return {"tables":len(specs),"records":total,"source_sha256":source_hash,"output_digest":s["output_digest"],"bytes":dest.stat().st_size}
            finally:conn.close()
    finally:os.close(fd)

def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument("operation",choices=["snapshot","import"])
    p.add_argument("source");p.add_argument("destination");p.add_argument("--allow-plaintext-snapshot",action="store_true")
    p.add_argument("--stage-dir");p.add_argument("--anchor");p.add_argument("--checkpoint-key-file");p.add_argument("--password-file")
    p.add_argument("--key-file");p.add_argument("--library");p.add_argument("--resume",action="store_true")
    a=p.parse_args()
    try:
        if a.operation=="snapshot":result=create_snapshot(a.source,a.destination,allow_plaintext=a.allow_plaintext_snapshot)
        else:
            if not all((a.stage_dir,a.anchor,a.checkpoint_key_file,a.password_file)):p.error("import requires stage, anchor, checkpoint key and password files")
            result=resume_sqlite(a.source,a.destination,a.stage_dir,a.anchor,secure_read(Path(a.checkpoint_key_file)),a.library,
                password=secure_read(Path(a.password_file)),db_key=secure_read(Path(a.key_file)) if a.key_file else None,resume=a.resume,
                progress=lambda msg:print(msg,file=sys.stderr))
        print(json.dumps(result,ensure_ascii=False))
    except (OSError,ValueError,RuntimeError,KeyboardInterrupt) as e:p.exit(1,f"SQLite resumable migration failed: {e}\n")
if __name__=="__main__":main()
