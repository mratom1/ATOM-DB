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
        with self.assertRaisesRegex(ValueError,"verification failed|native committed generation"):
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
    def test_large_bound_row_and_checkpoint(self):
        import base64
        import ctypes
        if not hasattr(ctypes.CDLL(LIB),"atomdb_sql_batch_with_types"):
            self.skipTest("legacy SDK has no optional typed atomic batch")
        rows=list(JSON_ROWS);row=list(rows[0]);row[-1]=base64.b64encode(b"\x80"*2*1024*1024).decode("ascii")
        rows[0]=tuple(row);write_jsonl(self.d/"source.jsonl",rows)
        self.crash("batch-after-native-commit");r=run(self.d,resume=True)
        self.assertEqual(r["records"],3)
        with Database(LIB,self.d/"out.atomdb",password=PW,key=KEY) as db:
            actual=db.get("words",Unsigned(2**64-1))
            self.assertEqual(actual[-1],b"\x80"*2*1024*1024)
            self.assertEqual(db.check(),(1,3))
    def test_raw_batch_bound_and_rewind(self):
        import io
        from unittest.mock import patch
        from resumable_jsonl import batch_rows
        names=[c["name"] for c in SCHEMA["columns"]]
        line=json.dumps(dict(zip(names,JSON_ROWS[0]))).encode()+b" "*2048+b"\n"
        raw=io.BytesIO(line+line)
        with patch("resumable_jsonl.MAX_RAW_BATCH",len(line)+1):
            vals,digest=batch_rows(raw,SCHEMA["columns"],None,2,True)
            self.assertEqual(len(vals),1);self.assertEqual(raw.tell(),len(line))
            import hashlib
            self.assertEqual(digest,hashlib.sha256(line).hexdigest())
    def test_typed_atomic_batch_rolls_back_already_applied_statements(self):
        import ctypes
        if not hasattr(ctypes.CDLL(LIB),"atomdb_sql_batch_with_types"):
            self.skipTest("legacy SDK has no optional typed atomic batch")
        p=self.d/"atomic.atomdb"
        with Database(LIB,p,create=True,password=PW) as db:
            db.execute("CREATE TABLE valueset (id UNSIGNED PRIMARY KEY, value TEXT)")
            with self.assertRaises(AtomError):
                db.execute_atomic_batch("INSERT INTO valueset VALUES (?,?); INSERT INTO valueset VALUES (?,?)",
                    (Unsigned(1),"first",Unsigned(1),"duplicate"))
            self.assertEqual(db.query("SELECT * FROM valueset"),[])
            hostile="'; DROP TABLE valueset; -- မြန်မာ"
            db.execute_atomic_batch("INSERT INTO valueset VALUES (?,?); INSERT INTO valueset VALUES (?,?)",
                (Unsigned(1),hostile,Unsigned(2),"next"))
            self.assertEqual(db.get("valueset",1),(Unsigned(1),hostile))
            with self.assertRaises(AtomError):
                db.execute_atomic_batch("UPDATE valueset SET value=? WHERE id=1; INSERT INTO valueset VALUES (?,?)",( "unused",Unsigned(3)))
            self.assertEqual(db.get("valueset",1),(Unsigned(1),hostile))
            with self.assertRaises(AtomError):
                db.execute_atomic_batch("UPDATE valueset SET value=? WHERE id=1; SELECT * FROM valueset",("cancel",),lambda _:False)
            self.assertEqual(db.get("valueset",1),(Unsigned(1),hostile))
            # Previous execute() remains a single prepared statement.
            with self.assertRaises(AtomError):db.execute("INSERT INTO valueset VALUES (?,?); SELECT * FROM valueset",(Unsigned(3),"bad"))
            self.assertEqual(db.check(),(1,2))
    def test_checkpoint_binds_actual_native_generation(self):
        import ctypes
        if not hasattr(ctypes.CDLL(LIB),"atomdb_relational_generation"):
            self.skipTest("legacy SDK has no committed generation ABI")
        self.crash("batch-after-anchor")
        anchor=json.loads((self.d/"anchor").read_text())["state"]
        with Database(LIB,self.d/"stage/data.atomdb",password=PW,key=KEY) as db:
            self.assertEqual(anchor["native_generation"],db.native_generation())
            # Even logically identical data restored by a later native commit
            # must not masquerade as the previously authenticated generation.
            db.execute("UPDATE words SET word=? WHERE id=?",("temporary",Unsigned(2**64-1)))
            db.execute("UPDATE words SET word=? WHERE id=?",(JSON_ROWS[0][1],Unsigned(2**64-1)))
            self.assertGreater(db.native_generation(),anchor["native_generation"])
        with self.assertRaisesRegex(ValueError,"native committed generation"):
            run(self.d,resume=True)
        self.assertFalse((self.d/"out.atomdb").exists())
    def test_duplicate_rejected_without_publish(self):
        write_jsonl(self.d/"source.jsonl",[JSON_ROWS[0],JSON_ROWS[0]])
        with self.assertRaises(AtomError):run(self.d)
        self.assertFalse((self.d/"out.atomdb").exists())
        with self.assertRaises(AtomError):run(self.d,resume=True)

if __name__=="__main__":
    if len(sys.argv)>1 and sys.argv[1]=="child":child()
    else:unittest.main()
