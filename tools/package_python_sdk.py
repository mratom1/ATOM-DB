#!/usr/bin/env python3
"""Build and validate a native-host Python wheel, no upload or credentials."""
import argparse
import base64
import csv
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import shutil
import tempfile
import tomllib
import zipfile

from package_embedded_sdk import add_licenses, platform_files
from product_version import product_version

ROOT = Path(__file__).resolve().parents[1]


def wheel_tag(system, arch, native):
    if system == "linux":
        # A native Linux wheel is NOT manylinux. CI uses auditwheel repair separately.
        return "linux_" + ("x86_64" if arch == "x64" else "aarch64")
    if system == "windows":
        return "win_" + ("amd64" if arch == "x64" else "arm64")
    # Verify deployment minimum encoded by the actual Mach-O binary, rather than host version.
    commands = subprocess.check_output(["otool", "-l", str(native)], text=True)
    minima = re.findall(r"\bminos (\d+\.\d+(?:\.\d+)?)", commands)
    if not minima:
        minima = re.findall(r"LC_VERSION_MIN_MACOSX\s+cmdsize \d+\s+version (\d+\.\d+(?:\.\d+)?)", commands)
    if not minima:
        raise RuntimeError("cannot determine actual Mach-O deployment target")
    major, minor, *_ = max(tuple(map(int, x.split("."))) for x in minima)
    if arch == "arm64" and major < 11:
        raise RuntimeError("invalid macOS arm64 deployment minimum")
    # macOS >=11 tags have minor 0, so only accept a binary actually built for .0.
    if major >= 11 and minor != 0:
        major, minor = major + 1, 0
    return f"macosx_{major}_{minor}_" + ("x86_64" if arch == "x64" else "arm64")


def digest(data):
    return base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b"=").decode("ascii")


