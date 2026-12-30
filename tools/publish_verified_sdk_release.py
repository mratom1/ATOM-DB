#!/usr/bin/env python3
"""Publish a single, approved Apache-2.0 developer preview from verified CI artifacts.
Only explicit manifest release IDs are retired, and only after new assets are
published, downloaded again and verified byte-for-byte. Never deletes tags.
"""
from __future__ import annotations
import argparse, hashlib, json, os, re, shutil, subprocess, tarfile, tempfile, zipfile
from pathlib import Path, PurePosixPath
from verified_ci_artifact import fetch_artifact_zip

ROOT = Path(__file__).resolve().parents[1]
REPO = "mratom1/ATOM-DB"
SHA = re.compile(r"[a-f0-9]{40}\Z")
DIGEST = re.compile(r"[a-f0-9]{64}\Z")
PLATFORMS = {"windows-x64","windows-arm64","linux-x64","linux-arm64","macos-x64","macos-arm64","android","ios"}
# Explicitly approved release entries; preserve the corresponding Git refs.
RETIRE = {498386113:"sdk-0.4.0-pitr-mvcc-router-20261226",
          498289525:"sdk-0.4.0-managed-durable-20261226",
          498258852:"sdk-0.4.0-hardening-20261226",
          498231235:"sdk-0.4.0-dev-20261226"}

def need(condition, message):
    if not condition:
        raise ValueError(message)

def sha256(p):
    with p.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()

def bytes_sha(b):
    return hashlib.sha256(b).hexdigest()

def same_notice(a,b):
    # Windows checkout may normalize text to CRLF; exact archive bytes are still SHA-verified.
    return a.replace(b"\r\n",b"\n")==b.replace(b"\r\n",b"\n")

def safe_name(name):
    p = PurePosixPath(name)
    need(not p.is_absolute() and bool(p.parts) and ".." not in p.parts and "\\" not in name, f"unsafe archive path: {name}")
    return p

def gh(*args):
    p = subprocess.run(["gh", *map(str,args)], text=True, capture_output=True)
    if p.returncode:
        raise RuntimeError(f"gh {args[0]} failed: {p.stderr.strip()}")
    return p.stdout

def api(endpoint, *args):
    raw = gh("api", f"repos/{REPO}/{endpoint}", *args)
    return json.loads(raw) if raw.strip() else None

def verify_checksum_text(text, read, actual):
    found = {}
    for line in text.splitlines():
        h, n = line.split(maxsplit=1); n = n.lstrip("*")
        safe_name(n)
        need(bool(DIGEST.fullmatch(h)) and n not in found, f"invalid checksum {n}")
        need(bytes_sha(read(n)) == h, f"checksum mismatch: {n}")
        found[n] = h
    need(set(found) == set(actual), "checksum inventory does not exactly cover package")
    return found

