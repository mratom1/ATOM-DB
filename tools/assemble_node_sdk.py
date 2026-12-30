#!/usr/bin/env python3
"""Assemble six separately verified native npm tarballs. Never publishes."""
import argparse, hashlib, json, os, shutil, subprocess, tarfile, tempfile
from pathlib import Path, PurePosixPath
from package_node_sdk import package_tarball, checked, npm_command, npm_environment, reject_casefold_collisions, prepare_trust, verify_after_install
ROOT=Path(__file__).resolve().parents[1]
from product_version import product_version
PRODUCT_VERSION=product_version()
SYSTEMS=('darwin','linux','win32'); ARCHES=('arm64','x64')
EXPECTED={(os_,cpu) for os_ in SYSTEMS for cpu in ARCHES}
SHARED=('index.js','index.d.ts','README.md','LICENSE','NOTICE')
LIB={'darwin':'libatomdb.dylib','linux':'libatomdb.so','win32':'atomdb.dll'}

def sha(path):
    with path.open('rb') as f: return hashlib.file_digest(f,'sha256').hexdigest()

def files(root): return {f.relative_to(root).as_posix():f for f in root.rglob('*') if f.is_file()}

def verify_tarball(tgz,dest,commit):
    side=Path(str(tgz)+'.sha256')
    pinned_digest,name=side.read_text().strip().split(None,1)
    archive_digest=sha(tgz)
    if name!=tgz.name or pinned_digest!=archive_digest: raise ValueError(f'archive checksum mismatch: {tgz}')
    with tarfile.open(tgz,'r:gz') as t:
        members=t.getmembers(); names=set()
        for m in members:
            p=PurePosixPath(m.name)
            if p.is_absolute() or '..' in p.parts or '\\' in m.name or not p.parts or p.parts[0]!='package' or not(m.isfile() or m.isdir()) or m.name in names:
                raise ValueError(f'unsafe/duplicate tar member: {m.name}')
            names.add(m.name)
        reject_casefold_collisions(names)
        t.extractall(dest,members=members,filter='data')
    pkg=dest/'package'; contents=files(pkg)
    expected={}
    for line in (pkg/'CHECKSUMS.sha256').read_text().splitlines():
        digest,path=line.split('  ',1)
        p=PurePosixPath(path)
        if p.is_absolute() or '..' in p.parts or '\\' in path or path in expected or len(digest)!=64: raise ValueError(f'invalid checksum record: {line}')
        expected[path]=digest
    if set(expected)!=set(contents)-{'CHECKSUMS.sha256'}: raise ValueError('untracked or missing archive files')
    for path,digest in expected.items():
        if sha(contents[path])!=digest: raise ValueError(f'package file checksum mismatch: {path}')
    meta=json.loads((pkg/'ATOMDB-PACKAGE.json').read_text()); node=json.loads((pkg/'package.json').read_text())
    if (pkg/'package.json').read_bytes()!=(pkg/'PACKAGED-MANIFEST.json').read_bytes(): raise ValueError('canonical npm manifest differs from original')
    if node.get('name')!='@mratom/atomdb' or node.get('version')!=PRODUCT_VERSION or node.get('license')!='Apache-2.0' or node.get('private') is not True or node.get('scripts')!={} or node.get('dependencies') or node.get('optionalDependencies') or node.get('devDependencies'):
        raise ValueError('unexpected native package metadata')
    os_,cpu=meta.get('os'),meta.get('arch')
    if (os_,cpu) not in EXPECTED or node.get('os')!=[os_] or node.get('cpu')!=[cpu] or meta.get('commit')!=commit or meta.get('node')!='v24.24.0' or meta.get('napi')!=8 or meta.get('version')!=PRODUCT_VERSION or not meta.get('scope','').startswith('embedded only;'):
        raise ValueError('platform/source/API mismatch')
    native={f for f in contents if f.startswith('native/')}
    if native!={f'native/{os_}-{cpu}/atomdb.node',f'native/{os_}-{cpu}/{LIB[os_]}'}: raise ValueError('unexpected native binary layout')
    if set(contents)-set(SHARED)-{'package.json','ATOMDB-PACKAGE.json','PACKAGED-MANIFEST.json','CHECKSUMS.sha256'}-native-{f for f in contents if f.startswith('third-party-licenses/')}:
        raise ValueError('unexpected non-native package file')
    qa=tgz.parent/'PACKAGED_NODE_TEST_RESULT.txt'; report=qa.read_text()
    for marker in ('NODE SDK: real encrypted create','NODE SDK: offline npm consumer import and embedded-only remote gate passed','NODE PQ-ONLY: native atomic/rollback/generation, exact reopen, ML-KEM owner rotation and downgrade denial PASS','NODE SDK real adaptive PQ create, exact row, anchor reopen PASS'):
        if marker not in report: raise ValueError(f'missing native consumer verification for {tgz.name}')
    return (os_,cpu),pkg,node,meta,archive_digest