def write_wheel(path, entries, dist_info):
    records = io.StringIO(newline="")
    writer = csv.writer(records, lineterminator="\n")
    for name, data in sorted(entries.items()):
        writer.writerow((name, "sha256=" + digest(data), len(data)))
    record = dist_info + "/RECORD"
    writer.writerow((record, "", ""))
    with zipfile.ZipFile(path, "x", compression=zipfile.ZIP_DEFLATED) as z:
        for name, data in sorted(entries.items()):
            z.writestr(name, data)
        z.writestr(record, records.getvalue())
    with zipfile.ZipFile(path) as z:
        if z.testzip() is not None:
            raise RuntimeError("wheel archive failed CRC validation")
        if set(z.namelist()) != set(entries) | {record}:
            raise RuntimeError("wheel member mismatch")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--target-dir", type=Path, default=ROOT / "target/release")
    p.add_argument("--output", type=Path, required=True)
    p.add_argument("--commit", required=True)
    p.add_argument("--license-inventory", type=Path, help="verified native release third-party-licenses directory (prebuilt binary only)")
    p.add_argument("--build-native", action="store_true",
                   help="build exact source in release mode using Rust 1.90; otherwise consume matching native binary")
    args = p.parse_args()
    if not re.fullmatch(r"[0-9a-f]{40}", args.commit):
        p.error("exact lowercase commit SHA required")
    cargo_env = dict(os.environ)
    cargo_env.setdefault("RUSTUP_TOOLCHAIN", "1.90.0")
    os.environ.setdefault("RUSTUP_TOOLCHAIN", cargo_env["RUSTUP_TOOLCHAIN"])
    system, arch, _, name, _, _ = platform_files()
    if args.build_native and args.license_inventory:
        p.error("native builds collect their own dependency notices")
    if not args.license_inventory:
        expected = {("linux","x64"):"x86_64-unknown-linux-gnu", ("linux","arm64"):"aarch64-unknown-linux-gnu",
                    ("windows","x64"):"x86_64-pc-windows-msvc", ("windows","arm64"):"aarch64-pc-windows-msvc",
                    ("darwin","x64"):"x86_64-apple-darwin", ("darwin","arm64"):"aarch64-apple-darwin"}[(system,arch)]
        info = subprocess.check_output(["rustc","-vV"], env=cargo_env, text=True)
        if f"host: {expected}" not in info.splitlines():
            raise RuntimeError(f"Rust native host mismatch: expected {expected}")
    if args.build_native:
        subprocess.run(["cargo", "fetch", "--locked"], cwd=ROOT, env=cargo_env, check=True)
        subprocess.run(["cargo", "build", "--release", "--locked", "--offline", "--features", "pq-identity,experimental-relational-lz4", "--lib"],
                       cwd=ROOT, env=cargo_env, check=True)
    system, arch, _, name, _, _ = platform_files()
    native = args.target_dir.resolve() / name
    if not native.is_file() or native.is_symlink():
        raise ValueError(f"missing or unsafe native binary: {native}")
    # Fail early if the supplied library cannot be loaded on this native runner.
    import ctypes
    lib = ctypes.CDLL(str(native))
    lib.atomdb_abi_version.restype = ctypes.c_uint32
    if lib.atomdb_abi_version() != 1:
        raise ValueError("native ABI mismatch")
    lib.atomdb_pq_owner_capability.restype = ctypes.c_uint32
    if lib.atomdb_pq_owner_capability() != 3:
        raise ValueError("mandatory embedded PQ capability required")
    lib.atomdb_pq_compression_capability.restype = ctypes.c_uint32
    if lib.atomdb_pq_compression_capability() != 1:
        raise ValueError("mandatory adaptive relational PQ capability required for 0.4.2")
    tag = wheel_tag(system, arch, native)
    metadata = tomllib.loads((ROOT/'sdk/python/pyproject.toml').read_text(encoding='utf-8'))['project']
    version=product_version()
    if metadata['name'] != 'atomdb-sdk' or metadata['version'] != version:
        raise ValueError('registry SDK version mismatch')
    dist = f"atomdb_sdk-{version}.dist-info"
    entries = {
        "atomdb.py": (ROOT/"sdk/python/atomdb.py").read_bytes(),
        f"atomdb_native/{system}-{arch}/{name}": native.read_bytes(),
        f"{dist}/licenses/LICENSE": (ROOT/"LICENSE").read_bytes(),
        f"{dist}/licenses/NOTICE": (ROOT/"NOTICE").read_bytes(),
        "atomdb_native/BUILD.json": json.dumps({
            "commit":args.commit, "version":version, "abi":1, "platform":tag,
            "pre_repair_native_sha256":hashlib.sha256(native.read_bytes()).hexdigest(),
            "scope":"embedded native preview", "pq_owner_capability":3, "pq_compression_capability":1
        }, indent=2).encode("utf-8"),
        f"{dist}/WHEEL": f"Wheel-Version: 1.0\nGenerator: atomdb-wheel-packager 1\nRoot-Is-Purelib: false\nTag: py3-none-{tag}\n".encode(),
    }
    with tempfile.TemporaryDirectory(prefix="atomdb-license-") as temp:
        stage = Path(temp)
        if args.license_inventory:
            inventory = args.license_inventory.resolve()
            if not inventory.is_dir() or not (inventory/"DEPENDENCY-LICENSES.txt").is_file():
                raise ValueError("verified dependency license inventory directory required")
            if any(file.is_symlink() for file in inventory.rglob("*")):
                raise ValueError("unsafe symlink in dependency license inventory")
            shutil.copytree(inventory, stage/"third-party-licenses")
        else:
            add_licenses(stage, "cargo", "pq-identity")
        notices = list((stage/"third-party-licenses").rglob("*"))
        for notice in notices:
            if notice.is_file():
                entries[f"{dist}/licenses/{notice.relative_to(stage).as_posix()}"] = notice.read_bytes()
        if not any(name.endswith("DEPENDENCY-LICENSES.txt") for name in entries):
            raise RuntimeError("missing dependency license inventory")
    license_paths = sorted(name.split("/licenses/",1)[1] for name in entries if "/licenses/" in name)
    headers = (f"Metadata-Version: 2.4\nName: atomdb-sdk\nVersion: {version}\n"
               "Summary: ATOM DB native embedded developer preview\nRequires-Python: >=3.10\n"
               "License-Expression: Apache-2.0\n"
               "Description-Content-Type: text/markdown\n"
               "Classifier: Development Status :: 3 - Alpha\n"
               "Classifier: Programming Language :: Python :: 3\n"
               "Project-URL: Source, https://github.com/mratom1/ATOM-DB\n")
    headers += "".join("License-File: " + path + "\n" for path in license_paths)
    entries[f"{dist}/METADATA"] = (headers+"\n").encode() + (ROOT/"sdk/python/README.md").read_bytes()
    args.output.mkdir(parents=True, exist_ok=True)
    path = args.output / f"atomdb_sdk-{version}-py3-none-{tag}.whl"
    write_wheel(path, entries, dist)
    print(path)
    print("BUILD COMPLETE; consumer install/runtimes are separate verification.")


if __name__ == "__main__":
    main()
