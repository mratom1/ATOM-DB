#!/usr/bin/env python3
"""Verify native server/FFI strict-PQ capability and stage exact runtime evidence."""
import argparse,ctypes,hashlib,pathlib,re,shutil,subprocess,tomllib
def build(root,platform,arch,library,commit,out):
    if not re.fullmatch('[a-f0-9]{40}',commit):raise ValueError('exact source required')
    root=root.resolve();lib=ctypes.CDLL(str(root/library))
    for symbol,expected in [('atomdb_abi_version',1),('atomdb_remote_capability',2)]:
        f=getattr(lib,symbol);f.restype=ctypes.c_uint32;value=f()
        if value!=expected:raise ValueError(f'{symbol}={value}, expected {expected}')
        print(symbol,value)
    getattr(lib,'atomdb_remote_open_pq_cert')
    suffix='.exe' if platform=='windows' else '';version=tomllib.loads(pathlib.Path('Cargo.toml').read_text())['package']['version']
    for n,expected in [('atomdb'+suffix,f'ATOM DB {version}'),('atomdb-server'+suffix,f'ATOM DB server {version}')]:
        actual=subprocess.check_output([str(root/n),'--version'],text=True).strip()
        if actual!=expected:raise ValueError(f'{n}: {actual}, expected {expected}')
        print(actual)
    out.mkdir(exist_ok=False)
    for n in (library,'atomdb'+suffix,'atomdb-server'+suffix):shutil.copy2(root/n,out/n)
    for n in ('LICENSE','NOTICE'):shutil.copy2(n,out/n)
    (out/'BUILD.txt').write_text(f'version={version}\ncommit={commit}\nplatform={platform}\narch={arch}\nfeatures=server-pq\nverified=ffi_abi_and_pq_capability\n')
    (out/'SHA256SUMS').write_text(''.join(f'{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n' for p in sorted(out.iterdir())))
    print('Native strict-PQ artifact capability verified; not a full application runtime claim.')
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('--target-dir',type=pathlib.Path,required=True);p.add_argument('--platform',choices=['windows','linux','macos'],required=True);p.add_argument('--arch',choices=['arm64','x64'],required=True);p.add_argument('--library',required=True);p.add_argument('--commit',required=True);p.add_argument('--output',type=pathlib.Path,required=True);a=p.parse_args();build(a.target_dir,a.platform,a.arch,a.library,a.commit,a.output)
