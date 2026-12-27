#!/usr/bin/env python3
"""Create and test an offline, native platform-specific Node-API npm tarball."""
import argparse, hashlib, json, os, platform, shutil, subprocess, tarfile, tempfile, urllib.request
from pathlib import Path
from package_embedded_sdk import add_licenses
ROOT = Path(__file__).resolve().parents[1]
NODE_VERSION = '22.16.0'

def checked(*args, cwd=None, env=None, capture=False):
    return subprocess.run([str(x) for x in args], cwd=cwd, env=env, check=True, text=True, capture_output=capture)

def sha(path):
    with path.open('rb') as f: return hashlib.file_digest(f,'sha256').hexdigest()

def sdk_download(work, is_win, arch):
    base = f'https://nodejs.org/dist/v{NODE_VERSION}/'
    def fetch(rel):
        dest = work / Path(rel).name
        with urllib.request.urlopen(base+rel,timeout=60) as r, dest.open('wb') as w:
            shutil.copyfileobj(r,w)
        return dest
    checksums = {name: digest for digest,name in (line.split(maxsplit=1) for line in fetch('SHASUMS256.txt').read_text().splitlines() if line.strip())}
    def verified(rel):
        file = fetch(rel)
        if sha(file) != checksums[rel]: raise ValueError(f'official Node SDK checksum mismatch: {rel}')
        return file
    headers = verified(f'node-v{NODE_VERSION}-headers.tar.gz')
    with tarfile.open(headers) as t: t.extractall(work,filter='data')
    inc = work / f'node-v{NODE_VERSION}' / 'include/node'
    if not (inc/'node_api.h').is_file(): raise ValueError('Node API headers absent')
    node_lib = verified(f'win-{arch}/node.lib') if is_win else None
    return inc, node_lib

def main():
    p=argparse.ArgumentParser(); p.add_argument('--target-dir',type=Path,required=True); p.add_argument('--output',type=Path,required=True); p.add_argument('--commit',required=True); a=p.parse_args()
    if len(a.commit)!=40 or any(c not in '0123456789abcdef' for c in a.commit): raise ValueError('exact source SHA required')
    target=a.target_dir.resolve(); out=a.output.resolve(); out.mkdir(parents=True,exist_ok=True)
    node_info=json.loads(checked('node','-p','JSON.stringify({version:process.version,platform:process.platform,arch:process.arch,napi:process.versions.napi})',capture=True).stdout)
    system=node_info['platform']; arch=node_info['arch']; node_version=node_info['version']
    if node_version!='v'+NODE_VERSION or int(node_info['napi'])<8: raise ValueError(f'pinned Node v{NODE_VERSION} with N-API >=8 required')
    if system not in ('linux','darwin','win32') or arch not in ('x64','arm64'): raise ValueError('unsupported platform')
    host=platform.machine().lower(); assert arch==('arm64' if host in ('aarch64','arm64') else 'x64'), 'Python and Node architectures differ'
    with tempfile.TemporaryDirectory(prefix='atomdb-node-package-') as temp:
        work=Path(temp); stage=work/'package'; stage.mkdir(); native=stage/'native'/f'{system}-{arch}'; native.mkdir(parents=True)
        inc,node_lib=sdk_download(work,system=='win32',arch)
        libname={'win32':'atomdb.dll','linux':'libatomdb.so','darwin':'libatomdb.dylib'}[system]
        shutil.copy2(target/libname,native/libname)
        src=ROOT/'sdk/node/addon.cc'; addon=native/'atomdb.node'
        if system=='win32':
            checked('cl','/nologo','/LD','/TP','/EHsc','/std:c++17','/O2','/DNAPI_VERSION=8',f'/I{inc}',src,f'/Fo{work / "addon.obj"}', '/link',node_lib,target/'atomdb.dll.lib',f'/OUT:{addon}',f'/IMPLIB:{work / "addon.lib"}',cwd=work)
        elif system=='darwin':
            checked('install_name_tool','-id','@rpath/libatomdb.dylib',native/libname)
            checked('c++','-std=c++17','-O2','-DNAPI_VERSION=8','-bundle','-undefined','dynamic_lookup',f'-I{inc}',src,native/libname,'-Wl,-rpath,@loader_path','-o',addon)
            checked('codesign','--force','--sign','-',native/libname); checked('codesign','--force','--sign','-',addon)
            deps=checked('otool','-L',addon,capture=True).stdout; assert '@rpath/libatomdb.dylib' in deps
        else:
            checked('c++','-std=c++17','-O2','-DNAPI_VERSION=8','-shared','-fPIC',f'-I{inc}',src,f'-L{native}','-latomdb','-Wl,-rpath,$ORIGIN','-o',addon)
        for name in ('index.js','index.d.ts','README.md','LICENSE','NOTICE','package.json'):
            shutil.copy2(ROOT/'sdk/node'/name,stage/name)
        add_licenses(stage,'cargo')
        package=json.loads((stage/'package.json').read_text())
        package.update({'os':[system],'cpu':[arch],'files':['index.js','index.d.ts','README.md','LICENSE','NOTICE','native','third-party-licenses','PACKAGE.json','CHECKSUMS.sha256'],'scripts':{},'private':True})
        (stage/'package.json').write_text(json.dumps(package,indent=2)+'\n',encoding='utf-8')
        (stage/'PACKAGE.json').write_text(json.dumps({'commit':a.commit,'version':'0.4.0','node':node_version,'napi':8,'os':system,'arch':arch,'scope':'embedded only; synchronous native C ABI; no remote TLS, no license key, no online account required'},indent=2)+'\n',encoding='utf-8')
        files=sorted(f for f in stage.rglob('*') if f.is_file())
        (stage/'CHECKSUMS.sha256').write_text(''.join(f'{sha(f)}  {f.relative_to(stage).as_posix()}\n' for f in files),encoding='utf-8')
        npm = shutil.which('npm.cmd' if system=='win32' else 'npm'); assert npm
        env=os.environ.copy(); env.pop('ATOMDB_NODE_ADDON',None); env.pop('NODE_PATH',None); env['npm_config_cache']=str(work/'npm-cache'); env['npm_config_offline']='true'; env['npm_config_audit']='false'; env['npm_config_fund']='false'
        packed=checked(npm,'pack','--ignore-scripts','--json',cwd=stage,env=env,capture=True)
        pack=stage/json.loads(packed.stdout)[0]['filename']; assert pack.is_file()
        result=out/f'atomdb-embedded-0.4.0-{system}-{arch}-{a.commit[:7]}.tgz'
        consumer=work/'consumer'; consumer.mkdir(); (consumer/'package.json').write_text('{"name":"atomdb-qa-consumer","version":"1.0.0","private":true}\n',encoding='utf-8')
        checked(npm,'install','--offline','--ignore-scripts','--no-audit','--no-fund',pack,cwd=consumer,env=env)
        shutil.copy2(ROOT/'sdk/node/consumer-test.js',consumer/'consumer-test.js')
        test=checked('node','consumer-test.js',cwd=consumer,env=env,capture=True)
        print(test.stdout,end=''); (out/'PACKAGED_NODE_TEST_RESULT.txt').write_text(test.stdout+test.stderr,encoding='utf-8')
        if result.exists(): raise FileExistsError(result)
        shutil.copy2(pack,result)
        (out/(result.name+'.sha256')).write_text(f'{sha(result)}  {result.name}\n',encoding='utf-8')
        print('Verified installed Node package:',result)

if __name__=='__main__': main()
