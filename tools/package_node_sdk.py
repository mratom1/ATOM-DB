#!/usr/bin/env python3
"""Create and test an offline, native platform-specific Node-API npm tarball."""
import argparse, gzip, hashlib, json, os, platform, re, shutil, subprocess, sys, tarfile, tempfile, urllib.request
from pathlib import Path
from package_embedded_sdk import add_licenses
from product_version import product_version
ROOT = Path(__file__).resolve().parents[1]
NODE_VERSION = '24.24.0'
PRODUCT_VERSION = product_version()

def checked(*args, cwd=None, env=None, capture=False):
    try:
        return subprocess.run([str(x) for x in args], cwd=cwd, env=env, check=True, text=True, encoding='utf-8', errors='replace', capture_output=capture)
    except subprocess.CalledProcessError as e:
        for name,data in [('stdout',e.stdout),('stderr',e.stderr)]:
            if not data: continue
            # Never echo URLs with userinfo or authorization/token-bearing lines.
            safe=[]
            for line in data.splitlines():
                if re.search(r'(?i)(auth[_-]?token|authorization|npm_token|node_auth_token|password|_auth\s*[=:]|bearer\s)',line):
                    safe.append('[redacted sensitive diagnostic line]')
                else: safe.append(re.sub(r'(https?://)[^/\s@]+@',r'\1[redacted]@',line))
            print(f'{name} from failed subprocess:\n'+'\n'.join(safe),file=sys.stderr,flush=True)
        raise

def reject_casefold_collisions(names):
    seen={}
    for name in names:
        parts=name.split('/')
        for i in range(1,len(parts)+1):
            prefix='/'.join(parts[:i]); folded=prefix.casefold()
            prior=seen.setdefault(folded,prefix)
            if prior!=prefix: raise ValueError(f'case-insensitive package path collision: {prior} vs {prefix}')

def verify_generated_package(stage, archive):
    """Verify staged and archived bytes before any npm install can change them."""
    original=stage/'package.json'; canonical=stage/'PACKAGED-MANIFEST.json'
    if original.read_bytes()!=canonical.read_bytes(): raise ValueError('canonical npm manifest differs from original staged manifest')
    manifest=stage/'CHECKSUMS.sha256'; expected={}
    for line in manifest.read_text().splitlines():
        digest,name=line.split('  ',1)
        if name in expected or len(digest)!=64: raise ValueError('invalid checksum inventory')
        expected[name]=digest
    content={f.relative_to(stage).as_posix():f for f in stage.rglob('*') if f.is_file()}
    reject_casefold_collisions(content)
    if set(expected)!=set(content)-{'CHECKSUMS.sha256'}: raise ValueError('staged checksum inventory mismatch')
    for name,digest in expected.items():
        if sha(content[name])!=digest: raise ValueError(f'staged checksum mismatch: {name}')
    expected['CHECKSUMS.sha256']=sha(manifest)
    with tarfile.open(archive,'r:gz') as t:
        seen=set()
        for m in t:
            if not m.isfile() or not m.name.startswith('package/'): raise ValueError(f'unexpected archive member: {m.name}')
            name=m.name.removeprefix('package/')
            if name in seen or name not in expected: raise ValueError(f'unexpected/duplicate archive member: {m.name}')
            seen.add(name)
            with t.extractfile(m) as f: digest=hashlib.file_digest(f,'sha256').hexdigest()
            if digest!=expected[name]: raise ValueError(f'archived checksum mismatch: {name}')
        if seen!=set(expected): raise ValueError('archive inventory mismatch')
    return sha(archive),sha(manifest),sha(canonical)

def prepare_trust(stage,archive,work):
    proof=verify_generated_package(stage,archive)
    inventory=work/'trusted-checksums.sha256'; shutil.copyfile(stage/'CHECKSUMS.sha256',inventory)
    if sha(inventory)!=proof[1]: raise ValueError('trusted inventory copy failed')
    return proof,inventory

def verify_after_install(stage,archive,installed_archive,inventory,proof):
    if verify_generated_package(stage,archive)!=proof or sha(installed_archive)!=proof[0] or sha(inventory)!=proof[1]: raise ValueError('original staged/archive inventory changed during npm install')

def package_tarball(stage, dest):
    """npm-compatible deterministic gzip/tar; never rely on npm packlist or global config."""
    reject_casefold_collisions(f.relative_to(stage).as_posix() for f in stage.rglob('*'))
    with dest.open('xb') as raw, gzip.GzipFile(filename='',mode='wb',fileobj=raw,mtime=0) as gz, tarfile.open(fileobj=gz,mode='w',format=tarfile.PAX_FORMAT) as t:
        for f in sorted(stage.rglob('*'),key=lambda x:x.relative_to(stage).as_posix()):
            if f.is_symlink(): raise ValueError(f'unsafe staged symlink: {f}')
            if f.is_dir(): continue
            if not f.is_file(): raise ValueError(f'unsafe staged file: {f}')
            name='package/'+f.relative_to(stage).as_posix()
            i=tarfile.TarInfo(name);i.size=f.stat().st_size;i.mode=0o644;i.mtime=0;i.uid=0;i.gid=0
            with f.open('rb') as content: t.addfile(i,content)

