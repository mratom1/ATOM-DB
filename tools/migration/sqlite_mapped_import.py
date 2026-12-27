"""Explicit data-only SQLite migration, for schemas outside the strict importer.

Preserves all ordinary scalar column values and SQLite rowid as unsigned id.
This is NOT an automatic application cutover: constraints, views, triggers,
index semantics and source SQL require review. No source/destination overwrite.
"""
from __future__ import annotations
import argparse, json, math, os, re, sqlite3, struct, tempfile, time
from pathlib import Path
from sqlite_to_atomdb import Database, Unsigned, exact_rows, scalar_bytes, MAX_ROW_BYTES, MAX_BATCH_BYTES
from atomdb import AtomError
def quote(s):return '"'+s.replace('"','""')+'"'
def identifier(name,used):
    s=re.sub(r'[^a-z0-9_]','_',name.lower())
    if not s or not re.match(r'[a-z_]',s):s='c_'+s
    s=s[:60]
    root=s;n=0
    while s in used:
        n+=1;s=root[:53]+'_'+str(n)
    used.add(s);return s
def open_source(path):
    conn=sqlite3.connect(Path(path).resolve(strict=True).as_uri()+'?mode=ro',uri=True)
    conn.execute('PRAGMA query_only=ON');conn.execute('PRAGMA trusted_schema=OFF')
    conn.setlimit(sqlite3.SQLITE_LIMIT_LENGTH,16*1024*1024);conn.execute('BEGIN')
    return conn
def plan(conn):
    tables=[];used=set();objects=[]
    for src,kind,definition in conn.execute("SELECT name,type,sql FROM sqlite_schema WHERE lower(substr(name,1,7)) != 'sqlite_' ORDER BY name"):
        if kind=='index':continue
        if kind!='table':objects.append((src,kind));continue
        if not definition or re.match(r'CREATE\s+VIRTUAL',definition,re.I) or re.search(r'\bWITHOUT\s+ROWID\b',definition,re.I):
            raise ValueError('virtual/without-rowid table requires separate mapping')
        t=identifier(src,used);cols=[];names={'id'}
        for _,n,ty,notnull,default,pk,hidden in conn.execute('PRAGMA table_xinfo('+quote(src)+')'):
            if hidden or ty.upper() not in ('INTEGER','REAL','TEXT','BLOB'):
                raise ValueError(f'{src}: non-scalar or generated column requires separate mapping')
            # SQLite can store +/-Infinity as REAL; native ATOM numeric
            # semantics intentionally reject nonfinite values. Explicit
            # data-only fallback retains every IEEE-754 bit, not a NULL or
            # rounded number, and reports the lost numeric query semantics.
            native=ty.upper();codec=None
            if native=='REAL':
                if any(type(x)==float and not math.isfinite(x) for x, in conn.execute('SELECT '+quote(n)+' FROM '+quote(src))):
                    native='BLOB';codec='ieee754_binary64_big_endian'
            cols.append({'source':n,'target':identifier(n,names),'type':native,'source_type':ty.upper(),'codec':codec,'not_null':bool(notnull),'primary_position':pk,'default_present':default is not None})
        if not cols:raise ValueError('empty source table')
        rowid=next((x for x in ('rowid','_rowid_','oid') if x not in {c['source'].lower() for c in cols}),None)
        if rowid is None:raise ValueError('source shadows all rowid aliases')
        lo,hi=conn.execute(f'SELECT min({rowid}), max({rowid}) FROM {quote(src)}').fetchone()
        if lo is not None and lo<0:raise ValueError('negative rowid requires explicit ID mapping')
        indexes=[]
        for _,iname,unique,origin,partial in conn.execute('PRAGMA index_list('+quote(src)+')'):
            keys=[k for k in conn.execute('PRAGMA index_xinfo('+quote(iname)+')') if k[5]]
            indexes.append({'name':iname,'unique':bool(unique),'origin':origin,'partial':bool(partial),'columns':[k[2] for k in keys],'binary_ascending':all(k[1]>=0 and not k[3] and k[4].upper()=='BINARY' for k in keys)})
        tables.append({'source':src,'target':t,'rowid':rowid,'columns':cols,'indexes':indexes,'foreign_keys':len(list(conn.execute('PRAGMA foreign_key_list('+quote(src)+')'))),'constraints_review_required':True})
    return {'mode':'explicit data-only; constraints and source SQL require review','tables':tables,'other_objects_not_mapped':objects}
