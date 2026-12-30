"""Stage, test and archive a platform-native embedded Developer SDK.
No credentials, user databases, build caches, or network publication are included.
"""
import argparse, hashlib, json, os, platform, shutil, subprocess, sys, tarfile, tempfile, zipfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
from product_version import product_version
def sha(path):
    with path.open("rb") as f:return hashlib.file_digest(f,"sha256").hexdigest()
def copy(src,dst):
    if not src.is_file() or src.is_symlink():raise ValueError(f"missing or unsafe package file: {src}")
    dst.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(src,dst)
def platform_files():
    system=platform.system().lower()
    machine=platform.machine().lower()
    arch="x64" if machine in ("amd64","x86_64") else "arm64" if machine in ("arm64","aarch64") else None
    if not arch or system not in ("linux","windows","darwin"):raise ValueError("unsupported native packaging platform")
    os_name="macos" if system=="darwin" else system
    # SDK's Python discovery uses platform.system().lower() (darwin).
    native_name={"linux":"libatomdb.so","darwin":"libatomdb.dylib","windows":"atomdb.dll"}[system]
    static_name="atomdb.lib" if system=="windows" else "libatomdb.a"
    cli="atomdb.exe" if system=="windows" else "atomdb"
    return system,arch,os_name,native_name,static_name,cli
def add_licenses(stage,cargo,features=None):
    rustc_info=subprocess.check_output(["rustc","-vV"],cwd=ROOT,text=True)
    host=next((line.split(": ",1)[1] for line in rustc_info.splitlines() if line.startswith("host: ")),None)
    if not host:raise ValueError("rustc host target unavailable")
    metadata=json.loads(subprocess.check_output([cargo,"metadata","--offline","--locked","--filter-platform",host,"--format-version","1"]+ (["--features",features] if features else []),cwd=ROOT))
    inventory=[]
    for pkg in metadata["packages"]:
        if pkg["source"] is None:continue
        label=f'{pkg["name"]}-{pkg["version"]}'
        inventory.append(f'{label}: {pkg.get("license") or pkg.get("license_file") or "see package files"}')
        src=Path(pkg["manifest_path"]).parent
        for item in sorted(src.iterdir()):
            if item.is_file() and not item.is_symlink() and item.name.lower().startswith(("license","copying","notice","copyright")):
                copy(item,stage/"third-party-licenses"/label/item.name)
        if pkg.get("license_file"):
            license_path=(src/pkg["license_file"]).resolve()
            if license_path.is_relative_to(src.resolve()) and license_path.is_file():
                copy(license_path,stage/"third-party-licenses"/label/license_path.name)
    dest=stage/"third-party-licenses";dest.mkdir(exist_ok=True)
    (dest/"DEPENDENCY-LICENSES.txt").write_text("\n".join(sorted(inventory))+"\n",encoding="utf-8")
