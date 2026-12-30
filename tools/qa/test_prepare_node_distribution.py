"""Synthetic archive/checksum fixtures only; no native package execution."""
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import prepare_node_distribution as p
from package_node_sdk import package_tarball

SOURCE = "b" * 40


def manifest():
    result = {"project": p.PROJECT, "version": p.VERSION, "source": SOURCE, "run": 123, "native": []}
    for i, platform in enumerate(sorted(p.PLATFORMS)):
        result["native"].append({
            "platform": platform, "artifact_id": i + 1, "artifact": f"atomdb-node-{platform}-{SOURCE}",
            "job": f"node-package ({platform})", "sha256": ("%064x" % (i + 1)), "outer_sha256": ("f"*64),
            "filename": f"atomdb-embedded-{p.VERSION}-{platform}-{SOURCE[:7]}.tgz",
        })
    result["universal"] = {
        "artifact_id": 1234, "artifact": f"atomdb-node-universal-{SOURCE}", "job": "universal",
        "sha256": "d" * 64, "outer_sha256": "e"*64, "filename": f"atomdb-embedded-{p.VERSION}-universal-{SOURCE[:7]}.tgz",
    }
    return result


class RegistryPreparation(unittest.TestCase):
    def test_manifest_gate_requires_exact_six_target_matrix(self):
        p.check_manifest(manifest())
        for change in ("missing", "duplicate", "version", "sha", "filename"):
            m = manifest()
            if change == "missing":
                m["native"].pop()
            elif change == "duplicate":
                m["native"][0]["platform"] = m["native"][1]["platform"]
            elif change == "version":
                m["version"] = "0.4.0"
            elif change == "sha":
                m["native"][0]["sha256"] = "missing"
            else:
                m["universal"]["filename"] = "old.tgz"
            with self.subTest(change=change), self.assertRaises(ValueError):
                p.check_manifest(m)

    def test_ci_source_and_every_native_success_required(self):
        m = manifest()
        entries = m["native"] + [m["universal"]]
        run = {"head_sha": SOURCE, "head_branch": "main", "event": "push",
               "name": "ATOM DB Node native package validation"}
        jobs = {"jobs": [{"name": e["job"], "conclusion": "success"} for e in entries]}
        artifacts = {"artifacts": [{"name": e["artifact"], "id": e["artifact_id"], "expired": False,"digest":"sha256:"+e["outer_sha256"]}
                                    for e in entries]}
        with patch.object(p, "api", side_effect=[run, jobs, artifacts]):
            p.check_ci(m)
        jobs["jobs"][0]["conclusion"] = "cancelled"
        with patch.object(p, "api", side_effect=[run, jobs, artifacts]), self.assertRaises(ValueError):
            p.check_ci(m)
        bad_run = dict(run, head_branch="other")
        with patch.object(p, "api", side_effect=[bad_run]), self.assertRaises(ValueError):
            p.check_ci(m)

    def test_pq_report_required(self):
        with tempfile.TemporaryDirectory() as d:
            report = Path(d)/"runtime.txt"
            report.write_text("\n".join(p.MARKERS))
            p.verify_report(report)
            report.write_text("\n".join(p.MARKERS[:-1]))
            with self.assertRaises(ValueError):
                p.verify_report(report)

    def archive(self, root, metadata_change=None, build_change=None):
        stage = root/"package"
        stage.mkdir()
        hashes = {e["platform"]: e["sha256"] for e in manifest()["native"]}
        metadata = {"name": p.PROJECT, "version": p.VERSION, "license": "Apache-2.0", "private": False,
                    "publishConfig": {"access": "public"}, "scripts": {},
                    "repository": {"type": "git", "url": "https://github.com/mratom1/ATOM-DB"},
                    "os": sorted({x[0] for x in p.EXPECTED}), "cpu": sorted({x[1] for x in p.EXPECTED})}
        build = {"commit": SOURCE, "version": p.VERSION, "napi":8, "platforms": sorted(p.PLATFORMS),
                 "source_tarball_sha256": hashes, "publication_metadata_enabled": True,
                 "scope": "embedded only; fixture"}
        if metadata_change:
            metadata.update(metadata_change)
        if build_change:
            build.update(build_change)
        for name in p.SHARED:
            data = (p.ROOT/name).read_bytes() if name in ("LICENSE", "NOTICE") else b"synthetic metadata fixture"
            (stage/name).write_bytes(data)
        (stage/"package.json").write_text(json.dumps(metadata))
        (stage/"PACKAGED-MANIFEST.json").write_bytes((stage/"package.json").read_bytes())
        (stage/"ATOMDB-PACKAGE.json").write_text(json.dumps(build))
        for os_, arch in p.EXPECTED:
            native = stage/f"native/{os_}-{arch}"
            native.mkdir(parents=True)
            for name in ("atomdb.node", p.LIB[os_]):
                (native/name).write_bytes(b"synthetic fixture, not a real binary")
        (stage/"third-party-licenses").mkdir()
        (stage/"third-party-licenses/DEPENDENCY-LICENSES.txt").write_text("fixture licenses")
        (stage/"CHECKSUMS.sha256").write_text("".join(
            f"{p.sha(f)}  {f.relative_to(stage).as_posix()}\n"
            for f in sorted(stage.rglob("*")) if f.is_file() and f.name!="CHECKSUMS.sha256"))
        archive = root/"fixture.tgz"
        package_tarball(stage, archive)
        return archive, hashes

    def test_universal_archive_requires_exact_source_public_metadata_and_native_mapping(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            for i, (meta, build) in enumerate((
                ({}, {}),
                ({"private": True}, {}),
                ({}, {"commit": "a"*40}),
                ({}, {"source_tarball_sha256": {}}),
                ({"repository":{"url":"https://github.com/fake/repo"}}, {}),
            )):
                folder = root/str(i)
                folder.mkdir()
                archive, hashes = self.archive(folder, meta, build)
                if i == 0:
                    stage, proof = p.verify_universal(archive, folder/"extract", SOURCE, hashes)
                    self.assertEqual(proof[0], p.sha(archive))
                    self.assertEqual(len(list((stage/"native").iterdir())), 6)
                else:
                    with self.assertRaises(ValueError):
                        p.verify_universal(archive, folder/"extract", SOURCE, hashes)


if __name__ == "__main__":
    unittest.main()
