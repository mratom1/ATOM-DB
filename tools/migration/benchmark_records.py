"""Reproducible native encrypted JSONL import + CSV export; all rows verified."""
import argparse
import hashlib
import json
from pathlib import Path
import platform
import tempfile
import time

from records import import_records, export_records

SCHEMA = {"table":"words","columns":[
    {"name":"id","type":"UNSIGNED","nullable":False},
    {"name":"english","type":"TEXT","nullable":False},
    {"name":"myanmar","type":"TEXT","nullable":True},
    {"name":"score","type":"INTEGER","nullable":False},
    {"name":"payload","type":"BLOB","nullable":True}],
    "indexes":[{"name":"ix_english","column":"english","unique":False}]}

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--count",type=int,default=100000)
    p.add_argument("--library",required=True)
    p.add_argument("--workdir",type=Path,required=True)
    a=p.parse_args()
    if not 0<=a.count<=2**64-1:
        p.error("count outside supported unsigned range")
    library=Path(a.library).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="atomdb-record-bench-",dir=a.workdir) as td:
        d=Path(td)
        source=d/"input.jsonl"
        dest=d/"data.atomdb"
        csv_path=d/"output.csv"
        start=time.monotonic()
        with source.open("w",encoding="utf-8",newline="\n") as out:
            for i in range(a.count):
                out.write(json.dumps({"id":i,"english":f"word{i%4096}","myanmar":None if i%7==0 else f"မြန်မာစာ {i}","score":-i,"payload":"AP8=" if i%3==0 else None},ensure_ascii=False,separators=(",",":"))+"\n")
        generated=time.monotonic()-start
        pw=b"benchmark fixture only"
        start=time.monotonic()
        imp=import_records(source,dest,SCHEMA,"jsonl",library,password=pw,progress=lambda _:None)
        elapsed_import=time.monotonic()-start
        start=time.monotonic()
        exp=export_records(dest,csv_path,SCHEMA,"csv",library,password=pw,allow_plaintext_export=True,progress=lambda _:None)
        elapsed_export=time.monotonic()-start
        assert imp["records"]==exp["records"]==a.count
        report={"records":a.count,"source_bytes":source.stat().st_size,"native_library_sha256":hashlib.sha256(library.read_bytes()).hexdigest(),"python":platform.python_version(),"platform":platform.platform(),"source_generation_seconds":generated,"import_seconds_including_reopen_exact_verification":elapsed_import,"export_seconds_including_exact_verification":elapsed_export,"import":imp,"export":exp}
        try:
            import resource
            report["process_maxrss_raw"]=resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
            report["process_maxrss_units"]="KiB on Linux, bytes on macOS"
        except ImportError:
            pass
        print(json.dumps(report,indent=2,ensure_ascii=False))
if __name__=="__main__":
    main()
