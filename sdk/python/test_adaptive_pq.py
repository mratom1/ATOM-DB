"""Actual native adaptive PQ SDK smoke; synthetic public test data only."""
import tempfile,pathlib,os
from atomdb import PqOwnerKeyPair,Database
lib=pathlib.Path(os.environ["ATOMDB_NATIVE_LIBRARY"]).resolve()
assert Database.pq_compression_capability(lib)==1
with PqOwnerKeyPair.generate(lib) as owner, tempfile.TemporaryDirectory() as d:
    p=pathlib.Path(d)/"compressed"
    db=Database.create_pq_only(lib,p,owner.public_key,page_size=16384,compression=True)
    db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY,v TEXT NOT NULL)")
    long="မြန်မာ data "*1000
    db.execute("INSERT INTO t VALUES(?,?)",(1,long));anchor=db.capture_rollback_anchor();db.close()
    db=Database.open_pq_only(lib,p,owner,anchor)
    rows=db.query("SELECT v FROM t WHERE id=1")
    assert len(rows)==1 and rows[0][0]==long
    db.close();assert p.read_bytes()[:8]==b"ATOMENC3"
print("PYTHON SDK real adaptive PQ create/read/anchor reopen PASS")
