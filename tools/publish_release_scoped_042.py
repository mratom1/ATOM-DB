#!/usr/bin/env python3
"""Validate an exact-main 0.4.2 release matrix; dry preparation by default.
Never publishes without a SHA-pinned master approval and explicit --publish.
Historical releases are never changed or retired.
"""
import argparse, base64, hashlib, json, os, re, shutil, tempfile, tarfile, zipfile, subprocess
from pathlib import Path
from publish_verified_sdk_release import (
    ROOT, REPO, PLATFORMS, need, sha256, safe_name, same_notice, api, gh,
    run_artifact, validate_native_archive, check_android, verify_checksum_text)
from verified_ci_artifact import fetch_artifact_zip
from prepare_node_distribution import prepare as prepare_node
from prepare_python_distribution import prepare as prepare_python
from qa.package_browser_042 import verify_runtime
from release_website_metadata_scoped_042 import write_metadata
from studio_owner_provenance_042 import verify_provenance_token,verify_public_installer
from publish_release_042 import check_manifest as check_full_core_manifest
SCOPE='core-full_studio-windows-linux'
TARGET='616673bed3e6ddccce8f06436ee3148bffd41812'
RUNS={'core':52803102033,'desktop-arm':52803102172,'apple':52803102156,'android':52803102027,'npm':52803104718,'python':52803102228,'adaptive':52803102304,'pq-sdk':52803102378,'desktop-pq':52803102340,'pq-migration':52803102150,'postgres':52803102058,'cross-db':52803102029,'cow':52803102143}
SCOPE_FILES={
 'tools/publish_release_scoped_042.py','tools/release_website_metadata_scoped_042.py',
 'tools/require_release_scoped_042.py','tools/qa/test_release_scoped_042.py',
 'tools/studio_owner_provenance_042.py','tools/qa/test_studio_owner_provenance_042.py',
 '.github/workflows/publish-release-scoped-042.yml',
 '.github/workflows/publish-node-registry.yml','.github/workflows/publish-python-registry.yml',
 'release/RELEASE-0.4.2-SCOPED-PROCEDURE.md',
}
APPROVAL_FILES={'release/verified-release-0.4.2.json','release/release-approved-0.4.2.json','release/npm-packages-0.4.2.json','release/npm-publish-approved-0.4.2.json','release/python-packages-0.4.2.json','release/pypi-publish-approved-0.4.2.json','release/studio-release-0.4.2.json'}
VERSION='0.4.2'
TAG='sdk-0.4.2'
DIGEST=re.compile(r'[a-f0-9]{64}\Z')
SHA=re.compile(r'[a-f0-9]{40}\Z')
GATES={
 'core':'ATOM DB core',
 'desktop-arm':'ATOM DB ARM64 desktop SDK validation',
 'apple':'Apple native SDK validation',
 'android':'Android embedded SDK and emulator validation',
 'npm':'ATOM DB Node native package validation',
 'python':'Native Python wheel validation',
 'adaptive':'Adaptive PQ compression validation',
 'pq-sdk':'ATOM DB PQ owner SDK integration',
 'desktop-pq':'Native post-quantum desktop runtime',
 'pq-migration':'ATOM DB post-quantum and migration validation',
 'postgres':'ATOM DB PostgreSQL migration',
 'cross-db':'ATOM DB MySQL MariaDB MongoDB migration',
 'cow':'ATOM DB shared COW regression',
}
GATE_IDS={'core':468009182,'desktop-arm':470445643,'apple':468108098,'android':470445641,'npm':470504796,'python':470504799,'adaptive':474515068,'pq-sdk':473011669,'desktop-pq':470660199,'pq-migration':468927681,'postgres':470378583,'cross-db':470392971,'cow':473041595}
GATE_JOB_COUNTS={'core':3,'desktop-arm':2,'apple':3,'android':1,'npm':7,'python':6,'adaptive':6,'pq-sdk':1,'desktop-pq':3,'pq-migration':1,'postgres':1,'cross-db':1,'cow':1}
NATIVE_GATE={'windows-x64':'core','linux-x64':'core','macos-arm64':'apple',
             'windows-arm64':'desktop-arm','linux-arm64':'desktop-arm',
             'macos-x64':'apple','ios':'apple','android':'android'}
