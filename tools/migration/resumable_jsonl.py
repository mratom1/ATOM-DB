"""Authenticated, crash-resumable JSONL snapshot importer (Unix, native ATOM DB).

A new opt-in importer, not a change to legacy connectors or file formats.
The native data insert and checkpoint update are one atomic SQL script.
An independently held HMAC checkpoint detects rollback of the staging file.
"""
from __future__ import annotations
import argparse
import fcntl
import hashlib
import hmac
import json
import math
import os
from pathlib import Path
import secrets
import stat
import struct
import sys

from records import (Database, Unsigned, validate_schema, load_schema, _regular,
    _credentials, _destination, _file_digest, _row, _json, _exact,
    _verify_schema, _publish, MAX_RECORD, _cancel, _chunks, _row_bytes)

META = "atom_import_checkpoint"
VERSION = 1
DOMAIN = b"ATOMDB-IMPORT-CHECKPOINT-v1\0"
MAX_SCRIPT = 768 * 1024
MAX_BOUND_BYTES = 12 * 1024 * 1024
MAX_RAW_BATCH = 32 * 1024 * 1024
MAX_ROWS = 512
MAX_STATE = 8192
ZERO = "00" * 32

def canonical(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False).encode("utf-8")

def sha(value):
    return hashlib.sha256(value).hexdigest()

def sign(state, key):
    return canonical({"state":state, "tag":hmac.new(key, DOMAIN + canonical(state), hashlib.sha256).hexdigest()})

def decode(blob, key, context):
    if not isinstance(blob, bytes) or len(blob)>MAX_STATE:
        raise ValueError("invalid checkpoint size")
    obj=_json(blob.decode("utf-8"))
    if not isinstance(obj,dict) or set(obj)!={"state","tag"} or not isinstance(obj["state"],dict):
        raise ValueError("invalid checkpoint")
    s=obj["state"]
    expected=set(context)|{"seq","offset","rows","attempt","output_digest","batch_digest","previous","phase","ordered","last_id","import_id"}
    if set(s) not in (expected,expected|{"native_generation"}) or any(s[k]!=v for k,v in context.items()):
        raise ValueError("checkpoint belongs to different source, schema, or destination")
    if not hmac.compare_digest(sign(s,key),blob):
        raise ValueError("checkpoint authentication failed")
    for k in ("seq","offset","rows"):
        if type(s[k]) is not int or not 0<=s[k]<2**64:
            raise ValueError("invalid checkpoint counter")
    if type(s["ordered"]) is not bool or (s["last_id"] is not None and (type(s["last_id"]) is not int or not 0<=s["last_id"]<2**64)):
        raise ValueError("invalid checkpoint ordering state")
    if "native_generation" in s and (type(s["native_generation"]) is not int or not 0<=s["native_generation"]<2**64):
        raise ValueError("invalid native generation")
    if s["offset"]>context["source_size"] or s["phase"] not in ("loading","indexed","verified"):
        raise ValueError("invalid checkpoint phase or offset")
    for k in ("output_digest","batch_digest","previous","attempt","import_id"):
        if not isinstance(s[k],str) or len(s[k])!=64 or any(c not in "0123456789abcdef" for c in s[k]):
            raise ValueError("invalid checkpoint digest")
    return s,obj["tag"]

def secure_read(path):
    fd=os.open(path,os.O_RDONLY|os.O_NOFOLLOW)
    with os.fdopen(fd,"rb") as f:
        st=os.fstat(f.fileno())
        if not stat.S_ISREG(st.st_mode) or st.st_uid!=os.getuid() or st.st_mode&0o077:
            raise ValueError("checkpoint/key must be a private regular file owned by current user")
        b=f.read(MAX_STATE+1)
        if len(b)>MAX_STATE: raise ValueError("checkpoint/key exceeds bound")
        return b

def sync_dir(path):
    fd=os.open(path,os.O_RDONLY|os.O_DIRECTORY)
    try: os.fsync(fd)
    finally: os.close(fd)

