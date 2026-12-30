"""Canonical ATOM DB product release version; independent of the storage/ABI versions."""
import re
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def product_version():
    value = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    if not re.fullmatch(r"[0-9]+[.][0-9]+[.][0-9]+", value):
        raise ValueError("Expected exact ATOM DB product release version")
    return value
