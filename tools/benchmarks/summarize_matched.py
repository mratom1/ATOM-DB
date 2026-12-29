#!/usr/bin/env python3
"""Summarize completed exact matched plaintext benchmark logs, fail closed.
P95 is median of each run's independently calculated batch P95, NOT pooled P95.
All sizes are bytes and times are seconds unless a field explicitly says us.
"""
import argparse
import json
import math
from pathlib import Path
import re
from statistics import median

def fields(line):
    return dict(re.findall(r"([A-Za-z0-9_]+)=([^\s]+)", line))

def only(lines, marker):
    found=[line for line in lines if line.startswith(marker)]
    if len(found)!=1: raise ValueError(f"expected one {marker}, found {len(found)}")
    return fields(found[0])

def parse(path,n,mode):
    lines=path.read_text(encoding="utf-8").splitlines()
    info=only(lines,"sqlite_version=" if mode=="sqlite" else "records=")
    if any(int(info[key])!=value for key,value in {"records":n,"final_verified":n,"mutation_triplets":10000,"old_snapshot_reads":20000}.items()):
        raise ValueError(f"invalid benchmark verification: {path}")
    if mode=="sqlite":
        if (info["encryption"],info["synchronous"],info["journal"],info["cache_kib_per_connection"])!=("off","FULL","WAL","8192"):
            raise ValueError(f"SQLite durability/cache mismatch: {path}")
        before=int(only(lines,"before_main_bytes=")["before_total_bytes"])
        after=int(only(lines,"pinned_after_main_bytes=")["pinned_after_total_bytes"])
    else:
        if (info["encryption"],info["cache_mib"],info["dirty_mib"],info["reuse"])!=("false","8","8","false"):
            raise ValueError(f"native settings mismatch: {path}")
        if "page_size" in info and info["page_size"]!="4096": raise ValueError("page size mismatch")
        if mode in ("compact","prior","current") and info.get("compact")!="true": raise ValueError("not compact mode")
        if mode=="legacy" and info.get("compact")!="false": raise ValueError("not legacy mode")
        f=only(lines,"bulk_s=");before=int(f["before_bytes"]);after=int(f["after_bytes"])
    f=only(lines,"bulk_s=");p=only(lines,"batch_commit_us ")
    result={key:float(f[key]) for key in ("bulk_s","index_s","write_s","initial_verify_s","final_verify_s","concurrent_wall_s")}
    result.update(batch_p95_us=float(p["p95"]),before_bytes=before,pinned_bytes=after)
    if any(not math.isfinite(v) or v<0 for v in result.values()): raise ValueError(f"invalid metric: {path}")
    return result

def summarize(root,modes,counts):
    out={}
    for n in counts:
        out[str(n)]={}
        for mode in modes:
            runs=[parse(root/f"{mode}-{n}-{rep}.log",n,mode) for rep in (1,2,3)]
            out[str(n)][mode]={"runs":runs,"metrics":{key:{"median":median([r[key] for r in runs]),"min":min(r[key] for r in runs),"max":max(r[key] for r in runs)} for key in runs[0]}}
    return out

if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("directory",type=Path)
    p.add_argument("--modes",nargs="+",default=["baseline","legacy","compact","sqlite"])
    p.add_argument("--counts",nargs="+",type=int,default=[1000000,10000000])
    a=p.parse_args()
    print(json.dumps(summarize(a.directory,a.modes,a.counts),indent=2,allow_nan=False))