BROWSERS={'chromium','firefox'}
MAC_RELEASE_JOBS={'macos-arm64':'macos (macos-26, arm64)','macos-x64':'macos (macos-26-intel, x64)'}
MAC_REQUIRED_STEPS={'Release Mac architecture and staging identity','Release Mac full core assertions','Release Mac full optimized native tests','Release Mac adaptive PQ owner/CRUD/copy tests','Release Mac adaptive row/hostile codec tests','Release Mac required catalog compression marker tests','Release Mac metadata version verification','Build native embedded SDK with adaptive PQ','Package and test native macOS embedded SDK','Release Mac build native strict-PQ desktop runtime','Release Mac actual strict-PQ capability and checksums','Upload verified consolidated strict-PQ runtime'}
STUDIO_OS={'windows','linux','macos'}
def check_hash(value,what):
    need(isinstance(value,str) and DIGEST.fullmatch(value),f'missing pinned {what} SHA256')
def source_id(value):
    need(isinstance(value,str) and SHA.fullmatch(value),'exact lowercase source required')
def is_run(value):return type(value) is int and value>0
def pin(entry,target,run):
    need(entry.get('source')==target and entry.get('run')==run,'artifact not from exact approved main-source run')
    need(is_run(entry.get('artifact_id')) and isinstance(entry.get('job'),str) and entry['job'] and isinstance(entry.get('artifact'),str) and entry['artifact'],'pin actual artifact ID and exact CI job name')
    check_hash(entry.get('outer_sha256'),'outer artifact')
def load_json(path):return json.loads(path.read_text(encoding='utf-8'))
def check_manifest(m):
    need(m.get('scope')==SCOPE and m.get('studio_missing_os')==['macos'],'explicit supported scope required')
    source_id(m.get('tooling_commit'))
    need(m.get('target')==TARGET and m.get('validation_runs')==RUNS,'exact verified core source/runs required')
    check_full_core_manifest({k:v for k,v in m.items() if k not in {'scope','studio_missing_os','tooling_commit'}})
def verify_approval(mpath,approval):
    m=load_json(mpath);check_manifest(m)
    need(approval=={'project':'ATOM DB','version':VERSION,'manifest_sha256':sha256(mpath),'publish':True,'scope':SCOPE,'studio_missing_os':['macos'],'target':TARGET,'tooling_commit':m['tooling_commit']},'explicit exact scoped maintainer approval absent or changed')
def check_main_run(run_id,key,target):
    expected=GATES[key];r=api(f'actions/runs/{run_id}')
    need(r.get('id')==run_id and r.get('workflow_id')==GATE_IDS[key] and r.get('head_sha')==target and r.get('head_branch')=='main' and r.get('event')=='push' and r.get('name')==expected and r.get('status')=='completed' and r.get('conclusion')=='success',f'full exact main validation not successful: {expected}')
    jobs=api(f'actions/runs/{run_id}/jobs?per_page=100&filter=latest')['jobs']
    need(len(jobs)==GATE_JOB_COUNTS[key] and all(j.get('conclusion')=='success' for j in jobs),'required validation job cancelled, skipped, or missing: '+expected)
    if key in {'core','desktop-pq','adaptive'}:
        names={j['name'] for j in jobs}
        need('release-stage-guard' in names and not any('macos' in j['name'] for j in jobs),'not exact release-specific consolidated matrix')
        guard=next(j for j in jobs if j['name']=='release-stage-guard')
        need(any(x.get('name')=='Verify explicit release staging marker' and x.get('conclusion')=='success' for x in guard.get('steps',[])),'release staging guard did not actually execute')
    if key=='apple':
        need({j['name'] for j in jobs}==set(MAC_RELEASE_JOBS.values())|{'ios'},'unexpected Apple release matrix')
        for p,name in MAC_RELEASE_JOBS.items():
            j=next(x for x in jobs if x['name']==name)
            actual={s['name'] for s in j.get('steps',[]) if s.get('conclusion')=='success'}
            need(MAC_REQUIRED_STEPS<=actual,'consolidated Mac actual validation steps missing/skipped: '+p)

def tree_blobs(ref):
    commit=api(f'git/commits/{ref}')
    need(commit.get('sha')==ref,'unexpected commit identity')
    t=api(f"git/trees/{commit['tree']['sha']}?recursive=1")
    need(t.get('truncated') is False,'incomplete recursive Git tree')
    rows={}
    for x in t['tree']:
        if x['type']=='tree':continue
        need(x['path'] not in rows and x['type'] in {'blob','commit'},'ambiguous Git tree entry')
        rows[x['path']]=(x['mode'],x['type'],x['sha'])
    return rows
def changed_paths(a,b):
    return {k for k in set(a)|set(b) if a.get(k)!=b.get(k)}
