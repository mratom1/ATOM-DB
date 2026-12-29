"""Actual SQLite read-only snapshot and native ATOM DB crash-resume integration."""
import hashlib
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from resumable_sqlite import create_snapshot,resume_sqlite,Database,Unsigned

LIB=os.environ["ATOMDB_NATIVE_LIBRARY"];PW=b"SQLite resume fixture";KEY=b"R"*32

def run(d,resume=False,fault=lambda _:None,secret=KEY):
    p=Path(d)
    return resume_sqlite(p/"snapshot.sqlite",p/"target.atomdb",p/"stage",p/"anchor",secret,LIB,
        password=PW,resume=resume,fault=fault,progress=lambda _:None)

if len(sys.argv)>1 and sys.argv[1]=="child":
    def die(label):
        if label==sys.argv[3]:os._exit(77)
    run(sys.argv[2],"--resume" in sys.argv,fault=die)
    raise SystemExit(2)

class Tests(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory();self.p=Path(self.tmp.name);self.live=self.p/"live.sqlite"
        c=sqlite3.connect(self.live)
        c.execute("PRAGMA journal_mode=WAL")
        c.execute("CREATE TABLE Cats (id INTEGER PRIMARY KEY, name TEXT NOT NULL, score REAL)")
        c.execute("CREATE INDEX cats_name ON Cats(name)")
        c.execute("CREATE TABLE Dogs (id INTEGER PRIMARY KEY, payload BLOB)")
        c.execute("CREATE TABLE Empty (id INTEGER PRIMARY KEY, label TEXT)")
        c.executemany("INSERT INTO Cats VALUES(?,?,?)",((i,"မြန်မာ"+str(i),i/8) for i in range(600)))
        c.execute("INSERT INTO Dogs VALUES(9223372036854775807,X'00FF')")
        c.commit()
        with self.assertRaises(ValueError):create_snapshot(self.live,self.p/"snapshot.sqlite")
        create_snapshot(self.live,self.p/"snapshot.sqlite",allow_plaintext=True)
        # Prove the import uses the completed snapshot, not later live rows.
        c.execute("INSERT INTO Cats VALUES(999,'after snapshot',0)");c.commit();c.close()
        self.before=(self.p/"snapshot.sqlite").read_bytes()
    def tearDown(self):self.tmp.cleanup()
    def crash(self,label,resume=False):
        r=subprocess.run([sys.executable,__file__,"child",str(self.p),label]+(["--resume"] if resume else []),capture_output=True,text=True,timeout=60)
        self.assertEqual(r.returncode,77,r.stdout+r.stderr);self.assertFalse((self.p/"target.atomdb").exists())
    def exact(self):
        with Database(LIB,self.p/"target.atomdb",password=PW) as db:
            self.assertEqual(db.check(),(3,601))
            self.assertEqual(db.get("cats",599),(Unsigned(599),"မြန်မာ599",599/8))
            self.assertIsNone(db.get("cats",999))
            self.assertEqual(db.get("dogs",9223372036854775807),(Unsigned(9223372036854775807),b"\x00\xff"))
            self.assertEqual(db.query("SELECT id FROM cats WHERE name=?",("မြန်မာ1",)),[(Unsigned(1),)])
        self.assertEqual((self.p/"snapshot.sqlite").read_bytes(),self.before)
        self.assertEqual(sqlite3.connect(self.live).execute("SELECT COUNT(*) FROM Cats").fetchone()[0],601)
    def test_batch_commit_crash(self):
        self.crash("batch-after-native-commit");run(self.p,True);self.exact()
    def test_index_table_commit_crash(self):
        self.crash("table-after-native-commit");run(self.p,True);self.exact()
    def test_verified_commit_crash(self):
        self.crash("verified-after-native-commit");run(self.p,True);self.exact()
    def test_metadata_drop_crash(self):
        self.crash("after-checkpoint-drop");run(self.p,True);self.exact()
    def test_changed_source_and_wrong_key(self):
        self.crash("batch-after-anchor")
        c=sqlite3.connect(self.p/"snapshot.sqlite");c.execute("UPDATE Cats SET name='changed' WHERE id=1");c.commit();c.close()
        with self.assertRaisesRegex(ValueError,"different immutable"):run(self.p,True)
        (self.p/"snapshot.sqlite").write_bytes(self.before)
        with self.assertRaisesRegex(ValueError,"authentication"):run(self.p,True,secret=b"X"*32)
        run(self.p,True);self.exact()
    def test_replayed_stage_and_destination_not_published(self):
        self.crash("batch-after-anchor");stage=self.p/"stage/data.atomdb";prior=self.p/"prior";shutil.copyfile(stage,prior)
        self.crash("batch-after-anchor",True);shutil.copyfile(prior,stage)
        with self.assertRaisesRegex(ValueError,"rollback"):run(self.p,True)
        self.assertFalse((self.p/"target.atomdb").exists())
    def test_native_generation_changed_without_checkpoint(self):
        import json
        self.crash("batch-after-anchor")
        expected=json.loads((self.p/"anchor").read_text())["state"]["native_generation"]
        with Database(LIB,self.p/"stage/data.atomdb",password=PW) as db:
            self.assertEqual(db.native_generation(),expected)
            db.execute("UPDATE cats SET name=? WHERE id=?",("temporary",Unsigned(1)))
            db.execute("UPDATE cats SET name=? WHERE id=?",("မြန်မာ1",Unsigned(1)))
            self.assertGreater(db.native_generation(),expected)
        with self.assertRaisesRegex(ValueError,"native committed generation"):
            run(self.p,True)
    def test_cli_auto_dispatch(self):
        self.p.joinpath("checkpoint.key").write_bytes(KEY);self.p.joinpath("pw").write_bytes(PW)
        for x in ("checkpoint.key","pw"):(self.p/x).chmod(0o600)
        r=subprocess.run([sys.executable,str(Path(__file__).with_name("migrate.py")),"--source-file",str(self.p/"snapshot.sqlite"),
            "--destination",str(self.p/"target.atomdb"),"--password-file",str(self.p/"pw"),"--report",str(self.p/"report.json"),
            "--library",LIB,"--resume-stage-dir",str(self.p/"stage"),"--resume-anchor",str(self.p/"anchor"),
            "--checkpoint-key-file",str(self.p/"checkpoint.key"),"--immutable-snapshot"],capture_output=True,text=True,timeout=60)
        self.assertEqual(r.returncode,0,r.stdout+r.stderr);self.exact()
if __name__=="__main__":unittest.main()
