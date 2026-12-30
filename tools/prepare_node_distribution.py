#!/usr/bin/env python3
"""Prepare pinned, exact six-platform native npm distribution; never publishes."""
import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import tarfile
import tempfile
from pathlib import Path, PurePosixPath

from verified_ci_artifact import fetch_artifact_zip
from assemble_node_sdk import EXPECTED, LIB, SHARED, verify_tarball
from package_node_sdk import (
    checked, npm_command, npm_environment, prepare_trust, reject_casefold_collisions,
    verify_after_install, verify_generated_package,
)

ROOT = Path(__file__).resolve().parents[1]
REPO = "mratom1/ATOM-DB"
PROJECT = "@mratom/atomdb"
from product_version import product_version
VERSION = product_version()
DIGEST = re.compile(r"[0-9a-f]{64}\Z")
SOURCE = re.compile(r"[0-9a-f]{40}\Z")
PLATFORMS = {"-".join(v) for v in EXPECTED}
MARKERS = (
    "NODE SDK: real encrypted create",
    "NODE SDK: offline npm consumer import and embedded-only remote gate passed",
    "NODE PQ-ONLY: native atomic/rollback/generation, exact reopen, ML-KEM owner rotation and downgrade denial PASS",
    "NODE SDK real adaptive PQ create, exact row, anchor reopen PASS",
)


def need(ok, message):
    if not ok:
        raise ValueError(message)


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def gh(*args):
    return subprocess.run(["gh", *map(str, args)], check=True, text=True, capture_output=True).stdout


def api(path):
    return json.loads(gh("api", f"repos/{REPO}/{path}"))


def verify_report(path):
    result = path.read_text(encoding="utf-8")
    need(all(marker in result for marker in MARKERS), "Missing actual native consumer/PQ test markers")


def check_manifest(m):
    need(m.get("project") == PROJECT and m.get("version") == VERSION and
         isinstance(m.get("source"), str) and SOURCE.fullmatch(m["source"]), "Unexpected registry identity")
    need(isinstance(m.get("run"), int) and m["run"] > 0, "Pin the exact CI run")
    native = m["native"]
    need(isinstance(native, list) and len(native) == 6 and {p["platform"] for p in native} == PLATFORMS,
         "All six native platforms required")
    all_entries = native + [m["universal"]]
    allowed_jobs = set()
    for e in all_entries:
        need(isinstance(e.get("artifact_id"), int) and e["artifact_id"] > 0,
             "Pin actual CI artifact IDs")
        need(isinstance(e.get("sha256"), str) and DIGEST.fullmatch(e["sha256"]), "Pin exact tarball SHA")
        need(isinstance(e.get("outer_sha256"), str) and DIGEST.fullmatch(e["outer_sha256"]), "Pin actual raw CI artifact ZIP SHA")
        need(isinstance(e.get("job"), str) and e["job"] not in allowed_jobs,
             "Pin unique CI job names")
        allowed_jobs.add(e["job"])
        need(isinstance(e.get("artifact"), str) and e["artifact"].endswith(m["source"]),
             "Artifact name must carry exact source commit")
        platform = e.get("platform")
        expected = f"atomdb-embedded-{VERSION}-{platform or 'universal'}-{m['source'][:7]}.tgz"
        need(e.get("filename") == expected, "Unexpected SDK tarball filename")
    need(m["universal"].get("job") == "universal" and "platform" not in m["universal"],
         "Universal assembly job required")


def check_ci(m):
    run = api(f"actions/runs/{m['run']}")
    need(run["head_sha"] == m["source"] and run["head_branch"] == "main" and
         run["event"] == "push" and run.get("name") == "ATOM DB Node native package validation",
         "CI run source/branch/workflow mismatch")
    jobs = api(f"actions/runs/{m['run']}/jobs?per_page=100&filter=latest")["jobs"]
    artifacts = api(f"actions/runs/{m['run']}/artifacts?per_page=100")["artifacts"]
    for e in m["native"] + [m["universal"]]:
        job = [j for j in jobs if j["name"] == e["job"]]
        need(len(job) == 1 and job[0]["conclusion"] == "success", "Required native CI job not successful")
        matches = [a for a in artifacts if a["name"] == e["artifact"] and
                   a["id"] == e["artifact_id"] and not a["expired"] and a.get("digest")=="sha256:"+e["outer_sha256"]]
        need(len(matches) == 1, "Exact CI artifact missing or expired")


def download(m, e, folder):
    folder.mkdir()
    fetch_artifact_zip(REPO,e["artifact_id"],e["outer_sha256"],folder)
    pack = folder / e["filename"]
    need({p.name for p in folder.iterdir()} ==
         {pack.name, pack.name + ".sha256", "PACKAGED_NODE_TEST_RESULT.txt"}, "Unexpected CI artifact inventory")
    need(sha(pack) == e["sha256"], "Pinned tarball digest mismatch")
    need((folder / (pack.name + ".sha256")).read_text().split() == [e["sha256"], pack.name],
         "CI tarball checksum mismatch")
    verify_report(folder / "PACKAGED_NODE_TEST_RESULT.txt")
    return pack


