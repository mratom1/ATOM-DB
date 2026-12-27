"""Synthetic typed Parquet and JSON array exact native roundtrip."""
import argparse,hashlib,json,pathlib,resource,tempfile,time
import pyarrow as pa,pyarrow.parquet as pq
from records import _arrow_schema,import_records,export_records
SPEC={"table":"rows","columns":[{"name":"id","type":"UNSIGNED","nullable":False},{"name":"value","type":"INTEGER","nullable":False},{"name":"word","type":"TEXT","nullable":False}],"indexes":[]}
def main():
 p=argparse.ArgumentParser();p.add_argument("--count",type=int,default=100000);p.add_argument("--workdir",required=True);a=p.parse_args()
 n=a.count;assert n>0
 with tempfile.TemporaryDirectory(prefix="atomdb-record-bench-",dir=a.workdir) as td:
  base=pathlib.Path(td)
  for fmt in ("parquet","json"):
   source=base/f"input.{fmt}";db=base/f"{fmt}.atomdb";out=base/f"out.{fmt}"
   if fmt=="parquet":
    schema=_arrow_schema(SPEC["columns"])
    with pq.ParquetWriter(source,schema,compression="zstd",write_page_checksum=True) as w:
     for i in range(0,n,8192):
      k=list(range(i,min(n,i+8192)));arrays=[pa.array(k,type=pa.uint64()),pa.array([-x for x in k],type=pa.int64()),pa.array([f"မြန်မာ-{x}" for x in k],type=pa.string())]
      w.write_table(pa.Table.from_arrays(arrays,schema=schema))
   else:
    with source.open("w",encoding="utf8") as f:
     f.write("[")
     for i in range(n):
      if i:f.write(",")
      f.write(json.dumps({"id":i,"value":-i,"word":f"မြန်မာ-{i}"},ensure_ascii=False,separators=(",",":")))
     f.write("]")
   t=time.perf_counter();x=import_records(source,db,SPEC,fmt,password=b"ephemeral benchmark",progress=lambda _:None);load=time.perf_counter()-t
   assert x["records"]==n;t=time.perf_counter();y=export_records(db,out,SPEC,fmt,password=b"ephemeral benchmark",allow_plaintext_export=True,progress=lambda _:None);exp=time.perf_counter()-t
   assert y["records"]==n
   print(json.dumps({"format":fmt,"records":n,"source_bytes":source.stat().st_size,"encrypted_db_bytes":db.stat().st_size,"export_bytes":out.stat().st_size,"import_exact_verified_s":load,"export_exact_verified_s":exp,"process_peak_rss_kib":resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,"source_sha256":x["source_sha256"],"export_sha256":y["sha256"]}),flush=True)
if __name__=="__main__":main()
