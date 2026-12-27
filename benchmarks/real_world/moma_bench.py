"""Public-domain MoMA metadata, preserving every CSV field (except IDs typed as u64).
A normalized bridge is derived from artist IDs; no museum images are fetched.
"""
import csv,sqlite3,re,hashlib,time,json,os,random,sys,statistics,math
from pathlib import Path
from native_typed_abi import Native,V,text,update_hash
root=Path(__file__).resolve().parent
def name(n):return re.sub(r'[^a-z0-9]+','_',n.lower()).strip('_')
def timeit(fn):
 s=time.perf_counter();r=fn();return r,time.perf_counter()-s
def main():
 sq=sqlite3.connect(root/'moma.sqlite');sq.execute('PRAGMA journal_mode=WAL');sq.execute('PRAGMA synchronous=FULL')
 db=Native(root/'moma.atomdb',b'public benchmark only',True)
 sizes={};rows={};times={};tables={}
 try:
  for file,table,sourcekey in [('Artists','artists','ConstituentID'),('Artworks','artworks','ObjectID')]:
   with open(root/(file+'.data.csv'),encoding='utf-8-sig',newline='') as f:
    reader=csv.DictReader(f);fields=[x for x in reader.fieldnames if x!=sourcekey];cols=[name(x) for x in fields]
    assert len(set(cols))==len(cols) and 'id' not in cols
    tables[table]=cols
    sq.execute('CREATE TABLE '+table+' (id INTEGER PRIMARY KEY,'+','.join(c+' TEXT NOT NULL' for c in cols)+')')
    db.run('CREATE TABLE '+table+' (id UNSIGNED PRIMARY KEY,'+','.join(c+' TEXT NOT NULL' for c in cols)+')')
    t=time.perf_counter();count=0
    with sq:
     sq.executemany('INSERT INTO '+table+' VALUES ('+','.join('?' for _ in range(len(cols)+1))+')',((int(r[sourcekey]),*(r[c] for c in fields)) for r in reader))
    times[table+'_sqlite_s']=time.perf_counter()-t
  sq.execute('CREATE TABLE links(id INTEGER PRIMARY KEY,artwork_id INTEGER NOT NULL,artist_id INTEGER NOT NULL)')
  db.run('CREATE TABLE links(id UNSIGNED PRIMARY KEY,artwork_id UNSIGNED NOT NULL,artist_id UNSIGNED NOT NULL)')
  with sq:
   batch=[];n=0
   for i,ids in sq.execute('SELECT id,constituentid FROM artworks ORDER BY id'):
    for a in ids.split(','):
     a=a.strip()
     if a.isdigit():n+=1;batch.append((n,i,int(a)))
     if len(batch)>=1000:sq.executemany('INSERT INTO links VALUES (?,?,?)',batch);batch.clear()
   if batch:sq.executemany('INSERT INTO links VALUES (?,?,?)',batch)
  tables['links']=['artwork_id','artist_id']
  for table,cols in tables.items():
   t=time.perf_counter();n=0;h=hashlib.sha256()
   source=sq.execute('SELECT * FROM '+table+' ORDER BY id')
   while True:
    batch=source.fetchmany(200)
    if not batch:break
    params=[]
    for row in batch:
     typed=(V(2,row[0]),*(V(2,x) if table=='links' else text(x) for x in row[1:]))
     update_hash(h,typed);params.extend(typed);n+=1
    db.run('INSERT INTO '+table+' VALUES '+','.join('('+','.join('?' for _ in batch[0])+')' for _ in batch),params)
   rows[table]={'rows':n,'hash':h.hexdigest()};times[table+'_atom_s']=time.perf_counter()-t
   print(json.dumps({'loaded':table,'rows':n,'seconds':times[table+'_atom_s']}),flush=True)
  for table,col in [('artworks','department'),('links','artwork_id'),('links','artist_id')]:
   s='CREATE INDEX ix_'+table+'_'+col+' ON '+table+'('+col+')'
   with sq:sq.execute(s)
   db.run(s)
  db.close();db=Native(root/'moma.atomdb',b'public benchmark only',False)
  for table,entry in rows.items():
   h=hashlib.sha256();n=0
   def visit(row):
    nonlocal n
    update_hash(h,row);n+=1
   db.run('SELECT * FROM '+table+' ORDER BY id',on_row=visit)
   assert n==entry['rows'] and h.hexdigest()==entry['hash'],table
  queries=[]
  def comparison(label,q,params,types):
   at=[];st=[];matches=0
   try:
    for v in params:
     t=time.perf_counter_ns();left=sq.execute(q,v).fetchall();st.append(time.perf_counter_ns()-t)
     out=[];t=time.perf_counter_ns();db.run(q,tuple(V(2,x) if isinstance(x,int) else text(x) for x in v),on_row=out.append);at.append(time.perf_counter_ns()-t)
     expected=[tuple(V(2,x) if typ=='u' else text(x) for x,typ in zip(r,types)) for r in left]
     assert expected==out
     matches+=1
    result={'query':label,'matched':matches,'sqlite_p95_ms':sorted(st)[math.ceil(.95*len(st))-1]/1e6,'atom_p95_ms':sorted(at)[math.ceil(.95*len(at))-1]/1e6}
   except Exception as e:result={'query':label,'matched':matches,'error':type(e).__name__,'status':getattr(e,'status',None)}
   queries.append(result);print(json.dumps(result),flush=True)
  rng=random.Random(431);keys=[r[0] for r in sq.execute('SELECT id FROM artworks')]
  comparison('artwork by primary ID','SELECT id,title,department FROM artworks WHERE id=?',[(k,) for k in rng.choices(keys,k=100)],'utt')
  comparison('recent department ordered listing','SELECT id,title,dateacquired FROM artworks WHERE department=? ORDER BY dateacquired DESC,id DESC LIMIT 20',[(sq.execute('SELECT department FROM artworks WHERE id=?',(k,)).fetchone()[0],) for k in rng.choices(keys,k=10)],'utt')
  comparison('original artist metadata three-way join','SELECT a.id,a.title,p.displayname FROM artworks a JOIN links l ON a.id=l.artwork_id JOIN artists p ON l.artist_id=p.id WHERE a.id=? ORDER BY p.displayname',[(k,) for k in rng.choices(keys,k=40)],'utt')
  count=db.check();sq.execute('PRAGMA wal_checkpoint(TRUNCATE)')
  out={'rows':{k:v['rows'] for k,v in rows.items()},'verified':count,'bytes':{'sqlite':(root/'moma.sqlite').stat().st_size,'atom':(root/'moma.atomdb').stat().st_size},'times':times,'queries':queries,'caveat':'native encrypted; SQLite unencrypted; source strings preserved as text, bridge derived'}
  with open(root/'report.json','x') as f:json.dump(out,f,indent=2)
  print(json.dumps(out),flush=True)
 finally:db.close();sq.close()
if __name__=='__main__':main()