def main():
    p=argparse.ArgumentParser();p.add_argument("--target-dir",type=Path,required=True)
    p.add_argument("--output",type=Path,required=True);p.add_argument("--commit",required=True);p.add_argument("--cargo",default="cargo")
    a=p.parse_args();target=a.target_dir.resolve();out=a.output.resolve()
    if len(a.commit)!=40 or any(x not in "0123456789abcdef" for x in a.commit):raise ValueError("commit must be exact lowercase Git SHA")
    system,arch,os_name,native_name,static_name,cli=platform_files()
    version=product_version()
    package=f"atomdb-{version}-preview-embedded-{os_name}-{arch}-{a.commit[:7]}"
    out.mkdir(parents=True,exist_ok=True);stage=out/package;stage.mkdir(exist_ok=False)
    so_dir=stage/"native"/f"{system}-{arch}"
    for n in (native_name,static_name,cli):copy(target/n,so_dir/n)
    if system=="windows":copy(target/"atomdb.dll.lib",so_dir/"atomdb.dll.lib")
    for name in ("LICENSE","NOTICE","include/atomdb.h","sdk/c/smoke.c","sdk/python/LICENSE","sdk/python/NOTICE","sdk/python/atomdb.py","sdk/python/test_typed_sdk.py","sdk/python/test_pq_only.py","sdk/python/test_adaptive_pq.py","sdk/python/pyproject.toml","sdk/python/README.md","README.md","DEVELOPER_QUICKSTART.md","DEVELOPER_QUICKSTART_MM.md","SDK_GUIDE.md","SECURITY.md","KNOWN_LIMITATIONS.md","SQL_COMPATIBILITY.md","STORAGE_FORMAT.md","BENCHMARKS.md","MIGRATION_GUIDE.md","tools/migration/README.md","tools/migration/migrate.py","tools/migration/sqlite_to_atomdb.py","tools/migration/sqlite_mapped_import.py","tools/migration/postgres_to_atomdb.py","tools/migration/mysql_to_atomdb.py","tools/migration/mongodb_to_atomdb.py","tools/migration/test_auto_migrate.py","tools/migration/resumable_sqlite.py","tools/migration/resumable_jsonl.py"):
        copy(ROOT/name,stage/name)
    import ctypes
    native=ctypes.CDLL(str(so_dir/native_name))
    native.atomdb_pq_owner_capability.restype=ctypes.c_uint32
    pq=native.atomdb_pq_owner_capability()
    if pq not in (0,3):raise RuntimeError("unrecognized PQ owner capability")
    native.atomdb_pq_compression_capability.restype=ctypes.c_uint32
    adaptive=native.atomdb_pq_compression_capability()
    if pq==3 and adaptive!=1:raise RuntimeError("PQ SDK 0.4.2 requires adaptive compression capability")
    add_licenses(stage,a.cargo,"pq-identity" if pq==3 else None)
    (stage/"PACKAGE.json").write_text(json.dumps({"project":"ATOM DB","version":version,"license":"Apache-2.0","status":"unreleased native embedded developer preview","commit":a.commit,"os":os_name,"arch":arch,"pq_owner_capability":pq,"pq_compression_capability":adaptive,"native_library":str((so_dir/native_name).relative_to(stage)).replace(os.sep,"/"),"scope":"C ABI, native CLI/static library, Python SDK and optional-source-driver migration scripts; not Studio, other-language binary installers, server or distributed deployment"},indent=2)+"\n",encoding="utf-8")
    # The packaged library must be discovered without a source-tree path or
    # ATOMDB_NATIVE_LIBRARY override; use a separate test-only working directory.
    env=os.environ.copy();env.pop("ATOMDB_NATIVE_LIBRARY",None);env.pop("PYTHONPATH",None);env["PYTHONUTF8"]="1"
    with tempfile.TemporaryDirectory(prefix="atomdb-package-smoke-") as work:
        tested=subprocess.run([sys.executable,"-m","unittest","discover","-s",str(stage/"sdk/python"),"-p","test_typed_sdk.py","-v"],cwd=work,env=env,text=True,capture_output=True)
        results=[tested.stdout,tested.stderr];print(tested.stdout+tested.stderr,end="");tested.check_returncode()
        if pq==3:
            pq_env=dict(env,ATOMDB_NATIVE_LIBRARY=str(so_dir/native_name))
            pq_test=subprocess.run([sys.executable,str(stage/"sdk/python/test_pq_only.py"),"-v"],cwd=work,env=pq_env,text=True,capture_output=True)
            results.extend([pq_test.stdout,pq_test.stderr]);print(pq_test.stdout+pq_test.stderr,end="");pq_test.check_returncode()
            adaptive_test=subprocess.run([sys.executable,str(stage/"sdk/python/test_adaptive_pq.py")],cwd=work,env=pq_env,text=True,capture_output=True)
            results.extend([adaptive_test.stdout,adaptive_test.stderr]);print(adaptive_test.stdout+adaptive_test.stderr,end="");adaptive_test.check_returncode()
        migration_test=subprocess.run([sys.executable,str(stage/"tools/migration/test_auto_migrate.py"),"-v"],cwd=work,env=env,text=True,capture_output=True)
        results.extend([migration_test.stdout,migration_test.stderr]);print(migration_test.stdout+migration_test.stderr,end="");migration_test.check_returncode()
        cli_path=so_dir/cli;fixture=Path(work)/"cli.atomdb"
        version_result=subprocess.run([str(cli_path),"--version"],cwd=work,env=env,text=True,capture_output=True,check=True)
        assert version_result.stdout.strip()==f"ATOM DB {version}",version_result.stdout
        results.append(version_result.stdout)
        for args in (("create",fixture),("put",fixture,"7","fixture"),("get",fixture,"7"),("check",fixture)):
            checked=subprocess.run([str(cli_path),*map(str,args)],cwd=work,env=env,text=True,capture_output=True,check=True)
            results.append(checked.stdout)
            if args[0]=="get":assert checked.stdout.strip()=="7\t66697874757265"
            if args[0]=="check":assert "verified_records=1" in checked.stdout
        if system!="windows":
            c_tool=Path(work)/"c-smoke"
            subprocess.run(["cc","-std=c11","-Wall","-Wextra","-Werror","-I"+str(stage/"include"),str(stage/"sdk/c/smoke.c"),"-L"+str(so_dir),"-latomdb","-Wl,-rpath,"+str(so_dir),"-o",str(c_tool)],cwd=work,check=True)
            checked=subprocess.run([str(c_tool),str(Path(work)/"c-raw.atomdb"),str(Path(work)/"c-rel.atomdb")],cwd=work,env=env,text=True,capture_output=True,check=True)
            results.append(checked.stdout)
        else:results.append("Windows packaged C ABI exercised by Python ctypes suite; standalone C compiler smoke not run.\n")
        (stage/"PACKAGED_TEST_RESULT.txt").write_text("".join(results),encoding="utf-8");print("".join(results[4:]),end="")
    # Discovery/import may create generated bytecode inside package; never ship it.
    for pycache in list(stage.rglob("__pycache__")):
        if pycache.is_dir():shutil.rmtree(pycache)
    files=sorted(f for f in stage.rglob("*") if f.is_file())
    (stage/"CHECKSUMS.sha256").write_text("".join(f"{sha(f)}  {f.relative_to(stage).as_posix()}\n" for f in files),encoding="utf-8")
    if system=="windows":
        artifact=out/(package+".zip")
        # Cargo-vendored license files can have pre-1980 mtimes; clamp ZIP metadata without changing file bytes.
        with zipfile.ZipFile(artifact,"x",zipfile.ZIP_DEFLATED,strict_timestamps=False) as z:
            for path in sorted(f for f in stage.rglob("*") if f.is_file()):z.write(path,Path(package)/path.relative_to(stage))
    else:
        artifact=out/(package+".tar.gz")
        if artifact.exists():raise FileExistsError(artifact)
        with tarfile.open(artifact,"w:gz") as t:t.add(stage,arcname=package)
    (out/(artifact.name+".sha256")).write_text(f"{sha(artifact)}  {artifact.name}\n",encoding="utf-8")
    print("Verified embedded SDK package:",artifact)
if __name__=="__main__":main()