def write_anchor(path, blob, *, create=False):
    if len(blob)>MAX_STATE: raise ValueError("oversized checkpoint")
    tmp=path.parent/(".atom-import-anchor-"+secrets.token_hex(16))
    try:
        with os.fdopen(os.open(tmp,os.O_WRONLY|os.O_CREAT|os.O_EXCL|os.O_NOFOLLOW,0o600),"wb") as f:
            f.write(blob);f.flush();os.fsync(f.fileno())
        if create:
            os.link(tmp,path);tmp.unlink()
        else:
            # Existing anchor was authenticated while holding the import lock.
            os.replace(tmp,path)
        sync_dir(path.parent)
    finally:
        if tmp.exists():tmp.unlink()

def sql_value(x):
    # Native script lexer supports SQL-standard doubled quotes. The values
    # have already passed the existing strict typed row converter.
    if x is None:return "NULL"
    if type(x) is bool:return "TRUE" if x else "FALSE"
    if type(x) in (int,Unsigned):return str(x)
    if type(x) is float:
        if not math.isfinite(x):raise ValueError("nonfinite float")
        return repr(x)
    if type(x) is str:return "'"+x.replace("'","''")+"'"
    if type(x) is bytes:return "X'"+x.hex()+"'"
    raise ValueError("unsupported typed value")

def row_bytes(row):
    # Canonical typed digest is not SQL syntax and preserves float bit patterns.
    result=bytearray()
    for x in row:
        if x is None:tag,b=b"n",b""
        elif type(x) is bool:tag,b=b"b",bytes([x])
        elif type(x) is Unsigned:tag,b=b"u",struct.pack(">Q",x)
        elif type(x) is int:tag,b=b"i",struct.pack(">q",x)
        elif type(x) is float:tag,b=b"f",struct.pack(">d",x)
        elif type(x) is str:tag,b=b"t",x.encode("utf-8")
        elif type(x) is bytes:tag,b=b"x",x
        else:raise ValueError("unsupported digest value")
        result+=tag+struct.pack(">Q",len(b))+b
    return bytes(result)

def next_digest(previous,row):
    return sha(bytes.fromhex(previous)+row_bytes(row))

def read_row(raw, columns):
    line=raw.readline(MAX_RECORD+1)
    if not line:return None
    if len(line)>MAX_RECORD:raise ValueError("JSONL record exceeds bound")
    obj=_json(line.decode("utf-8",errors="strict"))
    names=[c["name"] for c in columns]
    if not isinstance(obj,dict) or set(obj)!=set(names):
        raise ValueError("JSONL object keys must exactly match schema")
    return _row([obj[n] for n in names],columns,"jsonl"),line

def batch_rows(raw, cols, cancel, rows_per_batch, bound=False):
    # Source lines can contain huge whitespace relative to decoded row size.
    # Hash accepted lines immediately; do not retain raw input lines across
    # batches. Bound both raw byte work and decoded/SQL bytes.
    vals=[];size=0;tokens=0;raw_size=0;digest=hashlib.sha256()
    slot="("+",".join("?" for _ in cols)+")"
    while len(vals)<rows_per_batch:
        _cancel(cancel);start=raw.tell();item=read_row(raw,cols)
        if item is None:break
        row,line=item
        literal=slot if bound else "("+",".join(sql_value(x) for x in row)+")"
        n=_row_bytes(row) if bound else len(literal.encode("utf-8"))+1
        limit=MAX_BOUND_BYTES if bound else MAX_SCRIPT-16384
        t=4*len(cols)+3
        if n>limit:raise ValueError("record exceeds resumable atomic script budget; use updated native SDK or ordinary importer")
        if vals and (size+n>limit or tokens+t>80000 or raw_size+len(line)>MAX_RAW_BATCH):
            raw.seek(start);break
        vals.append((row,literal));size+=n;tokens+=t;raw_size+=len(line);digest.update(line)
    return vals,digest.hexdigest()

def _checkpoint(db):
    rows=db.query(f"SELECT state FROM {META} WHERE id=1")
    if len(rows)!=1 or type(rows[0][0]) is not bytes:raise ValueError("native checkpoint missing")
    return rows[0][0]

