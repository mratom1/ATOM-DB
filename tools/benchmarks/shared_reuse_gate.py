#!/usr/bin/env python3
"""Exact, fixed-workload size regression gate; latency is reported, never hidden."""
import argparse
from pathlib import Path
import subprocess
import re
import json

p=argparse.ArgumentParser(description=__doc__)
p.add_argument("--engine",type=Path,required=True)
p.add_argument("--scratch",type=Path,required=True)
p.add_argument("--output",type=Path,required=True)
a=p.parse_args()
a.output.mkdir(parents=True,exist_ok=True)
out={}
for mode in ("append","reuse"):
    run=subprocess.run([str(a.engine.resolve()),"100000",str(a.scratch.resolve()),"1000","encrypted",mode,"2048"],text=True,capture_output=True)
    (a.output/f"{mode}.log").write_text(run.stdout+run.stderr,encoding="utf-8")
    print(run.stdout, end="")
    run.check_returncode()
    values=dict(re.findall(r"\b([A-Za-z_][A-Za-z_0-9]*)=([^\s]+)",run.stdout))
    assert int(values["final_verified"])==100000 and int(values["old_snapshot_reads"])==20000
    assert int(values["mutation_triplets"])==1000
    out[mode]={k:int(values[k]) for k in ("before_bytes","after_bytes","reused_allocations","refreshes")}
    out[mode]["write_s"]=float(values["write_s"])
assert out["append"]["before_bytes"]==out["reuse"]["before_bytes"], "fixture physical sizes differ"
# Mixed per-statement catalog writes previously grew to 141,980,568 B
# even with only 100k input. The new private mixed DML run reaches ~62 MB
# in both modes. Guard both absolute ceilings; do not punish a faster
# append mode when reuse has little additional garbage available.
for mode in ("append","reuse"):
    assert out[mode]["after_bytes"]<=80_000_000, f"{mode} file exceeded 80 MB fixed-workload budget"
assert out["reuse"]["after_bytes"]*100<=out["append"]["after_bytes"]*105, "reuse regressed size >5% versus append"
# Separate shared_snapshot_reuse tests require actual reclaimed frames.
# Wall time and tail latency are recorded but cannot be gated on shared CI hardware.
(a.output/"summary.json").write_text(json.dumps(out,indent=2),encoding="utf-8")
print("COW GROWTH GATE PASS; latency recorded, not a speed target")