def verify_tree_scope(a,b,c):
    need(changed_paths(a,b)==SCOPE_FILES,'release-only tool change set is not exact')
    need(changed_paths(b,c)<=APPROVAL_FILES,'main changed outside approved manifests')
    need(all(k not in a for k in SCOPE_FILES if not k.startswith('.github/workflows/publish-') or k.endswith('scoped-042.yml')),'scope files must be new')
    need(all(k not in b for k in APPROVAL_FILES),'approval file present in tooling commit')
    # Every other Git path/mode/object SHA is byte-identical, including all source,
    # lockfiles, build scripts, package builders, test and CI build workflow inputs.
    need(all(k in b for k in SCOPE_FILES),'scoped tooling files missing')
def verify_main(m):
    check_manifest(m);tool=m['tooling_commit']
    head=api('git/ref/heads/main')['object']['sha']
    need(os.environ.get('GITHUB_SHA')==head,'must execute reviewed current main SHA')
    for before,after in ((TARGET,tool),(tool,head)):
        if before!=after:
            d=api(f'compare/{before}...{after}')
            need(d.get('status')=='ahead' and d.get('merge_base_commit',{}).get('sha')==before,'non-descendant release tooling/main')
    verify_tree_scope(tree_blobs(TARGET),tree_blobs(tool),tree_blobs(head))
    for key in GATES:check_main_run(m['validation_runs'][key],key,TARGET)
def native_042(p,platform,target):
    license_bytes=(ROOT/'LICENSE').read_bytes();notice_bytes=(ROOT/'NOTICE').read_bytes()
    digest,files=validate_native_archive(p,platform,target,license_bytes,notice_bytes,VERSION)
    if p.suffix=='.zip':
        f=zipfile.ZipFile(p);read=f.read;names=[i.filename for i in f.infolist() if not i.is_dir()]
    else:
        f=tarfile.open(p,'r:gz');read=lambda n:f.extractfile(n).read();names=[m.name for m in f.getmembers() if m.isfile()]
    with f:
        root={Path(n).parts[0] for n in names}.pop()
        expected=(f'atomdb-{VERSION}-preview-ios-xcframework-{target[:7]}' if platform=='ios' else f'atomdb-{VERSION}-preview-embedded-{platform}-{target[:7]}')
        need(root==expected and p.name.startswith(expected+'.'),'native package filename/source mismatch')
        meta=json.loads(read(root+'/PACKAGE.json'))
        need(meta.get('pq_owner_capability')==3 and meta.get('pq_compression_capability')==1,'native adaptive capability metadata missing')
        report=read(root+('/SIMULATOR_TEST_RESULT.txt' if platform=='ios' else '/PACKAGED_TEST_RESULT.txt')).decode()
        if platform=='ios':
            need('Adaptive PQ C ABI exact row and anchored reopen passed' in report,'iOS adaptive runtime marker absent')
        else:
            need(f'ATOM DB {VERSION}' in report and 'PYTHON SDK real adaptive PQ create/read/anchor reopen PASS' in report,'native CLI/adaptive package test absent')
    return digest,files
def android_042(binary,log,run,target):
    digest=check_android(binary,log,run,(ROOT/'LICENSE').read_bytes(),(ROOT/'NOTICE').read_bytes(),VERSION,target)
    with zipfile.ZipFile(binary) as z:
        meta=json.loads(z.read('META-INF/atomdb/BUILD.json'))
        need(meta.get('version')==VERSION and meta.get('commit')==target and meta.get('abi')==1 and meta.get('platform')=='android' and meta.get('pq_owner_capability')==3 and meta.get('expected_pq_compression_capability')==1 and set(meta.get('abis',[]))=={'arm64-v8a','x86_64'},'Android adaptive/version/ABI metadata mismatch')
    need('PQ-only/atomic/owner-rotation/adaptive-compression=exact' in log.read_text(),'Android adaptive runtime missing')
    return digest
def inner_archive(d):
    files=[p for p in d.iterdir() if p.name.endswith(('.zip','.tar.gz'))]
    need(len(files)==1,'exactly one inner package required')
    p=files[0];need({q.name for q in d.iterdir()}=={p.name,p.name+'.sha256'},'unexpected artifact inventory')
    need((d/(p.name+'.sha256')).read_text().split()==[sha256(p),p.name],'inner artifact SHA mismatch')
    return p
