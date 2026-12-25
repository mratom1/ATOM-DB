#!/usr/bin/env python3
"""Run reproducible, durable, synthetic baseline. No global cache flush or production files."""
import argparse, pathlib, platform, subprocess, tempfile, time, os, json, resource, shutil
p=argparse.ArgumentParser();p.add_argument('--binary',default='target/release/atomdb');p.add_argument('--records',nargs='+',type=int,default=[100_000,1_000_000,10_000_000]);p.add_argument('--queries',type=int,default=10_000);p.add_argument('--batch',type=int,default=2**64-1);p.add_argument('--directory',default='.');p.add_argument('--output',default='benchmarks/results.json');args=p.parse_args()
root=pathlib.Path(args.directory).resolve();binary=str(pathlib.Path(args.binary).resolve());model='unknown';mem='unknown'
try:
    model=next(x.split(':',1)[1].strip() for x in pathlib.Path('/proc/cpuinfo').read_text().splitlines() if x.startswith('model name'));mem=next(x for x in pathlib.Path('/proc/meminfo').read_text().splitlines() if x.startswith('MemTotal:'))
except (OSError,StopIteration):pass
report={'platform':platform.platform(),'cpu':model,'logical_cpus':os.cpu_count(),'memory':mem,'storage':'virtual filesystem; underlying device not verified','durability':'data sync then alternate superblock write and full sync, every transaction','cache':'OS cache warm/mixed, reopened after load; cold cache not tested','concurrency':1,'record_distribution':'ascending uint64 key, 64 byte value (key LE + zeros), seeded xorshift random point lookups','mode':'sorted bottom-up bulk' if args.batch==2**64-1 else 'incremental COW writes','results':[]}
for n in args.records:
    if n<=0:raise SystemExit('records must be positive')
    # conservative capacity guard; no existing file overwritten.
    estimate=n*(120 if args.batch==2**64-1 else 24000)+64*1024*1024
    if shutil.disk_usage(root).free<estimate: print(f'SKIP {n}: conservative disk estimate {estimate} bytes exceeds free',flush=True);report['results'].append({'records':n,'status':'skipped','reason':'disk capacity'});continue
    with tempfile.TemporaryDirectory(prefix='atomdb-bench-',dir=root) as d:
        f=pathlib.Path(d)/'synthetic.atomdb';t=time.monotonic();before=resource.getrusage(resource.RUSAGE_CHILDREN);r=subprocess.run([binary,'bench',str(f),str(n),str(args.batch),str(args.queries)],capture_output=True,text=True);after=resource.getrusage(resource.RUSAGE_CHILDREN);r.check_returncode();vals={}
        for l in r.stdout.splitlines():
            if '=' in l:
                k,v=l.split('=',1);vals[k]=float(v) if '.' in v else int(v)
        vals.update(status='passed',elapsed_seconds=round(time.monotonic()-t,3),child_peak_rss_kib_high_water=after.ru_maxrss,child_cpu_user_seconds=round(after.ru_utime-before.ru_utime,4),child_cpu_system_seconds=round(after.ru_stime-before.ru_stime,4));report['results'].append(vals);print(json.dumps(vals),flush=True)
    pathlib.Path(args.output).write_text(json.dumps(report,indent=2)+'\n')
pathlib.Path(args.output).write_text(json.dumps(report,indent=2)+'\n')