def enforce_generation(db,state,*,after_drop=False):
    if "native_generation" not in state:return
    if not hasattr(db.lib,"atomdb_relational_generation"):raise ValueError("checkpoint requires native generation API")
    expected=state["native_generation"]+(1 if after_drop else 0)
    if db.native_generation()!=expected:raise ValueError("native committed generation does not match authenticated checkpoint")

def bind_next_generation(db,state):
    if hasattr(db.lib,"atomdb_relational_generation"):
        generation=db.native_generation()
        if generation>=2**64-1:raise ValueError("native generation exhausted")
        return {**state,"native_generation":generation+1}
    if "native_generation" in state:raise ValueError("checkpoint requires native generation API")
    return state

def _table_exists(db, name):
    # SHOW TABLES is an actual native query, not inspection of an external DB.
    return any(row[1]==name for row in db.query("SHOW TABLES"))

def state_next(s, tag, **changes):
    if s["seq"]>=2**64-1:raise ValueError("checkpoint sequence exhausted")
    return {**s,**changes,"seq":s["seq"]+1,"attempt":secrets.token_hex(32),"previous":tag}

def verify_rows(db,raw,spec,expected,cancel):
    cols=spec["columns"];names=",".join(c["name"] for c in cols);table=spec["table"]
    _verify_schema(db,spec,verify_indexes=True);raw.seek(0)
    digest=ZERO;count=0;last=None
    def source_rows():
        while True:
            _cancel(cancel);item=read_row(raw,cols)
            if item is None:return
            yield item[0]
    for batch in _chunks(source_rows(),cols,cancel):
        if expected["ordered"]:
            i=0
            def compare(actual):
                nonlocal i
                if i>=len(batch) or not _exact(actual,batch[i]):
                    raise ValueError("exact ordered verification failed")
                i+=1
            query=f"SELECT {names} FROM {table}"+(" WHERE id > ?" if last is not None else "")+f" ORDER BY id LIMIT {len(batch)}"
            db.each(query,() if last is None else (last,),compare)
            if i!=len(batch):raise ValueError("ordered output count differs")
            last=batch[-1][0]
        else:
            for row in batch:
                _cancel(cancel)
                got=db.get(table,row[0])
                if got is None or not _exact(got,row):raise ValueError("exact point verification failed")
        for row in batch:
            count+=1;digest=next_digest(digest,row)
    if count!=expected["rows"] or digest!=expected["output_digest"] or raw.tell()!=expected["offset"]:
        raise ValueError("output digest/count differs from authenticated checkpoint")
    return count

