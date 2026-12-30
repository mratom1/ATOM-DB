"""Synthetic raw ZIP verification fixtures; no GitHub credentials or release actions."""
import hashlib
import io
import stat
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
import verified_ci_artifact as verifier


def fixture(name="payload.txt", content=b"sample", symlink=False):
    buf=io.BytesIO()
    with zipfile.ZipFile(buf,"w") as archive:
        item=zipfile.ZipInfo(name)
        if symlink:
            item.create_system=3
            item.external_attr=(stat.S_IFLNK|0o777)<<16
        archive.writestr(item,content)
    return buf.getvalue()


class TestOuterArtifact(unittest.TestCase):
    def call(self, payload, expected):
        def mocked(*args, stdout, stderr):
            stdout.write(payload)
            return SimpleNamespace(returncode=0)
        with tempfile.TemporaryDirectory() as d,patch.object(verifier.subprocess,"run",side_effect=mocked):
            out=Path(d)/"output";out.mkdir()
            verifier.fetch_artifact_zip("mratom1/ATOM-DB",123,expected,out)
            return (out/"payload.txt").read_bytes()

    def test_exact_raw_zip_digest(self):
        data=fixture()
        self.assertEqual(self.call(data,hashlib.sha256(data).hexdigest()),b"sample")

    def test_tampered_raw_zip_rejected(self):
        data=fixture()
        with self.assertRaisesRegex(ValueError,"Raw artifact ZIP SHA256 mismatch"):
            self.call(data,"a"*64)

    def test_path_traversal_and_symlink_rejected(self):
        for data in (fixture("../payload.txt"),fixture("payload.txt",symlink=True)):
            with self.assertRaisesRegex(ValueError,"Unsafe or duplicate"):
                self.call(data,hashlib.sha256(data).hexdigest())


if __name__=="__main__":
    unittest.main()
