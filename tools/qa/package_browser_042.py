#!/usr/bin/env python3
"""Package the exact tested browser dist for 0.4.2, not a publication action."""
import argparse, hashlib, json, re, zipfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
FILES={'atomdb.wasm','atomdb-reactor.wasm','atomdb-pq-reactor.wasm','worker.mjs','client.mjs','offline-sw.js','index.html','storage-lock.mjs','session-worker.mjs','session.mjs','packed.mjs','LICENSE','NOTICE','third-party-licenses/DEPENDENCY-LICENSES.txt'}

def need(x,msg):
    if not x:raise ValueError(msg)
def sha(b):return hashlib.sha256(b).hexdigest()
def verify_runtime(raw):
    lines=raw.decode('utf-8').splitlines()
    need('PASS PQ-only offline reload with rotated owner' in lines,'offline PQ reload evidence missing')
    need('PASS actual owner rotation, old owner denied and new owner exact integrity' in lines,'owner rotation evidence missing')
    results=[json.loads(x[7:]) for x in lines if x.startswith('RESULT ')]
    need(len(results)==1,'expected one runtime result')
    r=results[0]
    need(set(r)=={'denials','bytes','records','magic','compression'} and r['denials']==6 and r['records']==2 and r['magic']=='ATOMENC3' and r['compression'] is True and isinstance(r['bytes'],int) and r['bytes']>0,'incorrect adaptive runtime result')
    return r

def package(dist,runtime,browser,commit,output):
    need(browser in {'chromium','firefox'} and re.fullmatch('[a-f0-9]{40}',commit),'unsupported browser/source')
    raw=runtime.read_bytes();verify_runtime(raw)
    files={}
    for p in sorted(dist.rglob('*')):
        need(not p.is_symlink(),'symlink in browser dist')
        if p.is_file():files[p.relative_to(dist).as_posix()]=p.read_bytes()
    need(FILES<=set(files),'browser module/license missing')
    need(all(files[n].startswith(b'\0asm') for n in ('atomdb.wasm','atomdb-reactor.wasm','atomdb-pq-reactor.wasm')),'invalid WASM module')
    need(files['LICENSE']==(ROOT/'LICENSE').read_bytes() and files['NOTICE']==(ROOT/'NOTICE').read_bytes(),'notice mismatch')
    need(not set(files)&{'PACKAGE.json','SHA256SUMS','BROWSER_RUNTIME.log','SOURCE-COMMIT.txt','README.md','TEST_REPORT.md'},'reserved browser metadata already present')
    for n in ('README.md','TEST_REPORT.md'):files[n]=(ROOT/'sdk/browser'/n).read_bytes()
    files['SOURCE-COMMIT.txt']=(commit+'\n').encode()
    files['BROWSER_RUNTIME.log']=raw
    files['PACKAGE.json']=(json.dumps({'project':'ATOM DB','version':'0.4.2','license':'Apache-2.0','commit':commit,'browser':browser,'pq_owner_capability':3,'pq_compression_capability':1,'scope':'offline OPFS WASM browser runtime; Chromium and Firefox verified independently; Safari/WebKit and physical mobile browsers unverified'},sort_keys=True,indent=2)+'\n').encode()
    files['SHA256SUMS']=''.join(f'{sha(v)}  {n}\n' for n,v in sorted(files.items())).encode()
    output.mkdir(parents=True,exist_ok=False)
    archive=output/f'atomdb-browser-pq-0.4.2-{browser}-{commit[:7]}.zip'
    with zipfile.ZipFile(archive,'x',compression=zipfile.ZIP_DEFLATED,compresslevel=6) as z:
        for n,b in sorted(files.items()):
            info=zipfile.ZipInfo(n,date_time=(2026,1,1,0,0,0));info.compress_type=zipfile.ZIP_DEFLATED;info.external_attr=0o100644<<16
            z.writestr(info,b)
    (output/(archive.name+'.sha256')).write_text(f'{sha(archive.read_bytes())}  {archive.name}\n')
    print('Packaged exact tested browser runtime',archive.name)
if __name__=='__main__':
    p=argparse.ArgumentParser()
    p.add_argument('--dist',type=Path,required=True);p.add_argument('--runtime',type=Path,required=True);p.add_argument('--browser',required=True);p.add_argument('--commit',required=True);p.add_argument('--output',type=Path,required=True)
    a=p.parse_args();package(a.dist,a.runtime,a.browser,a.commit,a.output)
