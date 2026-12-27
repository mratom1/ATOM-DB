"""NYC TLC January 2025 public Parquet, typed every-row verification."""
import os,time,struct,hashlib,json,math,sys,collections,random
from pathlib import Path
import pyarrow as pa,pyarrow.parquet as pq
from native_typed_abi import Native,V,text,update_hash
from atomdb import TimestampMicros,Unsigned
root=Path(__file__).resolve().parent
source=root/'yellow-2025-01.parquet'
spec=pq.ParquetFile(source).schema_arrow
cols=[f.name.lower() for f in spec]
types=['TIMESTAMP' if pa.types.is_timestamp(f.type) else 'INTEGER' if pa.types.is_integer(f.type) else 'REAL' if pa.types.is_floating(f.type) else 'TEXT' for f in spec]
def batches():
 p=pq.ParquetFile(source)
 for b in p.iter_batches(batch_size=8192):
  arrays=[]
  for i,c in enumerate(b.columns):
   arrays.append(c.cast(pa.int64()).to_pylist() if types[i]=='TIMESTAMP' else c.to_pylist())
  yield zip(*arrays)
def source_rows():
 i=0
 for b in batches():
  for row in b:
   i+=1
   yield (i,*(TimestampMicros(x) if ty=='TIMESTAMP' and x is not None else x for x,ty in zip(row,types)))
def typed(row):
 return (V(2,row[0]),*(V(0) if x is None else V(11,int(x)) if t=='TIMESTAMP' else V(1,x) if t=='INTEGER' else V(3,x) if t=='REAL' else text(x) for x,t in zip(row[1:],types)))
def main():
 path=root/'nyc-taxi.atomdb';pw=b'public benchmark only';db=Native(path,pw,True)
 n=0;h=hashlib.sha256();counts=collections.Counter();samples={}
 keyset=set(random.Random(11).sample(range(1,pq.ParquetFile(source).metadata.num_rows+1),100))
 def feed():
  nonlocal n
  for row in source_rows():
   vals=typed(row);update_hash(h,vals);n+=1
   counts[row[1+cols.index('payment_type')]]+=1
   if row[0] in keyset:samples[row[0]]=vals
   if n%500000==0:print('bulk rows streamed',n,flush=True)
   yield row
 try:
  db.run('CREATE TABLE trips(id UNSIGNED PRIMARY KEY,'+','.join(c+' '+t for c,t in zip(cols,types))+')')
  start=time.monotonic();inserted=db.db.bulk_insert_sorted('trips',feed());load_s=time.monotonic()-start
  assert inserted==n==pq.ParquetFile(source).metadata.num_rows
  db.close();db=Native(path,pw,False)
  actual=hashlib.sha256();m=0
  def receive(row):
   nonlocal m
   update_hash(actual,row);m+=1
   if m%500000==0:print('exact reopen rows scanned',m,flush=True)
  start=time.monotonic();db.run('SELECT * FROM trips ORDER BY id',on_row=receive);verify_s=time.monotonic()-start
  assert m==n and actual.digest()==h.digest()
  checked=db.check();assert checked==(1,n)
  query=[]
  for k,v in samples.items():
   got=[];t=time.perf_counter_ns();db.run('SELECT * FROM trips WHERE id=?',(V(2,k),),on_row=got.append);query.append(time.perf_counter_ns()-t);assert got==[v]
  groups=[];start=time.monotonic()
  db.run('SELECT payment_type,COUNT(*) FROM trips GROUP BY payment_type',on_row=groups.append)
  group_s=time.monotonic()-start
  actual_counts={(None if k.tag==0 else k.v):v.v for k,v in groups}
  assert actual_counts==counts
  result={'rows':n,'source_parquet_bytes':source.stat().st_size,'encrypted_atomdb_bytes':path.stat().st_size,'bulk_seconds':load_s,'exact_reopen_seconds':verify_s,'point_p95_ms':sorted(query)[94]/1e6,'group_count_seconds':group_s,'verified_group_keys':len(groups),'source_sha256':hashlib.file_digest(source.open('rb'),'sha256').hexdigest()}
  with open(root/'taxi-report.json','x') as f:json.dump(result,f,indent=2)
  print(json.dumps(result),flush=True)
 finally:db.close()
if __name__=='__main__':main()
