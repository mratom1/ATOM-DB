"""Assemble a local Linux x86_64 Developer SDK from verified native/build outputs.
Never publishes packages or includes private keys, user DBs, build caches.
"""
import argparse,hashlib,json,os,pathlib,shutil,subprocess as sp,sys,tempfile
P=pathlib.Path
ROOT=P(__file__).resolve().parents[1]
def run(*cmd,cwd=None,env=None):
    sp.run([str(x) for x in cmd],cwd=cwd,env=env,check=True)
def copy(source,dest):
    dest.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(source,dest)
def main():
    a=argparse.ArgumentParser()
    a.add_argument("output");a.add_argument("--node-addon",required=True);a.add_argument("--java-jni",required=True);a.add_argument("--java-classes",required=True);a.add_argument("--jar",required=True);a.add_argument("--dotnet",required=True);a.add_argument("--cargo",required=True)
    o=a.parse_args();out=P(o.output).resolve()
    out.mkdir(parents=True,exist_ok=False);native=out/"native/linux-x64";native.mkdir(parents=True);packages=out/"packages";packages.mkdir()
    library=ROOT/"target/release/libatomdb.so"
    for name in ("libatomdb.so","libatomdb.a","atomdb","atomdb-server"):copy(ROOT/"target/release"/name,native/name)
    copy(P(o.java_jni),native/"libatomdb_jni.so")
    for folder in ("include","sdk","examples/developer","tools/migration"):
        shutil.copytree(ROOT/folder,out/folder,ignore=shutil.ignore_patterns("bin","obj","__pycache__", ".dart_tool","node_modules","native","dist","build","*.egg-info","*.log"))
    # Dart/Java source must be present; sdk/java's native shim source was
    # intentionally excluded by the general native ignore, so copy it explicitly.
    shutil.copytree(ROOT/"sdk/android/native",out/"sdk/android/native",dirs_exist_ok=True)
    copy(ROOT/"examples/sdk_quickstart.rs",out/"examples/sdk_quickstart.rs")
    for example in ("distributed_client.rs","mvcc_points_bench.rs","mvcc_ranges_bench.rs","pitr_bench.rs","pitr_time_bench.rs","pitr_replica_bench.rs"):
        if (ROOT/"examples"/example).exists():copy(ROOT/"examples"/example,out/"examples"/example)
    for name in ["SDK_GUIDE.md","DEVELOPER_QUICKSTART.md","DEVELOPER_QUICKSTART_MM.md","SQL_COMPATIBILITY.md","OWNER_KEY_AUTH.md","RELATIONAL_JOURNAL.md","SAVEPOINTS.md","SECURITY.md","SDK_INTEGRATION_TEST_REPORT.md","CURRENT_FEATURE_MATRIX.md","NATIVE_ABI.md","REPOSITORY_AUDIT.md","REMOTE_ATOMIC_BATCH.md","ACCOUNT_KEY_LIFECYCLE.md","ACCOUNT_KEY_LIFECYCLE_TEST_REPORT.md","PQ_CERTIFICATE_POLICY.md","PQ_CERTIFICATE_POLICY_TEST_REPORT.md","FUZZ_TEST_REPORT.md","MANAGED_DEK_ROTATION.md","MANAGED_DEK_ROTATION_TEST_REPORT.md","ACCOUNT_LIVE_RELOAD.md","ACCOUNT_DURABLE_ACTIVATION.md","ACCOUNT_ACTIVATION_TEST_REPORT.md","WINDOWS_HARDENING_QA.md","ANDROID_RUNTIME_QA.md","PHYSICAL_PITR_ARCHIVE.md","PITR_TEST_REPORT.md","MVCC_POINT_TRANSACTIONS.md","DISTRIBUTED_RANGE_ROUTING.md","DISTRIBUTED_RANGE_ROUTING_TEST_REPORT.md","SIGNED_STATIC_TOPOLOGY.md","SIGNED_STATIC_TOPOLOGY_TEST_REPORT.md","RECORDED_TIME_PITR.md","RECORDED_TIME_PITR_TEST_REPORT.md","MVCC_RANGE_TRANSACTIONS.md","MVCC_RANGE_TRANSACTIONS_TEST_REPORT.md","REPLICA_ARCHIVE_SHIPPING.md","REPLICA_ARCHIVE_SHIPPING_TEST_REPORT.md"]:
        if (ROOT/name).exists():copy(ROOT/name,out/name)
    nd=out/"sdk/node/native/linux-x64";nd.mkdir(parents=True);copy(P(o.node_addon),nd/"atomdb.node");copy(library,nd/"libatomdb.so")
    # Node package with actual N-API binary + shared native dependency.
    with tempfile.TemporaryDirectory(prefix="atomdb-npm-cache-") as cache:
        npm_env=os.environ.copy();npm_env["npm_config_cache"]=cache
        run("npm","pack","--ignore-scripts","--pack-destination",packages,cwd=out/"sdk/node",env=npm_env)
    # Java JAR (library classes only, excludes Smoke).
    jar_dir=out/"sdk/android/atomdb-java.jar";java_pkg=P(o.java_classes)/"com/atomdb"
    args=[o.jar,"cf",jar_dir]
    for f in sorted(java_pkg.glob("AtomDatabase*.class")):args+=["-C",str(P(o.java_classes)),str(f.relative_to(P(o.java_classes)))]
    run(*args)
    # C# local NuGet feed, package ID AtomDb, no online publishing.
    run(o.dotnet,"pack",ROOT/"sdk/dotnet/AtomDb/AtomDb.csproj","--no-restore","-c","Release",f"-p:AtomDbNativePath={library}","-o",packages)
    # Platform-specific ctypes wheel: native file bundled and discovered by import.
    wheel_src=out/".wheel-build";pkg=wheel_src/"atomdb";pkg.mkdir(parents=True)
    copy(ROOT/"sdk/python/atomdb.py",pkg/"__init__.py");copy(library,pkg/"native/linux-x64/libatomdb.so")
    (wheel_src/"setup.py").write_text('''from setuptools import setup
from wheel.bdist_wheel import bdist_wheel
class LinuxWheel(bdist_wheel):
 def finalize_options(self):
  super().finalize_options(); self.root_is_pure=False
 def get_tag(self): return ('py3','none','linux_x86_64')
setup(name='atomdb-sdk',version='0.4.0',packages=['atomdb'],package_data={'atomdb':['native/linux-x64/libatomdb.so']},cmdclass={'bdist_wheel':LinuxWheel},python_requires='>=3.10')
''')
    run(sys.executable,"setup.py","bdist_wheel","--dist-dir",packages,cwd=wheel_src)
    # Remove our internally generated packaging scratch only.
    shutil.rmtree(wheel_src)
    # License texts from resolved published locked dependencies, not arbitrary directories.
    meta=json.loads(sp.check_output([o.cargo,"metadata","--offline","--locked","--features","server-pq","--format-version","1"],cwd=ROOT))
    lic=out/"third-party-licenses";lic.mkdir();inventory=[]
    for package in meta["packages"]:
        if package["source"] is None:continue
        name=package["name"]+"-"+package["version"];inventory.append(f"{name}: {package.get('license') or package.get('license_file') or 'see package files'}")
        src=P(package["manifest_path"]).parent
        for item in src.iterdir():
            if item.is_file() and not item.is_symlink() and any(item.name.lower().startswith(k) for k in ("license","copying","notice","copyright")):
                copy(item,lic/name/item.name)
    (lic/"DEPENDENCY-LICENSES.txt").write_text("\n".join(inventory)+"\n")
    (out/"use-linux-sdk.sh").write_text('''# Source this from bash: source ./use-linux-sdk.sh
ATOMDB_SDK_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export ATOMDB_NATIVE_LIBRARY="$ATOMDB_SDK_ROOT/native/linux-x64/libatomdb.so"
export LD_LIBRARY_PATH="$ATOMDB_SDK_ROOT/native/linux-x64${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CGO_LDFLAGS="-L$ATOMDB_SDK_ROOT/native/linux-x64 ${CGO_LDFLAGS:-}"
export PYTHONPATH="$ATOMDB_SDK_ROOT/sdk/python${PYTHONPATH:+:$PYTHONPATH}"
export ATOMDB_SDK_ROOT
''')
    hashes=[]
    for f in sorted(out.rglob("*")):
        if f.is_file():
            with f.open("rb") as stream:h=hashlib.file_digest(stream,"sha256").hexdigest()
            hashes.append(f"{h}  {f.relative_to(out)}")
    (out/"CHECKSUMS.sha256").write_text("\n".join(hashes)+"\n")
    print("Developer SDK staged",out)
if __name__=="__main__":main()
