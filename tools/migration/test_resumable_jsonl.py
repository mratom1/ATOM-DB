"""Real native engine, actual process death, authenticated resume and rejection."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

# atomdb is located by the existing records module.
from resumable_jsonl import resumable_import, secure_read
from atomdb import AtomError, Database, Unsigned
from test_records import SCHEMA, JSON_ROWS, EXPECTED, write_jsonl, LIB, PW, KEY

ANCHOR_KEY = b"A"*32

def run(directory, *, resume=False, fault=lambda _:None, secret=ANCHOR_KEY):
    d=Path(directory)
    return resumable_import(d/"source.jsonl",d/"out.atomdb",SCHEMA,d/"stage",d/"anchor",secret,LIB,
        password=PW,db_key=KEY,resume=resume,rows_per_batch=1,progress=lambda _:None,fault=fault)

def child():
    def die(label):
        if label==sys.argv[3]:os._exit(77)
    run(sys.argv[2],resume="--resume" in sys.argv,fault=die)

class Recovery(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory();self.d=Path(self.tmp.name)
        write_jsonl(self.d/"source.jsonl",JSON_ROWS)
    def tearDown(self):self.tmp.cleanup()
    def crash(self,label,resume=False):
        cmd=[sys.executable,__file__,"child",str(self.d),label]+(["--resume"] if resume else [])
        r=subprocess.run(cmd,capture_output=True,text=True,timeout=45)
        self.assertEqual(r.returncode,77,r.stdout+r.stderr)
        self.assertFalse((self.d/"out.atomdb").exists())
    def exact(self):
        with Database(LIB,self.d/"out.atomdb",password=PW,key=KEY) as db:
            rows=db.query("SELECT * FROM words ORDER BY id")
            self.assertEqual(rows,EXPECTED)
            import math
            self.assertEqual(math.copysign(1,rows[-1][5]),-1)
            self.assertEqual(db.check(),(1,3))
            self.assertEqual([r[1] for r in db.query("SHOW TABLES")],["words"])
        self.assertFalse((self.d/"stage/data.atomdb").exists())
    def test_before_commit(self):
        self.crash("batch-before-native-commit");run(self.d,resume=True);self.exact()
    def test_after_commit_before_anchor(self):
        self.crash("batch-after-native-commit");run(self.d,resume=True);self.exact()
    def test_after_anchor(self):
        self.crash("batch-after-anchor");run(self.d,resume=True);self.exact()
    def test_index_atomicity(self):
        self.crash("indexes-after-native-commit");run(self.d,resume=True);self.exact()
    def test_verified_commit(self):
        self.crash("verified-after-native-commit");run(self.d,resume=True);self.exact()
    def test_after_drop(self):
        self.crash("after-checkpoint-drop");run(self.d,resume=True);self.exact()
    def test_before_publish(self):
        self.crash("before-publish");run(self.d,resume=True);self.exact()
    def test_source_change_and_wrong_key(self):
        self.crash("batch-after-anchor")
        original=(self.d/"source.jsonl").read_bytes()
        (self.d/"source.jsonl").write_bytes(original+b" ")
        with self.assertRaisesRegex(ValueError,"different source"):
            run(self.d,resume=True)
        (self.d/"source.jsonl").write_bytes(original)
        with self.assertRaisesRegex(ValueError,"authentication"):
            run(self.d,resume=True,secret=b"B"*32)
        self.assertFalse((self.d/"out.atomdb").exists())
        run(self.d,resume=True);self.exact()
    def test_valid_prior_stage_replay(self):
        self.crash("batch-after-anchor")
        stage=self.d/"stage/data.atomdb";prior=self.d/"prior";shutil.copyfile(stage,prior)
        self.crash("batch-after-anchor",resume=True)
        shutil.copyfile(prior,stage)
        with self.assertRaisesRegex(ValueError,"rollback"):
            run(self.d,resume=True)
        self.assertFalse((self.d/"out.atomdb").exists())
    def test_authenticated_checkpoint_does_not_hide_changed_target(self):
        self.crash("after-checkpoint-drop")
        with Database(LIB,self.d/"stage/data.atomdb",password=PW,key=KEY) as db:
            db.execute("UPDATE words SET word=? WHERE id=?",("altered",Unsigned(0)))
        with self.assertRaisesRegex(ValueError,"verification failed"):
            run(self.d,resume=True)
        self.assertFalse((self.d/"out.atomdb").exists())
    def test_corrupted_anchor(self):
        self.crash("batch-after-anchor")
        p=self.d/"anchor";data=json.loads(p.read_text());data["tag"]="00"*32;p.write_text(json.dumps(data))
        with self.assertRaisesRegex(ValueError,"authentication"):
            run(self.d,resume=True)
    def test_quote_injection_and_existing_destination(self):
        r=list(JSON_ROWS);row=list(r[0]);row[1]="'; DROP TABLE words; -- မြန်မာ 🔐";r[0]=tuple(row);write_jsonl(self.d/"source.jsonl",r)
        run(self.d)
        with Database(LIB,self.d/"out.atomdb",password=PW,key=KEY) as db:
            self.assertEqual(db.query("SELECT word FROM words WHERE id=?",(Unsigned(2**64-1),)),[(row[1],)])
        data=(self.d/"out.atomdb").read_bytes()
        with self.assertRaises(FileExistsError):run(self.d,resume=True)
        self.assertEqual(data,(self.d/"out.atomdb").read_bytes())
    def test_ordered_unsigned_boundaries(self):
        write_jsonl(self.d/"source.jsonl",sorted(JSON_ROWS,key=lambda row:row[0]))
        self.crash("batch-after-native-commit");run(self.d,resume=True);self.exact()
    def test_empty_snapshot(self):
        (self.d/"source.jsonl").write_bytes(b"")
        result=run(self.d)
        self.assertEqual(result["records"],0)
        with Database(LIB,self.d/"out.atomdb",password=PW,key=KEY) as db:
            self.assertEqual(db.check(),(1,0))
    def test_duplicate_rejected_without_publish(self):
        write_jsonl(self.d/"source.jsonl",[JSON_ROWS[0],JSON_ROWS[0]])
        with self.assertRaises(AtomError):run(self.d)
        self.assertFalse((self.d/"out.atomdb").exists())
        with self.assertRaises(AtomError):run(self.d,resume=True)

if __name__=="__main__":
    if len(sys.argv)>1 and sys.argv[1]=="child":child()
    else:unittest.main()