def verify_browser(p,entry,target):
    need(p.name==f"atomdb-browser-pq-0.4.2-{entry['browser']}-{target[:7]}.zip",'browser filename/source mismatch')
    with zipfile.ZipFile(p) as z:
        names=[i.filename for i in z.infolist() if not i.is_dir()]
        need(len(names)==len(set(n.casefold() for n in names)) and z.testzip() is None,'duplicate/invalid browser archive')
        for n in names:safe_name(n)
        need(not any((i.external_attr>>16)&0o170000==0o120000 for i in z.infolist()),'browser symlink')
        meta=json.loads(z.read('PACKAGE.json'))
        need(meta.get('version')==VERSION and meta.get('commit')==target and meta.get('browser')==entry['browser'] and meta.get('pq_owner_capability')==3 and meta.get('pq_compression_capability')==1 and meta.get('license')=='Apache-2.0','browser identity missing')
        need(z.read('SOURCE-COMMIT.txt').decode().strip()==target,'browser source marker mismatch')
        need(same_notice(z.read('LICENSE'),(ROOT/'LICENSE').read_bytes()) and same_notice(z.read('NOTICE'),(ROOT/'NOTICE').read_bytes()) and bool(z.read('third-party-licenses/DEPENDENCY-LICENSES.txt')),'browser licenses missing')
        verify_runtime(z.read('BROWSER_RUNTIME.log'))
        hashes=verify_checksum_text(z.read('SHA256SUMS').decode(),z.read,set(names)-{'SHA256SUMS'})
        for n in ('atomdb.wasm','atomdb-reactor.wasm','atomdb-pq-reactor.wasm'):need(z.read(n).startswith(b'\0asm'),'missing valid WASM binary')
        return {n:h for n,h in hashes.items() if n not in {'PACKAGE.json','BROWSER_RUNTIME.log'}}
def engine_inputs(commit):
    source_id(commit)
    tree=api(f'git/commits/{commit}')['tree']['sha']
    t=api(f'git/trees/{tree}?recursive=1')
    need(t.get('truncated') is False,'native build input tree is incomplete')
    # All Rust crate source, dependency lock, public ABI, build scripts/config and
    # the actual CI native compile/package tooling. Compare exact git objects,
    # rather than treating a missing file or arbitrary packaging diff as harmless.
    exact={'Cargo.toml','Cargo.lock','build.rs','rust-toolchain','rust-toolchain.toml',
           'LICENSE','NOTICE',
           'tools/package_embedded_sdk.py','tools/product_version.py'}
    # Apple workflow can gain a simulator test trigger after the Studio artifact
    # was built. The source-native compile command must still match exactly.
    entries={x['path']:(x['mode'],x['sha']) for x in t['tree'] if x['type']=='blob' and
             (x['path'] in exact or x['path'].startswith(('src/','include/','.cargo/')))}
    need({'Cargo.toml','Cargo.lock','src/lib.rs','include/atomdb.h','tools/package_embedded_sdk.py'}<=set(entries),'native engine build inputs missing')
    # Exact native compile commands and compiler environment are preserved,
    # even though the scheduling matrix changes. Actual binary SHA is separately pinned.
    for workflow,command,env_lines in (
        ('ci.yml','cargo +1.90.0 build --release --locked --offline --features pq-identity,experimental-relational-lz4',
         ['CARGO_PROFILE_RELEASE_LTO: "false"','CARGO_PROFILE_RELEASE_CODEGEN_UNITS: "8"']),
        ('apple-abi-validation.yml','cargo build --release --locked --features pq-identity,experimental-relational-lz4',
         ["RUSTUP_TOOLCHAIN: '1.90.0'","CARGO_PROFILE_RELEASE_LTO: 'false'","CARGO_PROFILE_RELEASE_CODEGEN_UNITS: '8'"])):
        doc=api(f'contents/.github/workflows/{workflow}?ref={commit}')
        raw=base64.b64decode(doc['content']).decode()
        need(not re.search(r'(?m)^\s*(?:RUSTFLAGS|CARGO_ENCODED_RUSTFLAGS|RUSTC_WRAPPER|RUSTC|MACOSX_DEPLOYMENT_TARGET|CARGO_TARGET_[A-Z0-9_]+_RUSTFLAGS)\s*:',raw),'unexpected native compiler override')
        lines=[x.strip().removeprefix('- ') for x in raw.splitlines()]
        need(lines.count('run: '+command)==1 and all(x in lines for x in env_lines) and any('rustup toolchain install 1.90.0 --profile minimal' in x for x in lines),'native CI compile command/profile mismatch')
        entries['.github/workflows/'+workflow+':exact-native-compile-inputs']=('sha256',hashlib.sha256(('\n'.join([command]+env_lines+['rustup toolchain install 1.90.0 --profile minimal'])).encode()).hexdigest())
    return entries
