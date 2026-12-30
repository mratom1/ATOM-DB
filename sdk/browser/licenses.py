#!/usr/bin/env python3
"""Stage third-party license notices for the exact locked WASI dependency graph."""
import json, pathlib, subprocess, shutil, sys
root=pathlib.Path(__file__).resolve().parents[2]
dest=root/'sdk/browser/dist/third-party-licenses';dest.mkdir(parents=True,exist_ok=True)
features='browser-session,pq-identity' if '--pq' in sys.argv else 'browser-session'
meta=json.loads(subprocess.check_output(['cargo','metadata','--locked','--offline','--no-default-features','--features',features,'--filter-platform','wasm32-wasip1','--format-version','1'],cwd=root,text=True));inventory=[]
for pkg in meta['packages']:
    if pkg.get('source') is None:continue
    name=f"{pkg['name']}-{pkg['version']}";inventory.append(f"{name}: {pkg.get('license') or pkg.get('license_file') or 'see package files'}")
    src=pathlib.Path(pkg['manifest_path']).parent;target=dest/name
    files=[p for p in src.iterdir() if p.is_file() and not p.is_symlink() and p.name.lower().startswith(('license','copying','notice','copyright'))]
    if pkg.get('license_file'):
        p=(src/pkg['license_file']).resolve()
        if p.is_relative_to(src.resolve()) and p.is_file() and p not in files:files.append(p)
    for p in files:target.mkdir(parents=True,exist_ok=True);shutil.copyfile(p,target/p.name)
(dest/'DEPENDENCY-LICENSES.txt').write_text('\n'.join(sorted(inventory))+'\n',encoding='utf-8')
print(f'License inventory: {len(inventory)} locked dependency packages')