def resumable_import(source,destination,spec,stage_dir,anchor,key,library=None,*,password,db_key=None,
                     resume=False,rows_per_batch=MAX_ROWS,progress=print,cancel=None,fault=lambda _:None):
    if os.name!="posix":raise ValueError("resumable import currently requires Unix durability semantics")
    if not isinstance(key,bytes) or len(key)!=32 or not any(key) or key==db_key or key==password:
        raise ValueError("independent random 32-byte checkpoint key required")
    if type(rows_per_batch) is not int or not 1<=rows_per_batch<=MAX_ROWS:raise ValueError("batch size bound")
    _credentials(password,db_key,False);spec=validate_schema(spec)
    table=spec["table"]
    if table==META:raise ValueError("reserved checkpoint table")
    source=_regular(source);dest=_destination(destination)
    stage_dir=Path(stage_dir).absolute();anchor=Path(anchor).absolute()
    stage_dir=stage_dir.parent.resolve(strict=True)/stage_dir.name
    anchor=anchor.parent.resolve(strict=True)/anchor.name
    if stage_dir==anchor or stage_dir in anchor.parents or anchor==dest:
        raise ValueError("anchor must be outside staging directory")
    if stage_dir.parent.stat().st_dev!=dest.parent.stat().st_dev:
        raise ValueError("stage and destination must be on same filesystem")
    if resume:
        st=stage_dir.lstat()
        if not stat.S_ISDIR(st.st_mode) or st.st_uid!=os.getuid() or st.st_mode&0o077:raise ValueError("stage directory must be private")
    else:
        if anchor.exists() or anchor.is_symlink():raise FileExistsError(anchor)
        stage_dir.mkdir(mode=0o700);sync_dir(stage_dir.parent)
    stage=stage_dir/"data.atomdb";lock=stage_dir/"import.lock"
    fd=os.open(lock,os.O_RDWR|os.O_CREAT|os.O_NOFOLLOW,0o600)
    try:
        fcntl.flock(fd,fcntl.LOCK_EX|fcntl.LOCK_NB)
        with source.open("rb") as raw:
            size=os.fstat(raw.fileno()).st_size
            source_hash=_file_digest(raw).hexdigest()
            raw.seek(0)
            # The canonical immutable source/mapping/destination identity is
            # pinned in every authenticated state; no live remote cursor reuse.
            context={"version":VERSION,"source_sha256":source_hash,"source_size":size,
                     "schema_sha256":sha(canonical(spec)),"destination_sha256":sha(os.fsencode(dest)),
                     "stage_sha256":sha(os.fsencode(stage_dir))}
            cols=spec["columns"];names=",".join(c["name"] for c in cols)
            definition="id UNSIGNED PRIMARY KEY,"+",".join(c["name"]+" "+c["type"]+("" if c["nullable"] else " NOT NULL") for c in cols[1:])
            if resume:
                if not stage.is_file() or stage.is_symlink():raise ValueError("stage database missing or unsafe")
                anchor_blob=secure_read(anchor);a,atag=decode(anchor_blob,key,context)
            else:
                s={**context,"seq":0,"offset":0,"rows":0,"attempt":secrets.token_hex(32),
                   "output_digest":ZERO,"batch_digest":ZERO,"previous":ZERO,"phase":"loading",
                   "import_id":secrets.token_hex(32),"ordered":True,"last_id":None}
                with Database(library,stage,create=True,password=password,key=db_key) as db:
                    s=bind_next_generation(db,s);blob=sign(s,key)
                    ddl=f"CREATE TABLE {table} ({definition}); CREATE TABLE {META} (id UNSIGNED PRIMARY KEY,state BLOB NOT NULL)"
                    if hasattr(db.lib,"atomdb_sql_batch_with_types"):
                        db.execute_atomic_batch(ddl+f"; INSERT INTO {META} VALUES (1,?)",(blob,))
                    else:
                        db.execute(ddl+f"; INSERT INTO {META} VALUES (1,{sql_value(blob)})")
                    enforce_generation(db,s)
                sync_dir(stage_dir);write_anchor(anchor,blob,create=True)
                a,atag=decode(blob,key,context)
            with Database(library,stage,password=password,key=db_key) as db:
                verified_here=False;bound=hasattr(db.lib,"atomdb_sql_batch_with_types")
                if _table_exists(db,META):
                    blob=_checkpoint(db);s,tag=decode(blob,key,context)
                    enforce_generation(db,s)
                    if s["seq"]==a["seq"] and tag==atag:
                        pass
                    elif s["seq"]==a["seq"]+1 and s["previous"]==atag and s["import_id"]==a["import_id"]:
                        # Exactly one native commit can precede external anchor
                        # fsync. An authenticated immediate successor is safe;
                        # older, divergent or multi-step histories fail closed.
                        write_anchor(anchor,blob);a,atag=s,tag
                    else:raise ValueError("checkpoint rollback, divergence or unexpected gap")
                    def commit(new_state,script,label,params=()):
                        nonlocal s,tag
                        new_state=bind_next_generation(db,new_state);new_blob=sign(new_state,key)
                        if bound:
                            db.execute_atomic_batch((script+"; " if script else "")+f"UPDATE {META} SET state=? WHERE id=1",(*params,new_blob))
                        else:
                            if params:raise ValueError("typed batch requires updated native SDK")
                            db.execute((script+"; " if script else "")+f"UPDATE {META} SET state={sql_value(new_blob)} WHERE id=1")
                        enforce_generation(db,new_state)
                        fault(label+"-after-native-commit")
                        write_anchor(anchor,new_blob);s,tag=decode(new_blob,key,context)
                        fault(label+"-after-anchor")
                    if s["phase"]=="loading":
                        raw.seek(s["offset"])
                        while True:
                            batch,bh=batch_rows(raw,cols,cancel,rows_per_batch,bound)
                            if not batch:break
                            digest=s["output_digest"];ordered=s["ordered"];last=s["last_id"]
                            for row,_ in batch:
                                digest=next_digest(digest,row)
                                if last is not None and row[0]<=last:ordered=False
                                last=int(row[0])
                            new=state_next(s,tag,offset=raw.tell(),rows=s["rows"]+len(batch),output_digest=digest,batch_digest=bh,ordered=ordered,last_id=last)
                            fault("batch-before-native-commit")
                            params=tuple(value for row,_ in batch for value in row) if bound else ()
                            commit(new,f"INSERT INTO {table} ({names}) VALUES "+",".join(x[1] for x in batch),"batch",params)
                            progress(f"{table}: {s['rows']} records committed")
                        if raw.tell()!=size:raise ValueError("source length changed")
                        scripts=[f"CREATE {'UNIQUE ' if i['unique'] else ''}INDEX {i['name']} ON {table}({i['column']})" for i in spec["indexes"]]
                        # No-op checkpoint update when no indexes are requested.
                        commit(state_next(s,tag,phase="indexed"),"; ".join(scripts),"indexes")
                    if s["phase"]=="indexed":
                        count=verify_rows(db,raw,spec,s,cancel)
                        if db.check()!=(2,count+1):raise ValueError("native integrity totals differ")
                        raw.seek(0)
                        if _file_digest(raw).hexdigest()!=source_hash:raise ValueError("source changed during import")
                        commit(state_next(s,tag,phase="verified"),"","verified")
                        verified_here=True
                    if s["phase"]!="verified":raise ValueError("invalid final stage")
                    _cancel(cancel)
                    # Never publish a database containing internal checkpoint metadata.
                    db.execute(f"DROP TABLE {META}");fault("after-checkpoint-drop")
                else:
                    if a["phase"]!="verified":raise ValueError("missing checkpoint before verification")
                    s=a
                enforce_generation(db,s,after_drop=True)
                # A restart after DROP must independently re-verify the full
                # target against authenticated source and output digest.
                count=s["rows"] if verified_here else verify_rows(db,raw,spec,s,cancel)
                if db.check()!=(1,count):raise ValueError("native final integrity totals differ")
                raw.seek(0)
                if _file_digest(raw).hexdigest()!=source_hash:raise ValueError("source changed")
            _cancel(cancel);fault("before-publish")
            _publish(stage,dest)
            # Only the importer-owned path is removed; the published hard link
            # remains and no mutable stage alias is retained.
            stage.unlink();sync_dir(stage_dir)
            return {"records":count,"source_sha256":source_hash,"output_digest":s["output_digest"],
                    "checkpoint_sequence":s["seq"],"bytes":dest.stat().st_size}
    finally:os.close(fd)

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("source");p.add_argument("destination");p.add_argument("--schema",required=True)
    p.add_argument("--stage-dir",required=True);p.add_argument("--anchor",required=True)
    p.add_argument("--checkpoint-key-file",required=True);p.add_argument("--password-file",required=True)
    p.add_argument("--key-file");p.add_argument("--library");p.add_argument("--resume",action="store_true")
    a=p.parse_args()
    try:
        key=secure_read(Path(a.checkpoint_key_file))
        result=resumable_import(a.source,a.destination,load_schema(a.schema),a.stage_dir,a.anchor,key,a.library,
            password=secure_read(Path(a.password_file)),db_key=secure_read(Path(a.key_file)) if a.key_file else None,
            resume=a.resume,progress=lambda msg:print(msg,file=sys.stderr))
        print(json.dumps(result,ensure_ascii=False))
    except (OSError,ValueError,RuntimeError,KeyboardInterrupt) as e:
        p.exit(1,f"resumable migration failed: {e}\n")
if __name__=="__main__":main()