def npm_command():
    node=Path(checked('node','-p','process.execPath',capture=True).stdout.strip())
    paths=[node.parent/'node_modules/npm/bin/npm-cli.js',node.parent.parent/'lib/node_modules/npm/bin/npm-cli.js']
    npm=shutil.which('npm') or shutil.which('npm.cmd')
    if npm: paths.append(Path(npm).resolve())
    for path in paths:
        if path.name=='npm-cli.js' and path.is_file(): return [str(node),str(path)]
    raise FileNotFoundError('npm-cli.js missing from installed Node distribution')

def npm_environment(work):
    env={k:v for k,v in os.environ.items() if k.lower() not in ('atomdb_node_addon','node_path','node_auth_token','npm_token') and not k.lower().startswith('npm_config_')}
    user=work/'npmrc'; global_=work/'npm-globalrc'; user.touch(); global_.touch()
    env.update(npm_config_cache=str(work/'npm-cache'),npm_config_offline='true',npm_config_audit='false',npm_config_fund='false',npm_config_userconfig=str(user),npm_config_globalconfig=str(global_))
    return env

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
            (stage/name).write_bytes((ROOT/'sdk/node'/name).read_bytes().replace(b'\r\n',b'\n'))
        add_licenses(stage,'cargo','pq-identity')
        package=json.loads((stage/'package.json').read_text())
        if package.get('name')!='@mratom/atomdb' or package.get('version')!=PRODUCT_VERSION: raise ValueError('registry SDK version mismatch')
        package.update({'os':[system],'cpu':[arch],'files':['index.js','index.d.ts','README.md','LICENSE','NOTICE','native','third-party-licenses','ATOMDB-PACKAGE.json','PACKAGED-MANIFEST.json','CHECKSUMS.sha256'],'scripts':{},'private':True})
        (stage/'package.json').write_text(json.dumps(package,indent=2)+'\n',encoding='utf-8',newline='\n')
        shutil.copyfile(stage/'package.json',stage/'PACKAGED-MANIFEST.json')
        (stage/'ATOMDB-PACKAGE.json').write_text(json.dumps({'commit':a.commit,'version':PRODUCT_VERSION,'node':node_version,'napi':8,'os':system,'arch':arch,'scope':'embedded only; synchronous native C ABI; no remote TLS, no license key, no online account required'},indent=2)+'\n',encoding='utf-8',newline='\n')
        files=sorted(f for f in stage.rglob('*') if f.is_file())
        (stage/'CHECKSUMS.sha256').write_text(''.join(f'{sha(f)}  {f.relative_to(stage).as_posix()}\n' for f in files),encoding='utf-8',newline='\n')
        npm=npm_command(); env=npm_environment(work)
        pack=work/f'mratom-atomdb-{PRODUCT_VERSION}.tgz'; package_tarball(stage,pack)
        proof,inventory=prepare_trust(stage,pack,work)
        result=out/f'atomdb-embedded-{PRODUCT_VERSION}-{system}-{arch}-{a.commit[:7]}.tgz'
        consumer=work/'consumer'; consumer.mkdir()
        shutil.copy2(pack,consumer/'atomdb-local.tgz')
        (consumer/'package.json').write_text(json.dumps({'name':'atomdb-qa-consumer','version':'1.0.0','private':True,'dependencies':{'@mratom/atomdb':'file:./atomdb-local.tgz'}})+'\n',encoding='utf-8',newline='\n')
        installed=checked(*npm,'install','--offline','--ignore-scripts','--no-audit','--no-fund',cwd=consumer,env=env,capture=True)
        print(installed.stdout,end='')
        shutil.copy2(ROOT/'sdk/node/consumer-test.js',consumer/'consumer-test.js')
        shutil.copy2(ROOT/'sdk/node/pq-native-test.js',consumer/'pq-native-test.js')
        shutil.copy2(ROOT/'sdk/node/adaptive-pq-smoke.cjs',consumer/'adaptive-pq-smoke.cjs')
        test=checked('node','consumer-test.js',inventory,proof[2],cwd=consumer,env=env,capture=True)
        pq_test=checked('node','pq-native-test.js',cwd=consumer,env=env,capture=True)
        adaptive_test=checked('node','adaptive-pq-smoke.cjs',cwd=consumer,env=env,capture=True)
        verify_after_install(stage,pack,consumer/'atomdb-local.tgz',inventory,proof)
        print(test.stdout,end=''); (out/'PACKAGED_NODE_TEST_RESULT.txt').write_text(test.stdout+test.stderr+pq_test.stdout+pq_test.stderr+adaptive_test.stdout+adaptive_test.stderr,encoding='utf-8',newline='\n')
        if result.exists(): raise FileExistsError(result)
        shutil.copy2(pack,result)
        (out/(result.name+'.sha256')).write_text(f'{sha(result)}  {result.name}\n',encoding='utf-8',newline='\n')
        print('Verified installed Node package:',result)

if __name__=='__main__': main()
