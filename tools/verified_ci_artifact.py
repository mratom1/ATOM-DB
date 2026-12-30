"""Download and verify the actual raw GitHub Actions artifact ZIP before extraction."""
import hashlib
import re
import stat
import subprocess
import tempfile
import zipfile
from pathlib import Path, PurePosixPath


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream,"sha256").hexdigest()


def fetch_artifact_zip(repo, artifact_id, expected_sha256, destination):
    if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repo):
        raise ValueError("Invalid repository")
    if not isinstance(artifact_id,int) or artifact_id<=0 or not re.fullmatch(r"[0-9a-f]{64}", expected_sha256):
        raise ValueError("Invalid pinned artifact identity")
    with tempfile.TemporaryDirectory(prefix="atomdb-outer-verified-") as temp:
        raw=Path(temp)/"artifact.zip"
        with raw.open("xb") as out:
            proc=subprocess.run(["gh","api",f"repos/{repo}/actions/artifacts/{artifact_id}/zip"],stdout=out,stderr=subprocess.PIPE)
        # Do not print redirect URLs or credential diagnostics.
        if proc.returncode:
            raise RuntimeError(f"GitHub artifact ZIP download failed: {artifact_id}, exit {proc.returncode}")
        if digest(raw)!=expected_sha256:
            raise ValueError(f"Raw artifact ZIP SHA256 mismatch: {artifact_id}")
        with zipfile.ZipFile(raw) as archive:
            seen=set()
            for item in archive.infolist():
                name=item.filename
                p=PurePosixPath(name)
                mode=(item.external_attr>>16)&0o170000
                if (not p.parts or p.is_absolute() or ".." in p.parts or "\\" in name
                    or name.casefold() in seen or mode==stat.S_IFLNK or (mode not in (0,stat.S_IFREG,stat.S_IFDIR))):
                    raise ValueError("Unsafe or duplicate outer artifact ZIP path")
                seen.add(name.casefold())
            if archive.testzip() is not None:
                raise ValueError("Raw artifact ZIP CRC failed")
            archive.extractall(destination)
