#!/usr/bin/env python3
"""Verify six native wheels and runtime evidence before GitHub/PyPI distribution."""
import argparse, base64, csv, hashlib, io, json, os, re, shutil, subprocess, tempfile, zipfile
from email.parser import BytesParser
from pathlib import Path, PurePosixPath

from verified_ci_artifact import fetch_artifact_zip
ROOT=Path(__file__).resolve().parents[1]
REPO='mratom1/ATOM-DB'
TAG='sdk-0.4.0-licensed-20261227'
RELEASE_ID=499718375
TARGETS={'manylinux_2_28_x86_64','manylinux_2_28_aarch64','macosx_13_0_x86_64','macosx_13_0_arm64','win_amd64','win_arm64'}
def need(ok,msg):
    if not ok: raise ValueError(msg)
def sha(data): return hashlib.sha256(data).hexdigest()
def gh(*args):
    p=subprocess.run(['gh',*map(str,args)],check=True,text=True,capture_output=True)
    return p.stdout
def api(path): return json.loads(gh('api',f'repos/{REPO}/{path}'))
def name_ok(n):
    p=PurePosixPath(n)
    return bool(p.parts) and not p.is_absolute() and '..' not in p.parts and '\\' not in n
def same_text(a,b):return a.replace(b'\r\n',b'\n')==b.replace(b'\r\n',b'\n')
def verify_wheel(wheel,entry,source,version='0.4.0'):
    need(wheel.name==entry['filename']==f"atomdb_sdk-{version}-py3-none-{entry['platform']}.whl" and sha(wheel.read_bytes())==entry['sha256'],'pinned wheel name/hash mismatch')
    with zipfile.ZipFile(wheel) as z:
        need(z.testzip() is None and len(z.namelist())==len(set(z.namelist())),'invalid wheel zip')
        need(all(name_ok(n) for n in z.namelist()),'unsafe archive path')
        names={i.filename for i in z.infolist() if not i.is_dir()}
        dist=f'atomdb_sdk-{version}.dist-info/'
        m=BytesParser().parsebytes(z.read(dist+'METADATA')); b=json.loads(z.read('atomdb_native/BUILD.json'))
        need(m['Name']=='atomdb-sdk' and m['Version']==version and m['License-Expression']=='Apache-2.0','wheel metadata mismatch')
        need(b['commit']==source and b['abi']==1 and b.get('version')==version and b['scope']=='embedded native preview','native build identity mismatch')
        if version in {'0.4.1','0.4.2'}:need(b.get('pq_owner_capability')==3,'current mandatory PQ capability evidence missing')
        if version=='0.4.2':need(b.get('pq_compression_capability')==1,'adaptive PQ capability evidence missing')
        need(f'Tag: py3-none-{entry["platform"]}' in z.read(dist+'WHEEL').decode().splitlines(),'wheel platform tag mismatch')
        need(same_text(z.read(dist+'licenses/LICENSE'),(ROOT/'LICENSE').read_bytes()) and same_text(z.read(dist+'licenses/NOTICE'),(ROOT/'NOTICE').read_bytes()),'project license/notice mismatch')
        need(any(n.endswith('DEPENDENCY-LICENSES.txt') for n in names),'dependency inventory missing')
        rows=list(csv.reader(io.StringIO(z.read(dist+'RECORD').decode())))
        need(len(rows)==len(names) and {x[0] for x in rows}==names,'wheel RECORD does not cover all files')
        for n,h,size in rows:
            if n==dist+'RECORD':need(h==size=='','invalid RECORD self row');continue
            raw=z.read(n);expected='sha256='+base64.urlsafe_b64encode(hashlib.sha256(raw).digest()).rstrip(b'=').decode()
            need(h==expected and int(size)==len(raw),'wheel RECORD mismatch '+n)
    return len(names)
