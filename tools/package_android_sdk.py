#!/usr/bin/env python3
"""Build an embedded Android AAR and a disposable smoke APK consuming that AAR.
Requires Linux x86_64, JDK 17+, Rust 1.90 and preinstalled Android SDK/NDK.
No device access, dependency downloads outside cargo, or production signing."""
import argparse
import hashlib
import json
import os
import re
from pathlib import Path
import shutil
import subprocess
import zipfile

from product_version import product_version
ROOT = Path(__file__).resolve().parents[1]
ABIS = {"arm64-v8a": ("aarch64-linux-android", "AArch64"),
        "x86_64": ("x86_64-linux-android", "Advanced Micro Devices X86-64")}
PACKAGE = "org.mratom.atomdbqa.runtime61116092"


def run(*args, env=None):
    subprocess.run([str(arg) for arg in args], cwd=ROOT, env=env, check=True)


def archive(path, entries):
    # Cargo registry notice files may have a pre-1980 mtime; only ZIP metadata is clamped.
    with zipfile.ZipFile(path, "x", compression=zipfile.ZIP_DEFLATED, strict_timestamps=False) as z:
        for name, value in sorted(entries.items()):
            if isinstance(value, Path):
                z.write(value, name)
            else:
                z.writestr(name, value)
    with zipfile.ZipFile(path) as z:
        if z.testzip() is not None or set(z.namelist()) != set(entries):
            raise RuntimeError(f"invalid archive {path}")


