"""Generate the exact public website watcher metadata schema from approved release assets.
This is not a publisher. The caller must first verify the full release matrix and approval.
The metadata asset is independently SHA-256 checked by the website watcher; it is generated
after SHA256SUMS because including its own integrity references would be circular.
"""
from __future__ import annotations
import hashlib,json,re
from pathlib import Path
VERSION='0.4.2'
TAG='sdk-0.4.2'
NATIVE={'android','ios','linux-arm64','linux-x64','macos-arm64','macos-x64','windows-arm64','windows-x64'}
PYTHON_ROLES={'manylinux_2_28_x86_64':'python-linux-x64','manylinux_2_28_aarch64':'python-linux-arm64','macosx_13_0_x86_64':'python-macos-x64','macosx_13_0_arm64':'python-macos-arm64','win_amd64':'python-windows-x64','win_arm64':'python-windows-arm64'}
OFFLINE={'node-universal',*PYTHON_ROLES.values()}
STUDIO={'windows-x64','windows-arm64','linux-x64','linux-arm64','macos-x64','macos-arm64'}
def need(x,msg):
    if not x:raise ValueError(msg)
def sha(p):
    with p.open('rb') as f:return hashlib.file_digest(f,'sha256').hexdigest()
def asset(tag,name,digest,size):
    need(isinstance(tag,str) and re.fullmatch(r'[A-Za-z0-9_.-]{1,100}',tag) and VERSION in tag,'invalid asset tag')
    need(isinstance(name,str) and re.fullmatch(r'[A-Za-z0-9_.-]{1,180}',name),'invalid asset filename')
    need(isinstance(digest,str) and re.fullmatch(r'[0-9a-f]{64}',digest) and type(size)is int and 0<size<=500*1024*1024,'invalid pinned asset SHA/size')
    return {'tag':tag,'asset':name,'sha256':digest,'bytes':size}
def local_asset(staging,name,digest,size=None):
    p=staging/name
    need(p.is_file() and not p.is_symlink() and p.parent==staging,'verified asset missing')
    actual=p.stat().st_size;need(sha(p)==digest and (size is None or size==actual),'asset bytes changed')
    return asset(TAG,name,digest,actual)
def metadata(staging:Path,approved:bool):
    need(approved is True,'explicit approved release mode required')
    m=json.loads((staging/'RELEASE-MANIFEST.json').read_text())
    need(m.get('version')==VERSION and m.get('tag')==TAG and re.fullmatch(r'[0-9a-f]{40}',m.get('target','')) and m.get('missing_platforms')==[] and m.get('scope')=='core-full_studio-windows-linux' and m.get('studio_missing_os')==['macos'],'complete approved exact release required')
    native={p['platform']:local_asset(staging,p['filename'],p['sha256'],p['bytes']) for p in m['packages'] if p['platform'] in NATIVE}
    need(set(native)==NATIVE and len([p for p in m['packages'] if p['platform'] in NATIVE])==8,'all native platform assets required')
    offline={}
    for p in m['offline_packages']:
        k='node-universal' if p['kind']=='npm' and p['platform']=='universal' else PYTHON_ROLES.get(p['platform']) if p['kind']=='python-wheel' else None
        need(k in OFFLINE and k not in offline and p['tag']==TAG,'bad offline role or source tag')
        offline[k]=local_asset(staging,p['asset'],p['sha256'],p['bytes'])
    need(set(offline)==OFFLINE,'all seven offline SDK roles required')
    stm=json.loads((staging/'STUDIO-VERIFIED-RELEASES.json').read_text())
    need(stm.get('version')==VERSION and stm.get('target')==m['target'] and stm.get('scope')==m['scope'] and stm.get('studio_missing_os')==['macos'],'Studio release target mismatch')
    studio={}
    for p in stm['platforms']:
        need(p.get('owner_verified') is True and p['tag']==f"studio-pro-{VERSION}-{p['os']}",'Studio owner verification missing')
        for a in p['installers']:
            k=a['platform'];need(k in STUDIO and k not in studio,'duplicate/unknown Studio platform')
            studio[k]=asset(p['tag'],a['filename'],a['sha256'],a['bytes'])
    need(set(studio)=={'windows-x64','linux-x64'},'exact scoped Windows/Linux Studio matrix required')
    integrity={k:local_asset(staging,k,sha(staging/k)) for k in ('SHA256SUMS','RELEASE-MANIFEST.json')}
    def rows(mapping,key):return [{key:k,**v} for k,v in sorted(mapping.items())]
    return {'version':VERSION,'approved_for_publication':True,'core_tag':TAG,'source_commit':m['target'],'native':rows(native,'platform'),'offline':rows(offline,'kind'),'studio':rows(studio,'platform'),'integrity':rows(integrity,'kind')}
def write_metadata(staging,approved):
    p=staging/'website-release-metadata.json'
    need(not p.exists(),'website metadata already exists; no overwrite')
    p.write_text(json.dumps(metadata(staging,approved),indent=2,sort_keys=False)+'\n',encoding='utf-8')
    return p