def native_library_sha(archive):
    if archive.suffix=='.zip':
        f=zipfile.ZipFile(archive);read=f.read;names=[i.filename for i in f.infolist() if not i.is_dir()]
    else:
        f=tarfile.open(archive,'r:gz');read=lambda n:f.extractfile(n).read();names=[i.name for i in f.getmembers() if i.isfile()]
    with f:
        root={Path(n).parts[0] for n in names}.pop();meta=json.loads(read(root+'/PACKAGE.json'))
        lib=meta['native_library'];safe_name(lib);return hashlib.sha256(read(root+'/'+lib)).hexdigest()
def verify_studio_engine(proof,target,cache):
    src=proof['source'];source_id(src);source_id(target);check_hash(proof.get('library_sha256'),'Studio embedded native library');check_hash(proof.get('outer_sha256'),'Studio engine outer ZIP');check_hash(proof.get('sha256'),'Studio engine inner archive')
    need(proof.get('platform') in {'windows-x64','linux-x64','macos-x64','macos-arm64'},'unsupported Studio engine package')
    for ref in (src,target):
        if ref not in cache:cache[ref]=engine_inputs(ref)
    need(cache[src]==cache[target],'Studio engine build inputs differ from exact release')
    run=api(f"actions/runs/{proof['run']}")
    need(run.get('id')==proof['run'] and run.get('head_sha')==src and run.get('head_branch') in {'main','candidate/pq-compression-0.4.2'} and run.get('event')=='push' and run.get('workflow_id') in {GATE_IDS['core'],GATE_IDS['apple']},'Studio native engine CI provenance invalid')
    jobs=api(f"actions/runs/{proof['run']}/jobs?per_page=100&filter=latest")['jobs']
    eligible=[j for j in jobs if j.get('name')==proof['job'] and j.get('conclusion')=='success']
    need(len(eligible)==1,'Studio native engine package job did not pass')
    artifacts=api(f"actions/runs/{proof['run']}/artifacts?per_page=100")['artifacts']
    match=[x for x in artifacts if x['id']==proof['artifact_id'] and x['name']==proof['artifact'] and not x['expired'] and x.get('digest')=='sha256:'+proof['outer_sha256']]
    need(len(match)==1,'Studio native engine artifact missing or changed')
    with tempfile.TemporaryDirectory(prefix='atomdb-studio-engine-') as tmp:
        d=Path(tmp);fetch_artifact_zip(REPO,proof['artifact_id'],proof['outer_sha256'],d)
        p=inner_archive(d);digest,_=native_042(p,proof['platform'],src)
        need(digest==proof['sha256'] and native_library_sha(p)==proof['library_sha256'],'Studio embedded library digest mismatch')