def validate_native_archive(p, platform, source, license_bytes, notice_bytes, version="0.4.0"):
    if p.suffix == ".zip":
        f = zipfile.ZipFile(p)
        names = [i.filename for i in f.infolist() if not i.is_dir()]
        need(not any((i.external_attr >> 16) & 0o170000 == 0o120000 for i in f.infolist()), "symlink in SDK")
        read = f.read
    else:
        f = tarfile.open(p, "r:gz")
        members = f.getmembers()
        need(all(x.isfile() or x.isdir() for x in members), "unexpected tar entry type")
        names = [x.name for x in members if x.isfile()]
        read = lambda n: f.extractfile(n).read()
    with f:
        for n in names: safe_name(n)
        need(len(names)==len(set(names)), "duplicate package names")
        roots = {PurePosixPath(n).parts[0] for n in names}
        need(len(roots)==1, "SDK must have one root")
        root = roots.pop()
        rel = {n[len(root)+1:] for n in names}
        def r(n): return read(root+"/"+n)
        meta = json.loads(r("PACKAGE.json"))
        need(meta.get("commit")==source and meta.get("license")=="Apache-2.0" and meta.get("version")==version, "SDK source/version/license mismatch")
        if version=="0.4.1":
            expected_root=(f"atomdb-{version}-preview-ios-xcframework-{source[:7]}" if platform=="ios" else f"atomdb-{version}-preview-embedded-{platform}-{source[:7]}")
            need(root==expected_root and p.name.startswith(expected_root+".") and meta.get("pq_owner_capability")==3,"SDK product filename/PQ capability mismatch")
        need(same_notice(r("LICENSE"),license_bytes) and same_notice(r("NOTICE"),notice_bytes), "project notices mismatch")
        need("third-party-licenses/DEPENDENCY-LICENSES.txt" in rel, "missing dependency notices")
        verify_checksum_text(r("CHECKSUMS.sha256").decode(), r, rel-{"CHECKSUMS.sha256"})
        if platform=="ios":
            need(meta.get("platform")=="iOS" and set(meta.get("simulator_arch",[]))=={"arm64","x86_64"} and meta.get("device_arch")==["arm64"],"iOS slices mismatch")
            need(b"C ABI smoke passed" in r("SIMULATOR_TEST_RESULT.txt"),"missing simulator pass")
            need("AtomDB.xcframework/Info.plist" in rel,"missing XCFramework")
        else:
            os_name,arch=platform.split("-")
            need(meta.get("os")==os_name and meta.get("arch")==arch,"native package target mismatch")
            need(bool(r("PACKAGED_TEST_RESULT.txt").strip()),"missing packaged native test result")
            if version=="0.4.1":need(f"ATOM DB {version}".encode() in r("PACKAGED_TEST_RESULT.txt"),"missing compiled CLI version proof")
    return sha256(p),len(rel)

def check_android(p, runtime, run_id, license_bytes, notice_bytes, version="0.4.0", source=None):
    text = runtime.read_text()
    need(re.search(r"PASS run=ci_"+str(run_id)+r"_\d+ abi=x86_64 api=36\b",text), "Android runtime PASS not tied to this run")
    need("encrypted_relational_CRUD/reopen/wrong_password/wrong_key/u64_max/Myanmar/blob/savepoint=exact" in text,"Android encrypted relational test missing")
    with zipfile.ZipFile(p) as z:
        need(z.testzip() is None and len(z.namelist())==len(set(z.namelist())),"invalid Android AAR")
        for n in z.namelist():safe_name(n)
        need(z.read("META-INF/atomdb/LICENSE")==license_bytes and z.read("META-INF/atomdb/NOTICE")==notice_bytes,"AAR Apache notices absent")
        need(z.read("META-INF/atomdb/DEPENDENCY-LICENSES.txt").strip(),"AAR dependency inventory absent")
        if version=="0.4.1":
            build=json.loads(z.read("META-INF/atomdb/BUILD.json"))
            need(p.name==f"atomdb-android-{version}.aar" and build.get("version")==version and build.get("commit")==source and build.get("abi")==1 and build.get("platform")=="android" and build.get("pq_owner_capability")==3 and set(build.get("abis",[]))=={"arm64-v8a","x86_64"},"Android package source/version/ABI mismatch")
        for abi,machine in (("arm64-v8a",183),("x86_64",62)):
            for lib in ("libatomdb.so","libatomdb_jni.so"):
                data=z.read(f"jni/{abi}/{lib}")
                need(data[:6]==b"\x7fELF\x02\x01" and int.from_bytes(data[18:20],"little")==machine,f"wrong ELF machine {abi}/{lib}")
        need(bool(z.read("classes.jar")),"no Android API classes")
    return sha256(p)