def assemble(packages,stage,commit,publishable):
    seen={}; nodes=[]; inventory=set(); artifact_hashes={}
    for tgz in packages:
        with tempfile.TemporaryDirectory(prefix='atomdb-verify-tar-') as tmp:
            platform,pkg,node,meta,_=verify_tarball(tgz,Path(tmp),commit)
            if platform in seen: raise ValueError(f'duplicate platform {platform}')
            seen[platform]=True; nodes.append(node); artifact_hashes['-'.join(platform)]=sha(tgz)
            for rel,f in files(pkg).items():
                if rel in ('package.json','ATOMDB-PACKAGE.json','PACKAGED-MANIFEST.json','CHECKSUMS.sha256'): continue
                if rel=='third-party-licenses/DEPENDENCY-LICENSES.txt': inventory.update(f.read_text().splitlines()); continue
                dest=stage/rel; dest.parent.mkdir(parents=True,exist_ok=True)
                if dest.exists():
                    if sha(dest)!=sha(f):
                        text_file=rel in SHARED or rel.startswith('third-party-licenses/')
                        if not text_file or dest.read_bytes().replace(b"\r\n",b"\n")!=f.read_bytes().replace(b"\r\n",b"\n"):
                            raise ValueError(f'conflicting shared/notice file: {rel}')
                else: shutil.copy2(f,dest)
    if set(seen)!=EXPECTED: raise ValueError(f'missing native platforms: {sorted(EXPECTED-set(seen))}')
    normalized=[{k:v for k,v in node.items() if k not in ('os','cpu')} for node in nodes]
    if any(node!=normalized[0] for node in normalized): raise ValueError('inconsistent package definitions')
    manifest=normalized[0]; manifest.update({'os':list(SYSTEMS),'cpu':list(ARCHES),'private':not publishable})
    if publishable: manifest['publishConfig']={'access':'public'}
    else: manifest.pop('publishConfig',None)
    (stage/'package.json').write_text(json.dumps(manifest,indent=2)+'\n',encoding='utf-8',newline='\n')
    shutil.copyfile(stage/'package.json',stage/'PACKAGED-MANIFEST.json')
    (stage/'ATOMDB-PACKAGE.json').write_text(json.dumps({'commit':commit,'version':PRODUCT_VERSION,'node':'v24.24.0','napi':8,'platforms':['-'.join(x) for x in sorted(EXPECTED)],'scope':'embedded only; no remote capability','source_tarball_sha256':artifact_hashes,'publication_metadata_enabled':publishable},indent=2)+'\n',encoding='utf-8',newline='\n')
    (stage/'third-party-licenses/DEPENDENCY-LICENSES.txt').write_text('\n'.join(sorted(inventory))+'\n',encoding='utf-8',newline='\n')
    (stage/'CHECKSUMS.sha256').write_text(''.join(f'{sha(f)}  {rel}\n' for rel,f in sorted(files(stage).items())),encoding='utf-8',newline='\n')

def main():
    p=argparse.ArgumentParser(); p.add_argument('--artifacts',type=Path,required=True); p.add_argument('--output',type=Path,required=True); p.add_argument('--commit',required=True); p.add_argument('--publishable',action='store_true',help='only prepare npm public metadata; does not publish'); a=p.parse_args()
    if len(a.commit)!=40 or any(c not in '0123456789abcdef' for c in a.commit): raise ValueError('exact source SHA required')
    packages=sorted(a.artifacts.resolve().rglob('*.tgz')); out=a.output.resolve(); out.mkdir(parents=True,exist_ok=True)
    if len(packages)!=6: raise ValueError('exactly six native packages required')
    with tempfile.TemporaryDirectory(prefix='atomdb-node-universal-') as tmp:
        work=Path(tmp); stage=work/'package'; stage.mkdir(); assemble(packages,stage,a.commit,a.publishable)
        npm=npm_command();env=npm_environment(work)
        pack=work/f'mratom-atomdb-{PRODUCT_VERSION}.tgz'; package_tarball(stage,pack)
        proof,inventory=prepare_trust(stage,pack,work)
        consumer=work/'consumer';consumer.mkdir()
        shutil.copy2(pack,consumer/'atomdb-local.tgz')
        (consumer/'package.json').write_text(json.dumps({'name':'atomdb-universal-consumer','version':'1.0.0','private':True,'dependencies':{'@mratom/atomdb':'file:./atomdb-local.tgz'}})+'\n',encoding='utf-8',newline='\n')
        checked(*npm,'install','--offline','--ignore-scripts','--no-audit','--no-fund',cwd=consumer,env=env,capture=True)
        shutil.copy2(ROOT/'sdk/node/consumer-test.js',consumer/'consumer-test.js')
        shutil.copy2(ROOT/'sdk/node/pq-native-test.js',consumer/'pq-native-test.js')
        shutil.copy2(ROOT/'sdk/node/adaptive-pq-smoke.cjs',consumer/'adaptive-pq-smoke.cjs')
        qa=checked('node','consumer-test.js',inventory,proof[2],cwd=consumer,env=env,capture=True)
        pq=checked('node','pq-native-test.js',cwd=consumer,env=env,capture=True)
        adaptive=checked('node','adaptive-pq-smoke.cjs',cwd=consumer,env=env,capture=True)
        verify_after_install(stage,pack,consumer/'atomdb-local.tgz',inventory,proof)
        (out/'PACKAGED_NODE_TEST_RESULT.txt').write_text(qa.stdout+qa.stderr+pq.stdout+pq.stderr+adaptive.stdout+adaptive.stderr,encoding='utf-8',newline='\n');print(qa.stdout+pq.stdout,end='')
        dest=out/f'atomdb-embedded-{PRODUCT_VERSION}-universal-{a.commit[:7]}.tgz'
        if dest.exists(): raise FileExistsError(dest)
        shutil.copy2(pack,dest); (out/(dest.name+'.sha256')).write_text(f'{sha(dest)}  {dest.name}\n',encoding='utf-8',newline='\n');print('Verified universal package:',dest)

if __name__=='__main__':main()
