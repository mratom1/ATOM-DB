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
assert importlib.metadata.version("atomdb-sdk") == "0.4.2"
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

# Verify the actual installed wheel's new native capability, not source imports.
with tempfile.TemporaryDirectory() as td, atomdb.PqOwnerKeyPair.generate(library) as owner, atomdb.PqOwnerKeyPair.generate(library) as next_owner:
    f=Path(td)/"pq.atomdb"
    with atomdb.Database.create_pq_only(library,f,owner.public_key) as db:
        db.execute("CREATE TABLE t(id UNSIGNED PRIMARY KEY, word TEXT)")
        db.execute_atomic_batch("INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)",(Unsigned(1),"မြန်မာ",Unsigned(2),"🔐"))
        anchor=db.capture_rollback_anchor()
    assert f.read_bytes()[:8]==b"ATOMENC3"
    try:
        atomdb.Database(library,f,password=b"wrong")
        raise AssertionError("legacy password fallback accepted")
    except AtomError:
        pass
    with atomdb.Database.open_pq_only(library,f,owner,anchor) as db:
        assert db.check()==(1,2)
        assert db.rotate_pq_owner(next_owner.public_key)==1
        next_anchor=db.capture_rollback_anchor()
    try:
        atomdb.Database.open_pq_only(library,f,owner,next_anchor)
        raise AssertionError("retired owner accepted")
    except AtomError:
        pass
    with atomdb.Database.open_pq_only(library,f,next_owner,next_anchor) as db:
        assert db.check()==(1,2)
        fresh=Path(td)/"new-pq.atomdb";before=db.capture_rollback_anchor()
        copy_anchor=db.fresh_pq_copy(fresh,owner);assert db.capture_rollback_anchor()==before
        with atomdb.Database.open_pq_only(library,fresh,owner,copy_anchor) as copied:assert copied.check()==(1,2)
print("ACTUAL_INSTALLED_WHEEL_PQ_ONLY_ATOMIC_ROTATION_PASS")

# 0.4.2 release gate: test this installed wheel, not source-tree imports.
assert atomdb.Database.pq_compression_capability(library)==1
with atomdb.PqOwnerKeyPair.generate(library) as owner, tempfile.TemporaryDirectory() as td:
    data=Path(td)/"compressed.atomdb"
    db=atomdb.Database.create_pq_only(library,data,owner.public_key,page_size=16384,compression=True)
    value="မြန်မာ installed compression "*1000
    db.execute("CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT NOT NULL)")
    db.execute("INSERT INTO t VALUES(?,?)",(Unsigned(1),value));a=db.capture_rollback_anchor();db.close()
    db=atomdb.Database.open_pq_only(library,data,owner,a);rows=db.query("SELECT v FROM t WHERE id=1")
    assert len(rows)==1 and rows[0][0]==value
    db.close()
    assert data.read_bytes()[:8]==b"ATOMENC3"
print("ACTUAL_INSTALLED_WHEEL_ADAPTIVE_PQ_COMPRESSION_PASS")