def run_artifact(item, destination):
    run_id=item["run"]
    source=item["source"]
    need(isinstance(run_id,int) and bool(SHA.fullmatch(source)), "invalid pinned artifact run")
    result=api(f"actions/runs/{run_id}")
    need(result.get("head_sha")==source and result.get("head_branch")=="main" and result.get("event")=="push","artifact source run mismatch")
    jobs=api(f"actions/runs/{run_id}/jobs?per_page=100&filter=latest")["jobs"]
    eligible=[j for j in jobs if j["name"]==item["job"]]
    need(len(eligible)==1 and eligible[0]["conclusion"]=="success","required CI job did not pass")
    artifacts=api(f"actions/runs/{run_id}/artifacts?per_page=100")["artifacts"]
    a=[x for x in artifacts if x["name"]==item["artifact"] and not x["expired"]]
    need(len(a)==1 and a[0]["id"]==item["artifact_id"],"artifact identity mismatch")
    destination.mkdir()
    if "outer_sha256" in item:
        need(bool(DIGEST.fullmatch(item["outer_sha256"])) and a[0].get("digest")=="sha256:"+item["outer_sha256"],"raw CI artifact ZIP digest mismatch")
        fetch_artifact_zip(REPO,item["artifact_id"],item["outer_sha256"],destination)
    else:
        gh("run","download",run_id,"--repo",REPO,"--name",item["artifact"],"--dir",destination)
    return a[0]["id"]

def release_list():
    return api("releases?per_page=100")