def add_licenses(entries):
    """Ship the project license plus the two Android native-target dependency notices."""
    entries["META-INF/atomdb/LICENSE"] = ROOT / "LICENSE"
    entries["META-INF/atomdb/NOTICE"] = ROOT / "NOTICE"
    deps = {}
    for triple, _ in ABIS.values():
        meta = json.loads(subprocess.check_output(
            ["cargo", "+1.90.0", "metadata", "--offline", "--locked",
             "--no-default-features", "--features", "pq-identity,experimental-relational-lz4", "--filter-platform", triple, "--format-version", "1"], cwd=ROOT))
        deps.update((p["id"], p) for p in meta["packages"] if p["source"] is not None)
    inventory = []
    for pkg in deps.values():
        label = f"{pkg['name']}-{pkg['version']}"
        src = Path(pkg["manifest_path"]).parent
        inventory.append(f"{label}: {pkg.get('license') or pkg.get('license_file') or 'see package files'}")
        for item in sorted(src.iterdir()):
            if item.is_file() and not item.is_symlink() and item.name.lower().startswith(("license", "copying", "notice", "copyright")):
                entries[f"META-INF/atomdb/third-party-licenses/{label}/{item.name}"] = item
        if pkg.get("license_file"):
            item = (src / pkg["license_file"]).resolve()
            if item.is_file() and item.is_relative_to(src.resolve()):
                entries[f"META-INF/atomdb/third-party-licenses/{label}/{item.name}"] = item
    entries["META-INF/atomdb/DEPENDENCY-LICENSES.txt"] = ("\n".join(sorted(inventory)) + "\n").encode("utf-8")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--sdk", type=Path, default=os.environ.get("ANDROID_HOME"))
    p.add_argument("--ndk-version", default="28.2.13676358")
    p.add_argument("--build-tools", default="36.0.0")
    p.add_argument("--compile-api", type=int, default=36)
    p.add_argument("--output", type=Path, required=True)
    p.add_argument("--commit", required=True)
    args = p.parse_args()
    if not re.fullmatch(r"[0-9a-f]{40}", args.commit):
        p.error("exact Git source commit required")
    version=product_version()
    if not args.sdk:
        p.error("--sdk or ANDROID_HOME required")
    sdk = args.sdk.resolve()
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=False)
    work = out / "work"
    work.mkdir()
    ndk = sdk / "ndk" / args.ndk_version / "toolchains/llvm/prebuilt/linux-x86_64/bin"
    bt = sdk / "build-tools" / args.build_tools
    android_jar = sdk / "platforms" / f"android-{args.compile_api}" / "android.jar"
    min_api = 23
    cargo_dir = work / "target"
    java_dir = work / "classes"
    java_dir.mkdir()
    run("javac", "--release", "8", "-encoding", "UTF-8", "-Xlint:all,-options", "-Werror",
        "-d", java_dir, ROOT / "sdk/android/java/com/atomdb/AtomDatabase.java")
    classjar = work / "classes.jar"
    run("jar", "cf", classjar, "-C", java_dir, ".")
    entries = {
        "AndroidManifest.xml": b'<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="com.atomdb"><uses-sdk android:minSdkVersion="23"/></manifest>\n',
        "classes.jar": classjar,
        "R.txt": b"",
        "proguard.txt": ROOT / "sdk/android/consumer-rules.pro",
    }
    for abi, (triple, machine) in ABIS.items():
        env = dict(os.environ, CARGO_TARGET_DIR=str(cargo_dir))
        clang = ndk / f"{triple}{min_api}-clang"
        env[f"CARGO_TARGET_{triple.upper().replace('-', '_')}_LINKER"] = str(clang)
        env[f"AR_{triple.replace('-', '_')}"] = str(ndk / "llvm-ar")
        env[f"CC_{triple.replace('-', '_')}"] = str(clang)
        env["ANDROID_NDK_HOME"] = str(sdk / "ndk" / args.ndk_version)
        env["ANDROID_NDK_ROOT"] = env["ANDROID_NDK_HOME"]
        env["ANDROID_NDK"] = env["ANDROID_NDK_HOME"]
        env["ANDROID_PLATFORM"] = f"android-{min_api}"
        run("cargo", "+1.90.0", "build", "--release", "--locked", "--no-default-features",
            "--features", "pq-identity,experimental-relational-lz4", "--lib", "--target", triple, env=env)
        libdir = work / abi
        libdir.mkdir()
        core = libdir / "libatomdb.so"
        shutil.copyfile(cargo_dir / triple / "release/libatomdb.so", core)
        bridge = libdir / "libatomdb_jni.so"
        run(clang, "-std=c11", "-fPIC", "-shared", "-O2", "-Wall", "-Wextra", "-Werror",
            "-Wl,--no-undefined", "-Wl,-soname,libatomdb_jni.so", f"-I{ROOT / 'include'}",
            ROOT / "sdk/android/native/atomdb_jni.c", f"-L{libdir}", "-latomdb", "-o", bridge)
        for so in (core, bridge):
            result = subprocess.check_output([str(ndk / "llvm-readelf"), "-h", "-d", str(so)], text=True)
            print(result, flush=True)
            if machine not in result or "ELF64" not in result:
                raise RuntimeError(f"wrong architecture in {so}")
            if so == bridge and "libatomdb.so" not in result:
                raise RuntimeError("JNI wrapper does not depend on native engine")
            entries[f"jni/{abi}/{so.name}"] = so
    add_licenses(entries)
    entries["META-INF/atomdb/BUILD.json"]=json.dumps({"project":"ATOM DB","version":version,"commit":args.commit,"abi":1,"platform":"android","abis":sorted(ABIS),"pq_owner_capability":3,"expected_pq_compression_capability":1,"scope":"embedded native SDK"},indent=2).encode("utf-8")
    aar = out / f"atomdb-android-{version}.aar"
    archive(aar, entries)
    # Build a real consuming app solely from the packaged classes.jar and .so files.
    consumer = work / "consumer"
    with zipfile.ZipFile(aar) as z:
        z.extractall(consumer)
    smoke = ROOT / "tools/qa/android_runtime_smoke_app"
    native = consumer / "jni/x86_64"
    run(ndk / f"x86_64-linux-android{min_api}-clang", "-std=c11", "-fPIC", "-shared",
        "-O2", "-Wall", "-Wextra", "-Werror", "-Wl,--no-undefined",
        "-Wl,-soname,libatomdb_qa_caps.so", f"-I{ROOT / 'include'}",
        smoke / "native/qa_caps.c", f"-L{native}", "-latomdb", "-o", native / "libatomdb_qa_caps.so")
    appclasses = work / "appclasses"
    appclasses.mkdir()
    run("javac", "--release", "8", "-encoding", "UTF-8",
        "-classpath", f"{android_jar}{os.pathsep}{consumer / 'classes.jar'}", "-d", appclasses,
        smoke / "src/org/mratom/atomdbqa/runtime61116092/MainActivity.java")
    appjar = work / "appclasses.jar"
    run("jar", "cf", appjar, "-C", appclasses, ".")
    dex = work / "dex"
    dex.mkdir()
    run(bt / "d8", "--min-api", min_api, "--lib", android_jar, "--output", dex,
        consumer / "classes.jar", appjar)
    base = work / "unsigned.apk"
    run(bt / "aapt2", "link", "-o", base, "--manifest", smoke / "AndroidManifest.xml",
        "-I", android_jar, "--min-sdk-version", min_api, "--target-sdk-version", args.compile_api)
    with zipfile.ZipFile(base, "a", compression=zipfile.ZIP_STORED) as z:
        for f in sorted(dex.glob("classes*.dex")):
            z.write(f, f.name)
        for f in sorted(native.glob("*.so")):
            z.write(f, "lib/x86_64/" + f.name)
        for name in sorted(n for n in entries if n.startswith("META-INF/atomdb/")):
            z.write(consumer / name, name)
    aligned = work / "aligned.apk"
    apk = out / "atomdb-android-smoke-qa.apk"
    run(bt / "zipalign", "-P", "16", "-f", "4", base, aligned)
    ks = work / "disposable.jks"
    run("keytool", "-genkeypair", "-noprompt", "-keystore", ks, "-storetype", "JKS",
        "-storepass", "atomdbqa", "-keypass", "atomdbqa", "-alias", "atomdbqa",
        "-dname", "CN=Disposable ATOM DB QA", "-keyalg", "RSA", "-keysize", "2048", "-validity", "365")
    run(bt / "apksigner", "sign", "--ks", ks, "--ks-key-alias", "atomdbqa",
        "--ks-pass", "pass:atomdbqa", "--key-pass", "pass:atomdbqa", "--out", apk, aligned)
    run(bt / "apksigner", "verify", "--verbose", "--print-certs", apk)
    with (out / "SHA256SUMS").open("x") as report:
        for f in (aar, apk):
            with f.open("rb") as data:
                report.write(f"{hashlib.file_digest(data, 'sha256').hexdigest()}  {f.name}\n")
    (out / "ANDROID-INTEGRATION.txt").write_text(
        f"ATOM DB {version} offline embedded SDK candidate with mandatory owner PQ capability (min API 23, arm64-v8a and x86_64).\n"
        f"Gradle: implementation(files(\"libs/atomdb-android-{version}.aar\"))\n"
        "Import com.atomdb.AtomDatabase; use app filesDir and Java/Kotlin API.\n"
        "QA APK is disposable, self-signed, x86_64 only; not for production.\n"
        "A build is not runtime evidence: consult the CI runtime log.\n",
        encoding="utf-8")
    print("BUILD_COMPLETE; emulator runtime not performed by this script.")


if __name__ == "__main__":
    main()