def verify_universal(pack, destination, source, native_hashes):
    with tarfile.open(pack, "r:gz") as archive:
        members = archive.getmembers()
        names = [m.name for m in members]
        need(len(set(names)) == len(names), "Duplicate universal package members")
        reject_casefold_collisions(names)
        for m in members:
            p = PurePosixPath(m.name)
            need(not p.is_absolute() and p.parts and p.parts[0] == "package" and
                 ".." not in p.parts and "\\" not in m.name and (m.isfile() or m.isdir()),
                 "Unsafe universal archive member")
        archive.extractall(destination, members=members, filter="data")
    stage = destination / "package"
    proof = verify_generated_package(stage, pack)
    metadata = json.loads((stage / "package.json").read_text())
    build = json.loads((stage / "ATOMDB-PACKAGE.json").read_text())
    need(metadata.get("name") == PROJECT and metadata.get("version") == VERSION and
         metadata.get("license") == "Apache-2.0" and metadata.get("private") is False and
         metadata.get("publishConfig") == {"access": "public"} and metadata.get("scripts") == {} and
         not any(metadata.get(k) for k in ("dependencies", "optionalDependencies", "devDependencies")),
         "Universal npm metadata not publishable or unexpected dependencies")
    need(metadata.get("repository", {}).get("url") == "https://github.com/mratom1/ATOM-DB",
         "npm Trusted Publisher repository metadata mismatch")
    need(set(metadata.get("os", [])) == {v[0] for v in EXPECTED} and
         set(metadata.get("cpu", [])) == {v[1] for v in EXPECTED}, "Universal target metadata mismatch")
    need(build.get("commit") == source and build.get("version") == VERSION and build.get("napi") == 8 and
         set(build.get("platforms", [])) == PLATFORMS and
         build.get("source_tarball_sha256") == native_hashes and
         build.get("publication_metadata_enabled") is True and
         build.get("scope", "").startswith("embedded only;"), "Universal source/native artifact identity mismatch")
    files = {p.relative_to(stage).as_posix() for p in stage.rglob("*") if p.is_file()}
    natives = {f"native/{os_}-{arch}/{name}" for os_, arch in EXPECTED for name in ("atomdb.node", LIB[os_])}
    need({n for n in files if n.startswith("native/")} == natives, "Missing or unexpected native library")
    need(not (files - set(SHARED) - {"package.json", "PACKAGED-MANIFEST.json", "ATOMDB-PACKAGE.json",
                                    "CHECKSUMS.sha256"} - natives -
              {n for n in files if n.startswith("third-party-licenses/")}), "Unexpected package file")
    for notice in ("LICENSE", "NOTICE"):
        need((stage / notice).read_bytes().replace(b"\r\n", b"\n") ==
             (ROOT / notice).read_bytes().replace(b"\r\n", b"\n"), "Project license/notice mismatch")
    need((stage/"third-party-licenses/DEPENDENCY-LICENSES.txt").is_file(), "Dependency license inventory missing")
    return stage, proof


def prepare(manifest, approval, output):
    m = json.loads(manifest.read_text())
    check_manifest(m)
    approved = json.loads(approval.read_text())
    need(approved == {"project": PROJECT, "version": VERSION, "manifest_sha256": sha(manifest), "publish": True},
         "Explicit pinned maintainer approval missing")
    check_ci(m)
    output.mkdir(parents=True, exist_ok=False)
    dist = output / "dist"
    dist.mkdir()
    with tempfile.TemporaryDirectory(prefix="atomdb-npm-registry-") as temp:
        work = Path(temp)
        native_hashes = {}
        for e in m["native"]:
            pack = download(m, e, work / e["platform"])
            checked_platform, _, _, _, _ = verify_tarball(pack, work / (e["platform"]+"-extracted"), m["source"])
            digest = sha(pack)
            need("-".join(checked_platform) == e["platform"] and digest == e["sha256"], "Native package target mismatch")
            native_hashes[e["platform"]] = digest
        pack = download(m, m["universal"], work / "universal")
        stage, proof = verify_universal(pack, work / "universal-extracted", m["source"], native_hashes)
        # Independent clean, offline installation from the exact downloaded public tarball.
        proof2, inventory = prepare_trust(stage, pack, work)
        need(proof2 == proof, "Verified archive changed")
        consumer = work / "consumer"
        consumer.mkdir()
        local = consumer / "atomdb-local.tgz"
        shutil.copy2(pack, local)
        (consumer / "package.json").write_text(json.dumps({
            "name": "atomdb-registry-qa", "private": True, "version": "1.0.0",
            "dependencies": {PROJECT: "file:./atomdb-local.tgz"},
        }), encoding="utf-8")
        npm, environment = npm_command(), npm_environment(work)
        checked(*npm, "install", "--offline", "--ignore-scripts", "--no-audit", "--no-fund",
                cwd=consumer, env=environment, capture=True)
        for script, args in (("consumer-test.js", [inventory, proof[2]]), ("pq-native-test.js", []), ("adaptive-pq-smoke.cjs", [])):
            shutil.copy2(ROOT/"sdk/node"/script, consumer/script)
            result = checked("node", script, *args, cwd=consumer, env=environment, capture=True)
            print(result.stdout, end="")
        verify_after_install(stage, pack, local, inventory, proof)
        shutil.copy2(pack, dist / pack.name)
        shutil.copy2(inventory, output / "trusted-checksums.sha256")
        (output / "canonical-manifest.sha256").write_text(proof[2]+"\n")
        (dist / "SHA256SUMS").write_text(f"{sha(pack)}  {pack.name}\n")
    print("Exact six-platform npm distribution prepared and offline runtime verified; not published.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("--approval", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    prepare(args.manifest, args.approval, args.output)