def artifact(manifest,entry,d,local):
    if local:
        local_zip=local/f'atomdb-wheel-{entry["artifact_id"]}.zip'
        if manifest['version'] in {'0.4.1','0.4.2'}:need(sha(local_zip.read_bytes())==entry['outer_sha256'],'local raw artifact hash mismatch')
        with zipfile.ZipFile(local_zip) as z:
            need(z.testzip() is None and all(name_ok(n) for n in z.namelist()),'unsafe local artifact')
            z.extractall(d)
    else:
        run=api(f'actions/runs/{manifest["run"]}')
        need(run['head_sha']==manifest['source'] and run['head_branch']=='main' and run['event']=='push','CI source mismatch')
        jobs=api(f'actions/runs/{manifest["run"]}/jobs?per_page=100&filter=latest')['jobs']
        job=[j for j in jobs if j['name']==entry['job']]
        need(len(job)==1 and job[0]['conclusion']=='success','wheel CI job not successful')
        art=api(f'actions/runs/{manifest["run"]}/artifacts?per_page=100')['artifacts']
        items=[x for x in art if x['name']==entry['artifact'] and x['id']==entry['artifact_id'] and not x['expired']]
        need(len(items)==1,'CI artifact missing')
        if manifest['version'] in {'0.4.1','0.4.2'}:
            need(re.fullmatch('[0-9a-f]{64}',entry.get('outer_sha256','')) and items[0].get('digest')=='sha256:'+entry['outer_sha256'],'raw wheel CI artifact digest mismatch')
            fetch_artifact_zip(REPO,entry['artifact_id'],entry['outer_sha256'],d)
        else:
            gh('run','download',manifest['run'],'--repo',REPO,'--name',entry['artifact'],'--dir',d)
    runtime=(d/'runtime.txt').read_text()
    need(runtime.startswith('ACTUAL_INSTALLED_WHEEL_ENCRYPTED_CRUD_PASS '),'real installed-wheel runtime marker absent')
    if manifest['version'] in {'0.4.1','0.4.2'}:need('ACTUAL_INSTALLED_WHEEL_PQ_ONLY_ATOMIC_ROTATION_PASS' in runtime,'current installed-wheel PQ runtime marker absent')
    if manifest['version']=='0.4.2':need('ACTUAL_INSTALLED_WHEEL_ADAPTIVE_PQ_COMPRESSION_PASS' in runtime,'adaptive PQ wheel runtime marker absent')
    need({x.name for x in d.iterdir()}=={'runtime.txt',entry['filename']},'unexpected artifact members')
def prepare(manifest,output,local=None):
    need(manifest['name']=='atomdb-sdk' and manifest['version'] in {'0.4.0','0.4.1','0.4.2'} and re.fullmatch('[a-f0-9]{40}',manifest['source']),'unexpected release identity')
    need(len(manifest['wheels'])==6 and {e['platform'] for e in manifest['wheels']}==TARGETS,'all six wheel platforms required')
    output.mkdir(parents=True,exist_ok=False)
    dist=output/'dist';dist.mkdir()
    with tempfile.TemporaryDirectory(prefix='atomdb-python-dist-') as work:
        for e in manifest['wheels']:
            d=Path(work)/e['platform'];d.mkdir()
            artifact(manifest,e,d,local)
            w=d/e['filename'];n=verify_wheel(w,e,manifest['source'],manifest['version'])
            shutil.copy2(w,dist/w.name);print(e['platform'],'RECORD/checksum verified',n)
    (output/'PYTHON-SHA256SUMS').write_text(''.join(f"{e['sha256']}  {e['filename']}\n" for e in sorted(manifest['wheels'],key=lambda e:e['filename'])))
    (output/'PYTHON-PACKAGE-MANIFEST.json').write_text(json.dumps(manifest,indent=2)+'\n')
def append_assets(out):
    need(json.loads((out/'PYTHON-PACKAGE-MANIFEST.json').read_text())['version']=='0.4.0','old licensed GitHub release must not receive newer registry wheels')
    need(os.environ.get('GITHUB_REPOSITORY')==REPO and os.environ.get('GITHUB_REF')=='refs/heads/main','not approved main workflow')
    r=api(f'releases/{RELEASE_ID}')
    need(r['tag_name']==TAG and not r['draft'],'release mismatch')
    files=list((out/'dist').glob('*.whl'))+[out/'PYTHON-SHA256SUMS',out/'PYTHON-PACKAGE-MANIFEST.json']
    for f in files:
        now=api(f'releases/{RELEASE_ID}/assets?per_page=100')
        a=[x for x in now if x['name']==f.name]
        if a:
            need(len(a)==1 and a[0]['digest']=='sha256:'+sha(f.read_bytes()),'conflicting release asset; refusing overwrite')
        else:gh('release','upload',TAG,f,'--repo',REPO)
    # Actual readback for every newly added asset, preserving current native assets.
    with tempfile.TemporaryDirectory(prefix='atomdb-python-release-readback-') as d:
        for f in files:
            gh('release','download',TAG,'--repo',REPO,'--dir',d,'--pattern',f.name)
            need(sha((Path(d)/f.name).read_bytes())==sha(f.read_bytes()),'release readback mismatch')
    print('Python wheels added to existing licensed release; readback verified')
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('manifest',type=Path);p.add_argument('--output',type=Path,required=True);p.add_argument('--local-artifacts',type=Path);p.add_argument('--append-release',action='store_true');p.add_argument('--approval',type=Path)
    a=p.parse_args();m=json.loads(a.manifest.read_text())
    if a.approval:
        approved=json.loads(a.approval.read_text())
        need(approved=={'project':'atomdb-sdk','version':m['version'],'manifest_sha256':sha(a.manifest.read_bytes()),'publish':True},'explicit pinned publishing approval missing')
    if a.append_release:need(not a.local_artifacts,'local QA not allowed for publishing')
    prepare(m,a.output,a.local_artifacts)
    if a.append_release:append_assets(a.output)
