"""Run from a clean venv after pip install; no native override or source imports."""
import hashlib
import importlib.metadata
import os
from pathlib import Path
import sys
import tempfile

import atomdb
from atomdb import AtomError, Unsigned

assert "ATOMDB_NATIVE_LIBRARY" not in os.environ
assert "PYTHONPATH" not in os.environ
assert importlib.metadata.version("atomdb-sdk") == "0.4.0"
assert Path(atomdb.__file__).resolve().is_relative_to(Path(sys.prefix).resolve())
library = atomdb.locate_library()
assert library.resolve().is_relative_to(Path(atomdb.__file__).resolve().parent / "atomdb_native")
key = b"disposable test key".ljust(32, b"\x00")
password = b"synthetic test password only"
with tempfile.TemporaryDirectory() as td:
    data = Path(td) / "fixture.atomdb"
    with atomdb.connect(data, create=True, password=password, key=key) as db:
        db.execute("CREATE TABLE items (id UNSIGNED PRIMARY KEY, name TEXT NOT NULL, qty INTEGER)")
        db.execute("INSERT INTO items VALUES (?, ?, ?)", (Unsigned(1), "မြန်မာစာ 🌍", 9))
        assert db.get("items", 1) == (1, "မြန်မာစာ 🌍", 9)
        db.execute("UPDATE items SET qty=? WHERE id=?", (42, Unsigned(1)))
        assert db.get("items", 1) == (1, "မြန်မာစာ 🌍", 42)
        db.execute("INSERT INTO items VALUES (?, ?, ?)", (Unsigned(2), "delete fixture", 3))
        db.execute("DELETE FROM items WHERE id=?", (Unsigned(2),))
        assert db.get("items", 2) is None
        db.check()
    old = hashlib.sha256(data.read_bytes()).digest()
    for params in ({"password":b"wrong", "key":key},
                   {"password":password, "key":b"z"*32}):
        try:
            with atomdb.connect(data, **params):
                raise AssertionError("invalid credentials accepted")
        except AtomError:
            pass
        assert hashlib.sha256(data.read_bytes()).digest() == old
    with atomdb.connect(data, password=password, key=key) as db:
        assert db.query("SELECT id,name,qty FROM items") == [(1, "မြန်မာစာ 🌍", 42)]
        assert db.get("items", 2) is None
        db.check()
print("ACTUAL_INSTALLED_WHEEL_ENCRYPTED_CRUD_PASS", sys.platform, library.name)