def verify_studio(m,studio_path):
    need(sha256(studio_path)==m['studio_manifest_sha256'],'Studio approval manifest changed')
    s=load_json(studio_path)
    need(set(s)=={'version','target','platforms','scope','studio_missing_os'} and s['version']==VERSION and s['target']==m['target'] and s['scope']==SCOPE and s['studio_missing_os']==['macos'],'synchronized Studio manifest mismatch')
    need(len(s['platforms'])==2 and {x['os'] for x in s['platforms']}=={'windows','linux'},'exact approved Windows/Linux Studio releases required; macOS unavailable')
    cache={}
    for p in s['platforms']:
        need(is_run(p.get('release_id')) and p.get('tag')==f"studio-pro-{VERSION}-{p['os']}",'exact Studio release identity required')
        need(p.get('owner_verified') is True and isinstance(p.get('assets'),list) and bool(p['assets']),'owner verification and pinned Studio installers required')
        proofs=p.get('engine_proofs',[])
        platforms={'windows':{'windows-x64'},'linux':{'linux-x64'},'macos':{'macos-x64','macos-arm64'}}[p['os']]
        need(bool(proofs) and len(proofs)==len({x['platform'] for x in proofs}) and {x['platform'] for x in proofs}<=platforms,'missing Studio engine proofs')
        # Studio owner approval explicitly enumerates the built architectures;
        # it must have a CI artifact/library proof for every owner-verified build.
        need(set(p.get('architectures',[]))=={x['platform'] for x in proofs}==platforms,'Studio architecture proof missing')
        independent={}
        for proof in proofs:
            if proof.get('kind')=='owner-signed-studio-native-rebuild':
                v=verify_provenance_token(proof,m['target'])
                for ref in (v['engine_source'],m['target']):
                    if ref not in cache:cache[ref]=engine_inputs(ref)
                need(cache[v['engine_source']]==cache[m['target']],'Studio independent rebuild source inputs differ from exact release')
                independent[proof['platform']]=v
            else:verify_studio_engine(proof,m['target'],cache)
        r=api(f"releases/{p['release_id']}")
        need(r.get('id')==p['release_id'] and r.get('tag_name')==p['tag'] and not r.get('draft') and not r.get('prerelease'),'Studio release not stable/verified')
        actual={a['name']:a for a in r['assets']}
        names={a['filename'] for a in p['assets']}
        need(len(names)==len(p['assets']) and p.get('owner_signed_manifest') in names and len(names)>=2,'owner signed Studio manifest and installer assets required')
        installers=p.get('installers',[])
        need(len(installers)==len(proofs) and {a['platform'] for a in installers}==set(p['architectures']),'Studio installer matrix/proofs mismatch')
        for a in installers:
            need(set(a)=={'platform','filename','sha256','bytes'} and a['filename'] in names and a['filename']!=p['owner_signed_manifest'] and type(a['bytes']) is int and a['bytes']>0,'missing pinned Studio installer metadata')
            expected=next(x for x in p['assets'] if x['filename']==a['filename'])
            need(expected['sha256']==a['sha256'] and actual[a['filename']].get('size')==a['bytes'],'Studio installer metadata differs from actual public asset')

        with tempfile.TemporaryDirectory(prefix='atomdb-studio-readback-') as tmp:
            d=Path(tmp)
            for a in p['assets']:
                check_hash(a['sha256'],'Studio asset');name=a.get('filename');need(isinstance(name,str) and safe_name(name).name==name,'invalid Studio asset name')
                need(name in actual and actual[name].get('digest')=='sha256:'+a['sha256'] and actual[name].get('state')=='uploaded','Studio asset digest missing/conflicting')
                gh('release','download',p['tag'],'--repo',REPO,'--dir',d,'--pattern',name)
                need(sha256(d/name)==a['sha256'],'Studio public readback digest mismatch')
            for platform,v in independent.items():
                need(p['owner_signed_manifest']=='studio-pro-release.manifest','incorrect independent installed manifest asset')
                a=next(x for x in installers if x['platform']==platform)
                need(a['filename']==v['installer']['filename'] and a['sha256']==v['installer']['sha256'] and a['bytes']==v['installer']['bytes'],'Studio installer approval/provenance mismatch')
                verify_public_installer(v,r,d)
def verify_consolidated_desktop(entry,target,d):
    run_artifact(entry,d)
    arch=entry['platform'].split('-')[1]
    need({p.name for p in d.iterdir()}=={'libatomdb.dylib','atomdb','atomdb-server','LICENSE','NOTICE','BUILD.txt','SHA256SUMS'},'unexpected consolidated desktop PQ inventory')
    expected=f'version={VERSION}\ncommit={target}\nplatform=macos\narch={arch}\nfeatures=server-pq\nverified=ffi_abi_and_pq_capability\n'
    need((d/'BUILD.txt').read_text()==expected and sha256(d/'BUILD.txt')==entry['build_sha256'],'strict-PQ build metadata mismatch')
    verify_checksum_text((d/'SHA256SUMS').read_text(),lambda n:(d/n).read_bytes(),{p.name for p in d.iterdir()}-{'SHA256SUMS'})
    need(same_notice((d/'LICENSE').read_bytes(),(ROOT/'LICENSE').read_bytes()) and same_notice((d/'NOTICE').read_bytes(),(ROOT/'NOTICE').read_bytes()),'strict-PQ notice mismatch')