def source_rows(conn,t):
    sql='SELECT '+t['rowid']+','+','.join(quote(c['source']) for c in t['columns'])+' FROM '+quote(t['source'])+' ORDER BY '+t['rowid']
    for row in conn.execute(sql):
        out=[Unsigned(row[0])]
        for x,c in zip(row[1:],t['columns'],strict=True):
            ty=c['type']
            if x is not None and c.get('codec')=='ieee754_binary64_big_endian':
                if type(x)!=float:raise ValueError('incompatible real storage class')
                x=struct.pack('>d',x)
            if x is None:
                if c['not_null']:raise ValueError('unexpected NULL')
            elif not ((ty=='INTEGER' and type(x)==int) or (ty=='REAL' and type(x)==float and math.isfinite(x)) or (ty=='TEXT' and type(x)==str) or (ty=='BLOB' and type(x)==bytes)):
                raise ValueError(f"dynamic incompatible storage class: {t['source']}.{c['source']}")
            out.append(x)
        if sum(scalar_bytes(x) for x in out)>MAX_ROW_BYTES:raise ValueError('row exceeds native bound')
        yield tuple(out)
def batches(rows,width):
    batch=[];size=0;cap=min(512,40000//(width+1))
    for row in rows:
        n=sum(scalar_bytes(x) for x in row)
        if batch and (len(batch)>=cap or size+n>MAX_BATCH_BYTES):yield batch;batch=[];size=0
        batch.append(row);size+=n
    if batch:yield batch
def verify(conn,db,t):
    n=0;last=None
    for batch in batches(source_rows(conn,t),len(t['columns'])+1):
        got=[];query='SELECT * FROM '+t['target']+(' WHERE id > ?' if last is not None else '')+f' ORDER BY id LIMIT {len(batch)}'
        db.execute(query,(Unsigned(last),) if last is not None else (),got.append)
        if not exact_rows(got,batch):raise RuntimeError('exact typed row mismatch: '+t['target'])
        n+=len(got);last=got[-1][0]
    extra=[];db.execute('SELECT id FROM '+t['target']+(' WHERE id > ?' if last is not None else '')+' ORDER BY id LIMIT 1',(Unsigned(last),) if last is not None else (),extra.append)
    if extra:raise RuntimeError('unexpected destination rows')
    return n
def recreate_indexes(db,report,progress=print):
    """Map compatible binary ordinary indexes with explicit limitations.
    Text/composite native indexes preserve exact equality, not B-tree
    lexicographic order. Unmapped constraints must remain visible.
    """
    used=set()
    for table in report['tables']:
        source_to_target={c['source']:c for c in table['columns']};seen={}
        for idx in sorted(table['indexes'],key=lambda i:not i['unique']):
            cols=[source_to_target.get(c) for c in idx['columns']]
            idx['status']='not_recreated';idx['reason']=None
            if idx['partial'] or not idx['binary_ascending'] or not 1<=len(cols)<=8 or any(c is None or c.get('codec') or c['type'] not in ('INTEGER','REAL','TEXT') for c in cols):
                idx['reason']='unsupported source index ordering, expression, predicate, or type';continue
            targets=tuple(c['target'] for c in cols)
            if targets in seen:
                prior=seen[targets]
                if not idx['unique'] or prior['unique']:
                    idx.update(status='covered_by_existing_native_index',native_name=prior['native_name'],reason='duplicate key shape; equality coverage')
                    continue
                idx['reason']='native duplicate key shape requires review';continue
            index=identifier('ix_'+idx['name'],used)
            try:
                db.execute(f"CREATE {'UNIQUE ' if idx['unique'] else ''}INDEX {index} ON {table['target']} ({','.join(targets)})")
            except AtomError as e:
                if e.status not in (2,5):raise
                idx['reason']='native refused index (status '+str(e.status)+')';continue
            idx.update(status='created',native_name=index,reason=None,semantics='equality-only hash' if len(cols)>1 or cols[0]['type']=='TEXT' else 'ordered numeric')
            seen[targets]=idx
            progress(f"{table['target']}: index {index} mapped")
    return sum(i['status'] in ('created','covered_by_existing_native_index') for t in report['tables'] for i in t['indexes'])
def migrate(source,destination,library,password,progress=print,recreate=False):
    source=Path(source).resolve(strict=True);destination=Path(destination).absolute()
    if destination.exists() or destination.is_symlink():raise FileExistsError(destination)
    parent=destination.parent.resolve(strict=True);start=time.monotonic()
    conn=open_source(source)
    try:
        report=plan(conn);total=0
        with tempfile.TemporaryDirectory(prefix='.atomdb-mapped-',dir=parent) as tmp:
            stage=Path(tmp)/'verified.atomdb'
            with Database(library,stage,create=True,password=password) as db:
                for t in report['tables']:
                    cols=t['columns'];table=t['target']
                    db.execute('CREATE TABLE '+table+' (id UNSIGNED PRIMARY KEY,'+','.join(c['target']+' '+c['type']+(' NOT NULL' if c['not_null'] else '') for c in cols)+')')
                    slot='('+','.join('?' for _ in range(len(cols)+1))+')';n=0
                    # Use native streaming bulk sorted API when the matching
                    # library provides it, otherwise keep bounded SQL batches.
                    if hasattr(db.lib,'atomdb_bulk_insert_sorted'):
                        n=db.bulk_insert_sorted(table,source_rows(conn,t))
                    else:
                        for batch in batches(source_rows(conn,t),len(cols)+1):
                            db.execute('INSERT INTO '+table+' VALUES '+','.join([slot]*len(batch)),tuple(x for row in batch for x in row));n+=len(batch)
                    t['records']=n;total+=n
                    # Explicit data-only mode: do not silently claim indexes
                    # or constraints were preserved. Report each original.
                    for idx in t['indexes']:idx['status']='not_recreated_data_only'
                    progress(f'{table}: {n} copied')
                if recreate:report['mapped_indexes']=recreate_indexes(db,report,progress)
                if db.check()!=(len(report['tables']),total):raise RuntimeError('integrity counts mismatch')
            with Database(library,stage,password=password) as reopened:
                for t in report['tables']:
                    if verify(conn,reopened,t)!=t['records']:raise RuntimeError('reopened count mismatch')
                    progress(f"{t['target']}: {t['records']} exact reopened")
                if reopened.check()!=(len(report['tables']),total):raise RuntimeError('reopen integrity mismatch')
            with stage.open('r+b') as f:os.fsync(f.fileno())
            os.link(stage,destination)
            if os.name=='posix':
                fd=os.open(parent,os.O_RDONLY|os.O_DIRECTORY)
                try:os.fsync(fd)
                finally:os.close(fd)
        report.update(records=total,bytes=destination.stat().st_size,seconds=time.monotonic()-start)
        return report
    finally:conn.close()
if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('source');p.add_argument('destination',nargs='?');p.add_argument('--library');p.add_argument('--report');p.add_argument('--plan',action='store_true');p.add_argument('--data-only',action='store_true');p.add_argument('--password-file');p.add_argument('--recreate-indexes',action='store_true')
    a=p.parse_args()
    if a.plan:
        c=open_source(a.source)
        try:print(json.dumps(plan(c),indent=2))
        finally:c.close()
    else:
        if not (a.data_only and a.destination and a.library and a.report and a.password_file):p.error('explicit --data-only, destination, --library, --report and --password-file required')
        pw=Path(a.password_file).read_bytes()
        if not pw:p.error('empty password')
        if Path(a.report).exists():raise FileExistsError(a.report)
        r=migrate(a.source,a.destination,a.library,pw,lambda s:print(s,flush=True),recreate=a.recreate_indexes)
        with open(a.report,'x',encoding='utf8') as f:json.dump(r,f,indent=2)
        print(json.dumps({k:v for k,v in r.items() if k!='tables'}))