def publish(manifest, temp):
    need(os.environ.get("GITHUB_REPOSITORY")==REPO and os.environ.get("GITHUB_REF")=="refs/heads/main","publish restricted to approved main repo")
    target=manifest["target"];tag=manifest["tag"]
    need(bool(SHA.fullmatch(target)) and tag in {"sdk-0.4.0-licensed-20261227", "sdk-0.4.0-cache-hotfix-20261229", "sdk-0.4.0-cache-hotfix-20261229-seven-platforms","sdk-0.4.1-licensed-20261230"},"unexpected approved release identity")
    partial=tag=="sdk-0.4.0-cache-hotfix-20261229-seven-platforms"
    hotfix=partial or tag=="sdk-0.4.0-cache-hotfix-20261229"
    unified=tag=="sdk-0.4.1-licensed-20261230"
    version=manifest.get("version","0.4.0")
    need(version==("0.4.1" if unified else "0.4.0"),"manifest product version mismatch")
    retire={} if hotfix or unified else RETIRE
    if hotfix:
        need(target=="995d2e1ef914b641730f87b899a8dfb44fe43bc1","unexpected hotfix target")
        need(all(it["source"]==target and (it["platform"]!="android" or it["runtime"]["source"]==target) for it in manifest["packages"]),"hotfix artifacts must use exact target")
    if unified:
        need(all(it["source"]==target and "outer_sha256" in it and (it["platform"]!="android" or (it["runtime"]["source"]==target and "outer_sha256" in it["runtime"])) for it in manifest["packages"]),"all 0.4.1 artifacts must carry exact release source and outer ZIP pins")
    required=PLATFORMS-{"macos-arm64"} if partial else PLATFORMS
    need(set(x["platform"] for x in manifest["packages"])==required and len(manifest["packages"])==len(required),"exact approved target packages required")
    need({int(x["id"]):x["tag"] for x in manifest["retire"]}==retire,"unexpected retirement manifest")
    # No native engine, SDK ABI or storage changes between the exact licensed source artifacts and target.
    def compare_source(source):
        if source==target:return
        diff=api(f"compare/{source}...{target}")
        need(diff.get("status") in ("ahead","identical"),"artifact source is not ancestor of release")
        changed={x["filename"] for x in diff.get("files",[])}
        allowed={"CHECKSUMS.sha256","tools/package_android_sdk.py","tools/package_apple_sdk.py","README.md","CURRENT_FEATURE_MATRIX.md","SDK_GUIDE.md","IMPLEMENTATION_STATUS.md","KNOWN_LIMITATIONS.md","TEST_REPORT_SDK.md","tools/publish_verified_sdk_release.py",".github/workflows/publish-verified-preview.yml"}
        need(changed<=allowed, f"source mismatch outside platform packaging/docs: {changed-allowed}")
    for s in {it["source"] for it in manifest["packages"]}:compare_source(s)
    staging=temp/"release-assets";staging.mkdir()
    inventory=[]
    license_bytes=(ROOT/"LICENSE").read_bytes();notice_bytes=(ROOT/"NOTICE").read_bytes()
    for it in manifest["packages"]:
        platform=it["platform"];d=temp/platform
        artifact_id=run_artifact(it,d)
        if platform=="android":
            sums=(d/"SHA256SUMS").read_text()
            aar_name=f"atomdb-android-{version}.aar" if unified else "atomdb-android.aar"
            verify_checksum_text(sums,lambda n:(d/n).read_bytes(),{aar_name,"atomdb-android-smoke-qa.apk"})
            log_dir=temp/"android-runtime"
            run_artifact(it["runtime"],log_dir)
            binary=d/aar_name
            digest=check_android(binary,log_dir/"runtime.log",it["run"],license_bytes,notice_bytes,version,it["source"])
            # QA APK is disposable x86_64 and intentionally not a release product.
            shutil.copy2(log_dir/"runtime.log",staging/"android-runtime.log")
            files=1
        else:
            archives=[p for p in d.iterdir() if p.name.endswith((".zip",".tar.gz"))]
            need(len(archives)==1,"unexpected archive list")
            binary=archives[0]
            expected=(d/(binary.name+".sha256")).read_text().split()
            need(expected==[sha256(binary),binary.name],"outer archive hash mismatch")
            digest,files=validate_native_archive(binary,platform,it["source"],license_bytes,notice_bytes,version)
        need(bool(DIGEST.fullmatch(it["sha256"])) and digest==it["sha256"],"independent pinned package digest mismatch")
        need(not (staging/binary.name).exists(),"asset name collision")
        shutil.copy2(binary,staging/binary.name)
        inventory.append({"platform":platform,"filename":binary.name,"bytes":binary.stat().st_size,"sha256":digest,"source":it["source"],"run":it["run"],"artifact":artifact_id,"verified_files":files})
    (staging/"LICENSE").write_bytes(license_bytes);(staging/"NOTICE").write_bytes(notice_bytes)
    release_manifest={"tag":tag,"target":target,"license":"Apache-2.0","packages":inventory,"missing_platforms":sorted(PLATFORMS-required)}
    if unified:release_manifest["version"]=version
    (staging/"RELEASE-MANIFEST.json").write_text(json.dumps(release_manifest,indent=2)+"\n")
    (staging/"SHA256SUMS").write_text("".join(f"{sha256(p)}  {p.name}\n" for p in sorted(staging.iterdir())))
    notes=temp/"notes.md"
    notes.write_text("""# ATOM DB 0.4.0 — licensed developer preview
Independent Rust engine. Apache-2.0; no compulsory account or internet for embedded use. This is an embedded SDK developer preview, not a full production-certified server, cluster or Studio distribution.

All release artifacts have passed their corresponding native package/consumer CI checks, with platform scope in RELEASE-MANIFEST.json. Android ARM64 is binary-built, x86_64 API36 emulator runtime verified. iOS simulator runtime verified; physical mobile devices and Apple/Google production distribution signing are not verified. Web/WASM offline storage is not a released runtime.

Download the native asset for your OS/CPU; verify SHA256SUMS before use. LICENSE, NOTICE and per-package dependency licenses apply. Core is free to use commercially under Apache-2.0. Optional paid tools/support/hosting are future offerings.

မြန်မာ။ Apache 2.0 အောက်ရှိ native SDK developer preview ဖြစ်သည်။ စစ်ဆေးထားသော OS/CPU package ကို ရွေး၍ SHA256SUMS စစ်ပါ။ Android x86_64 emulator၊ iOS simulator စစ်ဆေးချက်နှင့် desktop native package များကိုသာ အတည်ပြုထားသည်။ Android ARM64 ဖုန်းအစစ်၊ iOS ဖုန်းအစစ်နှင့် Web/WASM runtime မပြီးသေးပါ။ Commercial app တွင် license စည်းကမ်းအတိုင်း အခမဲ့အသုံးပြုနိုင်သည်။
""".replace("ATOM DB 0.4.0",f"ATOM DB {version}",1),encoding="utf-8")
    if unified:
        with notes.open("a",encoding="utf-8") as f:
            f.write("\nUnified 0.4.1 product metadata covers the compiled engine, CLI and native SDKs. ABI 1 and stored format/crypto schemas are unchanged. Previous 0.4.0 releases remain available. Registry package and Studio release status must be checked separately; these native assets contain no Studio or server installer.\n")
    if partial:
        with notes.open("a", encoding="utf-8") as f:
            f.write("\n**Seven-platform cache hotfix preview.** Apple Silicon embedded SDK packaging was repeatedly cancelled by GitHub Actions; this release does not include macOS ARM64. Separate Apple Silicon PQ runtime CI passed, but that is not an embedded package. The previous eight-platform preview remains available: https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.0-licensed-20261227. The npm and PyPI releases are unchanged.\n\nမြန်မာ။ ယခု hotfix တွင် platform ၇ ခုသာပါသည်။ macOS Apple Silicon embedded SDK build ကို GitHub က ပယ်ဖျက်ခဲ့၍ မပါသေးပါ။ ယခင် ၈ ခုပါ release ကို ဆက်လက်ရယူနိုင်ပါသည်။ npm/PyPI မပြောင်းလဲသေးပါ။\n")
    # A retry after publication can finish retirement, but cannot overwrite any asset.
    existing=[x for x in release_list() if x["tag_name"]==tag]
    need(len(existing)<=1,"duplicate release tag")
    if not existing:
        gh("release","create",tag,"--repo",REPO,"--target",target,"--draft","--prerelease","--title",("ATOM DB 0.4.0 — Seven-platform Cache Hotfix Preview" if partial else f"ATOM DB {version} — Apache-2.0 Native SDK Preview"),"--notes-file",notes,*sorted(staging.iterdir()))
    current=[x for x in release_list() if x["tag_name"]==tag]
    need(len(current)==1 and current[0]["prerelease"],"new release absent or not preview")
    actual={x["name"]:x for x in current[0]["assets"]}
    expected={p.name:p for p in staging.iterdir()}
    need(set(actual)==set(expected),"release asset-list mismatch; old releases preserved")
    for n,p in expected.items():
        a=actual[n];need(a["size"]==p.stat().st_size and a["state"]=="uploaded","asset size/state mismatch")
        if a.get("digest"):need(a["digest"]=="sha256:"+sha256(p),"server asset digest mismatch")
    # Re-download actual uploaded assets including checksums before publication.
    verified=temp/"release-readback";verified.mkdir()
    gh("release","download",tag,"--repo",REPO,"--dir",verified,"--pattern","*")
    need({p.name for p in verified.iterdir()}==set(expected),"release readback inventory mismatch")
    for n,p in expected.items():need(sha256(verified/n)==sha256(p),"release readback checksum mismatch")
    if current[0]["draft"]:
        gh("release","edit",tag,"--repo",REPO,"--draft=false","--prerelease")
    current=[x for x in release_list() if x["tag_name"]==tag]
    need(len(current)==1 and not current[0]["draft"] and current[0]["prerelease"],"release not published")
    ref=api(f"git/ref/tags/{tag}")["object"]
    if ref["type"]=="tag":ref=api(f"git/tags/{ref['sha']}")["object"]
    need(ref["type"]=="commit" and ref["sha"]==target,"release tag not pinned to approved source")
    # Only remove exact approved old release objects, not their corresponding Git tags.
    for old in release_list():
        if old["id"] in retire:
            need(old["tag_name"]==retire[old["id"]],"retirement identity mismatch")
            api(f"releases/{old['id']}","--method","DELETE")
    final=release_list()
    need(not any(x["id"] in retire for x in final),"old releases still visible")
    need(any(x["tag_name"]==tag and not x["draft"] for x in final),"new release missing")
    print(f"Published and readback-verified: https://github.com/{REPO}/releases/tag/{tag}")

if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("manifest",type=Path)
    args=parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="atomdb-release-") as d:
        publish(json.loads(args.manifest.read_text()),Path(d))
