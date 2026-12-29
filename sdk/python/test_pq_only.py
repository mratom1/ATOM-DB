"""Actual mandatory PQ-only database via C ABI; no simulated crypto."""
import os
from pathlib import Path
import tempfile
import unittest
from atomdb import Database, PqOwnerKeyPair, AtomError, Unsigned

LIB=os.environ["ATOMDB_NATIVE_LIBRARY"]
class Tests(unittest.TestCase):
    def test_create_open_rotate_and_deny_password(self):
        with tempfile.TemporaryDirectory() as d, PqOwnerKeyPair.generate(LIB) as key, PqOwnerKeyPair.generate(LIB) as next_key:
            p=Path(d)/"db.atomdb"
            with Database.create_pq_only(LIB,p,key.public_key) as db:
                db.execute("CREATE TABLE t (id UNSIGNED PRIMARY KEY, name TEXT)")
                db.execute("INSERT INTO t VALUES(?,?)",(Unsigned(2**64-1),"မြန်မာ 🔐"))
                anchor=db.capture_rollback_anchor()
            self.assertEqual(p.read_bytes()[:8],b"ATOMENC3")
            with self.assertRaises(AtomError):Database(LIB,p,password=b"wrong")
            with self.assertRaises(AtomError):Database.open_pq_only(LIB,p,next_key,anchor)
            with Database.open_pq_only(LIB,p,key,anchor) as db:
                self.assertEqual(db.get("t",Unsigned(2**64-1)),(Unsigned(2**64-1),"မြန်မာ 🔐"))
                self.assertEqual(db.rotate_pq_owner(next_key.public_key),1)
                new_anchor=db.capture_rollback_anchor()
            with self.assertRaises(AtomError):Database.open_pq_only(LIB,p,key,new_anchor)
            with self.assertRaises(AtomError):Database.open_pq_only(LIB,p,next_key,anchor)
            with Database.open_pq_only(LIB,p,next_key,new_anchor) as db:
                self.assertEqual(db.check(),(1,1))
if __name__=="__main__":unittest.main()
