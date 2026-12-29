"""Reproducible native encrypted import benchmark, interrupted via os._exit.
Use a dedicated writable scratch directory. No existing files are overwritten.
"""
import argparse
import json
import os
from pathlib import Path
import platform
import resource
import shutil
import subprocess
import sys
import tempfile
import time
from resumable_jsonl import resumable_import

SCHEMA={"table":"events","columns":[
 {"name":"id","type":"UNSIGNED","nullable":False},
 {"name":"message","type":"TEXT","nullable":False},
 {"name":"score","type":"INTEGER","nullable":False}]}
# Synthetic fixture credentials only. Never use these for real imports.
PASS=b"benchmark fixture only"
MAC=b"X"*32

def migrate(d, resume, stop):
    batches=0
    def fault(label):
        nonlocal batches
        if label=="batch-after-native-commit":
            batches+=1
            if batches==stop:os._exit(77)
    return resumable_import(d/"events.jsonl",d/"events.atomdb",SCHEMA,d/"stage",d/"anchor",MAC,
         password=PASS,resume=resume,progress=lambda _:None,fault=fault)

def main():
    if len(sys.argv)>1 and sys.argv[1]=="child":
        migrate(Path(sys.argv[2]),False,int(sys.argv[3]));raise SystemExit(2)
    p=argparse.ArgumentParser(description=__doc__);p.add_argument("--records",type=int,default=100000)
    p.add_argument("--scratch",required=True);a=p.parse_args()
    if not 1024<=a.records<=1_000_000_000:p.error("choose 1024..1 billion rows")
    scratch=Path(a.scratch).resolve(strict=True)
    # Conservative minimum for this workload; not a guarantee for arbitrary
    # data, index or high-water COW growth.
    if shutil.disk_usage(scratch).free < a.records*300+256*1024**2:
        p.error("insufficient scratch capacity for requested fixture; use larger storage")
    with tempfile.TemporaryDirectory(dir=scratch,prefix="atomdb-import-resume-") as work:
        d=Path(work);src=d/"events.jsonl";t=time.monotonic()
        with src.open("w",encoding="utf-8") as f:
            for i in range(a.records):
                f.write(json.dumps({"id":i,"message":"မြန်မာ "+str(i),"score":i%1001},ensure_ascii=False)+"\n")
        start=time.monotonic();stop=max(1,a.records//1024)
        child=subprocess.run([sys.executable,__file__,"child",str(d),str(stop)],check=False)
        if child.returncode!=77:raise RuntimeError("expected abrupt child exit at durable batch")
        if (d/"events.atomdb").exists():raise RuntimeError("unverified destination was published")
        paused=time.monotonic();result=migrate(d,True,0);end=time.monotonic()
        if result["records"]!=a.records:raise RuntimeError("verification count mismatch")
        print(json.dumps({"system":platform.platform(),"python":platform.python_version(),
            "records":a.records,"source_bytes":src.stat().st_size,"abrupt_exit_code":77,
            "interrupted_after_native_committed_batches":stop,
            "generate_seconds":start-t,"before_resume_seconds":paused-start,
            "resume_verify_publish_seconds":end-paused,"total_import_seconds":end-start,
            "parent_peak_rss_kib":resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,
            "child_peak_rss_kib":resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss,**result},indent=2))
if __name__=="__main__":main()