def prepare(mpath,approval_path,node_path,python_path,studio_path,output):
    m=load_json(mpath);check_manifest(m);verify_approval(mpath,load_json(approval_path));verify_main(m);verify_studio(m,studio_path)
    for p,key,gate in ((node_path,'node_manifest_sha256','npm'),(python_path,'python_manifest_sha256','python')):
        need(sha256(p)==m[key],'offline SDK manifest changed')
        v=load_json(p);need(v['source']==m['target'] and v['version']==VERSION and v['run']==m['validation_runs'][gate],'SDK distribution source/run mismatch')
    output.mkdir(parents=True,exist_ok=False);items=[]
    with tempfile.TemporaryDirectory(prefix='atomdb-042-stage-') as tmp:
        temp=Path(tmp)
        for e in m['macos_validation']:verify_consolidated_desktop(e,m['target'],temp/('strict-'+e['platform']))
        for n in m['native']:
            p=n['platform'];d=temp/p;run_artifact(n,d)
            if p=='android':
                aar=d/f'atomdb-android-{VERSION}.aar';log=temp/'android-runtime';run_artifact(n['runtime'],log)
                verify_checksum_text((d/'SHA256SUMS').read_text(),lambda k:(d/k).read_bytes(),{aar.name,'atomdb-android-smoke-qa.apk'})
                digest=android_042(aar,log/'runtime.log',n['run'],m['target']);binary=aar;verified_files=1;shutil.copy2(log/'runtime.log',output/'android-runtime.log')
            else:binary=inner_archive(d);digest,verified_files=native_042(binary,p,m['target'])
            need(digest==n['sha256'],'pinned native package inner digest mismatch');shutil.copy2(binary,output/binary.name)
            items.append({'platform':p,'filename':binary.name,'bytes':binary.stat().st_size,'sha256':digest,'source':m['target'],'run':n['run'],'artifact':n['artifact_id'],'artifact_id':n['artifact_id'],'outer_sha256':n['outer_sha256'],'verified_files':verified_files})
        browser_hashes={}
        for x in m['browser']:
            browser=x['browser'];d=temp/browser;run_artifact(x,d);binary=inner_archive(d);need(sha256(binary)==x['sha256'],'pinned browser inner digest mismatch')
            browser_hashes[browser]=verify_browser(binary,x,m['target']);shutil.copy2(binary,output/binary.name)
            items.append({'platform':'browser-'+browser,'filename':binary.name,'bytes':binary.stat().st_size,'sha256':x['sha256'],'source':m['target'],'run':x['run'],'artifact':x['artifact_id'],'artifact_id':x['artifact_id'],'outer_sha256':x['outer_sha256'],'verified_files':len(browser_hashes[browser])+2})
        need(browser_hashes['chromium']==browser_hashes['firefox'],'tested browser distribution bytes differ')
        # Local temporary approval is derived from the already SHA-pinned master approval.
        tmpapproval=temp/'node-prepare.json';tmpapproval.write_text(json.dumps({'project':'@mratom/atomdb','version':VERSION,'manifest_sha256':sha256(node_path),'publish':True}))
        nout=temp/'npm';prepare_node(node_path,tmpapproval,nout);pout=temp/'python';prepare_python(load_json(python_path),pout)
        for f in (nout/'dist').glob('*.tgz'):shutil.copy2(f,output/f.name)
        shutil.copy2(nout/'dist/SHA256SUMS',output/'NODE-SHA256SUMS');shutil.copy2(node_path,output/'NODE-PACKAGE-MANIFEST.json')
        for f in (pout/'dist').glob('*.whl'):shutil.copy2(f,output/f.name)
        for n in ('PYTHON-SHA256SUMS','PYTHON-PACKAGE-MANIFEST.json'):shutil.copy2(pout/n,output/n)
    for n in ('LICENSE','NOTICE'):shutil.copy2(ROOT/n,output/n)
    shutil.copy2(studio_path,output/'STUDIO-VERIFIED-RELEASES.json')
    offline=[]
    node_entry=load_json(node_path)['universal']
    for kind,entry in [('npm',node_entry)]+[('python-wheel',x) for x in load_json(python_path)['wheels']]:
        f=output/entry['filename'];need(f.is_file() and sha256(f)==entry['sha256'],'offline package inventory digest mismatch')
        offline.append({'kind':kind,'platform':entry.get('platform','universal'),'tag':TAG,'asset':f.name,'bytes':f.stat().st_size,'sha256':entry['sha256'],'source':m['target']})
    (output/'RELEASE-MANIFEST.json').write_text(json.dumps({'tag':TAG,'version':VERSION,'target':m['target'],'license':'Apache-2.0','packages':items,'offline_packages':offline,'node_manifest_sha256':m['node_manifest_sha256'],'python_manifest_sha256':m['python_manifest_sha256'],'studio_manifest_sha256':m['studio_manifest_sha256'],'browser_scope':'Chromium and Firefox offline OPFS verified; Safari/WebKit and physical mobile browser runtime unverified','physical_mobile_scope':'Android x86_64 API36 emulator and iOS Simulator verified; ARM64 device libraries built, physical device runtime unverified','missing_platforms':[],'scope':SCOPE,'studio_missing_os':['macos'],'tooling_commit':m['tooling_commit']},indent=2)+'\n')
    (output/'SHA256SUMS').write_text(''.join(f'{sha256(p)}  {p.name}\n' for p in sorted(output.iterdir())))
    print('Prepared all exact verified core platforms plus approved Windows/Linux Studio only; no publication.')
    return m
