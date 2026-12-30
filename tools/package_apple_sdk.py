#!/usr/bin/env python3
"""Create a native iOS XCFramework, containing no app or credentials.
Run on macOS with Xcode and built Rust device/simulator archives. The simulator
runtime step must precede archive publication; physical-device execution is not tested.
"""
import argparse, hashlib, json, plistlib, shutil, subprocess, tarfile
from pathlib import Path
from package_embedded_sdk import copy
from product_version import product_version
ROOT = Path(__file__).resolve().parents[1]

def run(*args):
    subprocess.run([str(a) for a in args], check=True)

def add_ios_licenses(stage):
    packages = {}
    for target in ('aarch64-apple-ios','aarch64-apple-ios-sim','x86_64-apple-ios'):
        metadata = json.loads(subprocess.check_output(['cargo','metadata','--offline','--locked','--features','pq-identity,experimental-relational-lz4','--filter-platform',target,'--format-version','1'], cwd=ROOT))
        packages.update((p['id'],p) for p in metadata['packages'] if p['source'] is not None)
    inventory = []
    for pkg in packages.values():
        label = f"{pkg['name']}-{pkg['version']}"
        src = Path(pkg['manifest_path']).parent
        inventory.append(f"{label}: {pkg.get('license') or pkg.get('license_file') or 'see package files'}")
        for item in sorted(src.iterdir()):
            if item.is_file() and not item.is_symlink() and item.name.lower().startswith(('license','copying','notice','copyright')):
                copy(item, stage/'third-party-licenses'/label/item.name)
        if pkg.get('license_file'):
            license_path = (src/pkg['license_file']).resolve()
            if license_path.is_relative_to(src.resolve()) and license_path.is_file():
                copy(license_path, stage/'third-party-licenses'/label/license_path.name)
    dest = stage/'third-party-licenses'; dest.mkdir(exist_ok=True)
    (dest/'DEPENDENCY-LICENSES.txt').write_text('\n'.join(sorted(inventory))+'\n',encoding='utf-8')

def main():
    p = argparse.ArgumentParser()
    p.add_argument('--target-dir', type=Path, required=True)
    p.add_argument('--output', type=Path, required=True)
    p.add_argument('--commit', required=True)
    a = p.parse_args()
    if len(a.commit) != 40 or any(c not in '0123456789abcdef' for c in a.commit):
        raise ValueError('exact lowercase source commit required')
    version = product_version()
    out = a.output.resolve(); out.mkdir(parents=True, exist_ok=True)
    stage = out / 'package'; stage.mkdir()
    target = a.target_dir.resolve()
    work = out / 'work'; work.mkdir()
    headers = work / 'headers'; headers.mkdir()
    shutil.copy2(ROOT / 'include/atomdb.h', headers / 'atomdb.h')
    (headers / 'module.modulemap').write_text('module AtomDB {\n  header "atomdb.h"\n  export *\n}\n', encoding='utf-8')
    device = target / 'aarch64-apple-ios/release/libatomdb.a'
    sim = work / 'libatomdb.a'
    run('lipo', '-create', target / 'aarch64-apple-ios-sim/release/libatomdb.a', target / 'x86_64-apple-ios/release/libatomdb.a', '-output', sim)
    run('lipo', device, '-verify_arch', 'arm64')
    run('lipo', sim, '-verify_arch', 'arm64', 'x86_64')
    xc = stage / 'AtomDB.xcframework'
    run('xcodebuild', '-create-xcframework', '-library', device, '-headers', headers, '-library', sim, '-headers', headers, '-output', xc)
    with (xc / 'Info.plist').open('rb') as f:
        slices = plistlib.load(f)['AvailableLibraries']
    actual = {(s['SupportedPlatform'], s.get('SupportedPlatformVariant'), tuple(sorted(s['SupportedArchitectures']))) for s in slices}
    if actual != {('ios', None, ('arm64',)), ('ios', 'simulator', ('arm64','x86_64'))}:
        raise ValueError(f'unexpected slices: {actual}')
    for s in slices:
        assert (xc / s['LibraryIdentifier'] / s['LibraryPath']).is_file()
        assert (xc / s['LibraryIdentifier'] / s['HeadersPath'] / 'atomdb.h').read_bytes() == (headers / 'atomdb.h').read_bytes()
    # Exercise the installed iOS app on the Apple-hosted simulator from this exact package.
    run('bash', ROOT / 'tools/qa/apple_ios_smoke.sh', xc, out / 'qa')
    shutil.copy2(out / 'qa/simulator-runtime.txt', stage / 'SIMULATOR_TEST_RESULT.txt')
    shutil.copy2(ROOT / 'sdk/c/smoke.c', stage / 'smoke.c')
    shutil.copy2(ROOT / 'sdk/c/adaptive-pq-smoke.c', stage / 'adaptive-pq-smoke.c')
    shutil.copy2(ROOT / 'tools/qa/apple_ios_smoke.m', stage / 'apple_ios_smoke.m')
    for name in ("LICENSE", "NOTICE"):
        copy(ROOT / name, stage / name)
    add_ios_licenses(stage)
    (stage / 'PACKAGE.json').write_text(json.dumps({'project':'ATOM DB','version':version,'license':'Apache-2.0','commit':a.commit,'status':'native embedded developer preview','platform':'iOS','device_arch':['arm64'],'simulator_arch':['arm64','x86_64'],'runtime_test':'host-architecture iOS Simulator C ABI smoke incl PQ-only owner and adaptive PQ exact row/anchored reopen; physical device untested','pq_owner_capability':3,'pq_compression_capability':1,'scope':'static C ABI XCFramework; no Studio, signed app, server installer or App Store provisioning'}, indent=2)+'\n',encoding='utf-8')
    (stage / 'INTEGRATION.txt').write_text('Add AtomDB.xcframework to the Xcode target (Do Not Embed for static libraries). Import AtomDB or include atomdb.h. Link Security, CoreFoundation and SystemConfiguration frameworks and libiconv as needed. Use writable app sandbox paths. See smoke.c for the C API. No network or account is required for embedded use. Physical-device runtime and distribution signing have not been verified.\n', encoding='utf-8')
    def sha(path):
        with path.open('rb') as f: return hashlib.file_digest(f, 'sha256').hexdigest()
    files = sorted(f for f in stage.rglob('*') if f.is_file())
    (stage / 'CHECKSUMS.sha256').write_text(''.join(f'{sha(f)}  {f.relative_to(stage).as_posix()}\n' for f in files),encoding='utf-8')
    name = f'atomdb-{version}-preview-ios-xcframework-{a.commit[:7]}'
    archive = out / (name + '.tar.gz')
    with tarfile.open(archive,'x:gz') as f:
        f.add(stage, arcname=name)
    (out / (archive.name+'.sha256')).write_text(f'{sha(archive)}  {archive.name}\n', encoding='utf-8')
    print('Verified Apple SDK package:', archive)

if __name__ == '__main__': main()