def tag_sha_optional():
    proc=subprocess.run(['gh','api',f'repos/{REPO}/git/ref/tags/{TAG}'],text=True,capture_output=True)
    if proc.returncode:
        need('HTTP 404' in proc.stderr,'cannot verify release tag')
        return None
    ref=json.loads(proc.stdout)['object']
    if ref['type']=='tag':ref=api(f"git/tags/{ref['sha']}")['object']
    need(ref['type']=='commit','tag is not commit');return ref['sha']
def publish(m,staging):
    need(os.environ.get('GITHUB_REPOSITORY')==REPO and os.environ.get('GITHUB_REF')=='refs/heads/main','publish restricted to approved main')
    need(tag_sha_optional() in {None,m['target']},'conflicting existing Git tag')
    # Approved publication only. SHA256SUMS is already completed; metadata has
    # its own independently verified GitHub asset digest (no circular checksum).
    write_metadata(staging,approved=True)
    expected={p.name:p for p in staging.iterdir()};existing=[r for r in api('releases?per_page=100') if r['tag_name']==TAG]
    need(len(existing)<=1,'duplicate release tag')
    if not existing:
        notes=staging.parent/'release-notes.md'
        notes.write_text('ATOM DB 0.4.2 — Apache-2.0 native embedded SDK and offline browser runtime. Optional adaptive PQ compression is explicit opt-in for newly created mandatory PQ databases; older readers fail closed on the new format. Existing legacy database format remains unchanged. Stable distribution covers verified Windows/Linux/macOS native SDKs, Android AAR, iOS XCFramework, Chromium and Firefox OPFS browser runtime plus npm/PyPI-format offline packages. Physical mobile hardware and Safari/WebKit are not verified. See RELEASE-MANIFEST.json and SHA256SUMS. Studio Pro 0.4.2 is available for Windows x64 and Linux x64 only. macOS Studio Pro 0.4.2 upgrade is not qualified and is not included. macOS native core SDKs (Intel and Apple Silicon) ARE verified and included. This is not certification of every server/cluster deployment. Previous 0.4.1 release remains intact.\n')
        gh('release','create',TAG,'--repo',REPO,'--target',m['target'],'--draft','--title','ATOM DB 0.4.2 — Apache-2.0 SDK and Browser','--notes-file',notes,*sorted(staging.iterdir()))
    current=[r for r in api('releases?per_page=100') if r['tag_name']==TAG];need(len(current)==1 and current[0]['target_commitish']==m['target'],'release target mismatch')
    actual={a['name']:a for a in current[0]['assets']};need(set(actual)==set(expected),'release assets mismatch; never overwrite or retire')
    for n,p in expected.items():
        a=actual[n];need(a.get('state')=='uploaded' and a.get('size')==p.stat().st_size and a.get('digest')=='sha256:'+sha256(p),'uploaded asset metadata mismatch')
    with tempfile.TemporaryDirectory(prefix='atomdb-042-readback-') as tmp:
        d=Path(tmp);gh('release','download',TAG,'--repo',REPO,'--dir',d,'--pattern','*')
        need({p.name for p in d.iterdir()}==set(expected),'release readback inventory mismatch')
        for n,p in expected.items():need(sha256(d/n)==sha256(p),'release asset readback mismatch')
    if current[0]['draft']:gh('release','edit',TAG,'--repo',REPO,'--draft=false','--prerelease=false','--latest')
    final=[r for r in api('releases?per_page=100') if r['tag_name']==TAG]
    need(len(final)==1 and not final[0]['draft'] and not final[0]['prerelease'] and tag_sha_optional()==m['target'],'stable release verification failed')
    print(f'Stable exact 0.4.2 release verified: https://github.com/{REPO}/releases/tag/{TAG}')
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('--manifest',type=Path,required=True);p.add_argument('--approval',type=Path,required=True);p.add_argument('--node',type=Path,required=True);p.add_argument('--python',type=Path,required=True);p.add_argument('--studio',type=Path,required=True);p.add_argument('--output',type=Path,required=True);p.add_argument('--publish',action='store_true')
    a=p.parse_args();need(os.environ.get('GITHUB_REPOSITORY')==REPO and os.environ.get('GITHUB_REF')=='refs/heads/main','release staging restricted to main')
    m=prepare(a.manifest,a.approval,a.node,a.python,a.studio,a.output)
    if a.publish:publish(m,a.output)
