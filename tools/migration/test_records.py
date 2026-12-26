"""Integration against real native ATOM DB, not a mocked storage layer."""
import copy
import csv
import hashlib
import json
import os
from pathlib import Path
import tempfile
import unittest

from records import import_records, export_records, validate_schema, Cancelled, MAX_RECORD
from atomdb import Database, AtomError, Unsigned

LIB = os.environ["ATOMDB_NATIVE_LIBRARY"]
PW = b"fixture password"
KEY = b"Z"*32
SCHEMA = {
    "table": "words",
    "columns": [
        {"name": "id", "type": "UNSIGNED", "nullable": False},
        {"name": "word", "type": "TEXT", "nullable": False},
        {"name": "translation", "type": "TEXT", "nullable": True},
        {"name": "signed", "type": "INTEGER", "nullable": True},
        {"name": "unsigned", "type": "UNSIGNED", "nullable": False},
        {"name": "real_value", "type": "REAL", "nullable": True},
        {"name": "flag", "type": "BOOLEAN", "nullable": False},
        {"name": "payload", "type": "BLOB", "nullable": True},
    ],
    "indexes": [
        {"name": "ix_words", "column": "word", "unique": False},
        {"name": "ix_unsigned", "column": "unsigned", "unique": True},
    ],
}
NAMES = [c["name"] for c in SCHEMA["columns"]]
MAX_ID = 2**64-1
JSON_ROWS = [
    (MAX_ID, 'မြန်မာ😀, "quoted"\nဒုတိယစာကြောင်း\r\n', None, -(2**63), MAX_ID, -0.0, True, "AP8="),
    (0, "\\N", "", None, 0, 0.125, False, ""),
    (2, "", "\\leading", 2**63-1, 2, None, True, None),
]
EXPECTED = [
    (Unsigned(0), "\\N", "", None, Unsigned(0), 0.125, False, b""),
    (Unsigned(2), "", "\\leading", 2**63-1, Unsigned(2), None, True, None),
    (Unsigned(MAX_ID), 'မြန်မာ😀, "quoted"\nဒုတိယစာကြောင်း\r\n', None, -(2**63), Unsigned(MAX_ID), -0.0, True, b"\x00\xff"),
]

def sha(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()

def write_jsonl(path, rows):
    with path.open("w", encoding="utf-8", newline="\n") as f:
        for row in rows:
            f.write(json.dumps(dict(zip(NAMES, row)), ensure_ascii=False) + "\n")

class Tests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.d = Path(self.tmp.name)
        self.s = self.d/"source.jsonl"
        self.db = self.d/"target.atomdb"
        write_jsonl(self.s, JSON_ROWS)
    def tearDown(self):
        self.tmp.cleanup()
    def imp(self, source=None, fmt="jsonl", **options):
        return import_records(source or self.s, self.db, SCHEMA, fmt, LIB, progress=lambda _: None, **options)
    def exp(self, path, fmt="jsonl", **options):
        return export_records(self.db, path, SCHEMA, fmt, LIB, progress=lambda _: None, **options)
    def assert_rows(self, dbpath, **options):
        with Database(LIB, dbpath, **options) as db:
            rows = []
            db.each("SELECT * FROM words ORDER BY id", (), rows.append)
            self.assertEqual(rows, EXPECTED)
            self.assertEqual(db.check(), (1, 3))
            import math
            self.assertEqual(math.copysign(1.0, rows[-1][5]), -1.0)
    def test_real_encrypted_jsonl_csv_roundtrip_and_index_queries(self):
        before = sha(self.s)
        r = self.imp(password=PW, key=KEY)
        self.assertEqual(r["source_sha256"],before)
        self.assertFalse(r["ordered_input"])
        self.assert_rows(self.db,password=PW,key=KEY)
        self.assertEqual(sha(self.s), before)
        with Database(LIB,self.db,password=PW,key=KEY) as db:
            self.assertEqual(db.query("SELECT id FROM words WHERE word=?",("\\N",)),[(Unsigned(0),)])
            self.assertEqual(db.query("SELECT id FROM words WHERE unsigned=?",(Unsigned(MAX_ID),)),[(Unsigned(MAX_ID),)])
        with self.assertRaises(AtomError):
            Database(LIB,self.db,password=b"wrong",key=KEY)
        with self.assertRaises(AtomError):
            Database(LIB,self.db,password=PW,key=b"X"*32)
        source_hash = sha(self.db)
        for fmt in ("csv", "jsonl"):
            data = self.d / ("out." + fmt)
            metadata = self.exp(data,fmt,password=PW,key=KEY,allow_plaintext_export=True)
            self.assertEqual(metadata["sha256"],sha(data))
            newdb = self.d/f"new_{fmt}.atomdb"
            self.assertEqual(import_records(data,newdb,SCHEMA,fmt,LIB,password=PW,key=KEY,progress=lambda _:None)["records"],3)
            self.assert_rows(newdb,password=PW,key=KEY)
            if os.name == "posix":
                self.assertEqual(data.stat().st_mode&0o777,0o600)
        self.assertEqual(sha(self.db),source_hash)
        self.assertEqual(sha(self.s),before)
    def test_sorted_csv_multiline_and_escape(self):
        f=self.d/"source.csv"
        with f.open("w",encoding="utf-8",newline="") as out:
            writer=csv.writer(out)
            writer.writerow(NAMES)
            writer.writerow(["0","\\\\N","",r"\N","0","0.125","false",""])
            writer.writerow(["2","",r"\\leading",str(2**63-1),"2",r"\N","true",r"\N"])
            writer.writerow([str(MAX_ID),JSON_ROWS[0][1],r"\N",str(-(2**63)),str(MAX_ID),"-0.0","true","AP8="])
        self.assertTrue(self.imp(f,"csv",plaintext=True)["ordered_input"])
        self.assert_rows(self.db)
    def test_malformed_and_lossy_jsonl_data_not_published(self):
        correct = dict(zip(NAMES,JSON_ROWS[1]))
        cases = []
        for field,value in (("unsigned",-1),("unsigned",2**64),("word",None),
                            ("payload","bogus"),("flag",1),("real_value",2**53+1),
                            ("signed",-(2**63)-1),("translation","\ud800")):
            obj=dict(correct);obj[field]=value;cases.append(json.dumps(obj))
        missing=dict(correct);del missing["word"];cases.append(json.dumps(missing))
        extra=dict(correct);extra["extra"]=1;cases.append(json.dumps(extra))
        cases.extend(['{"id":1,"id":2}',"{}",json.dumps(correct).replace("0.125","NaN"),"[]","{bad",""])
        for data in cases:
            with self.subTest(data=data[:100]):
                self.s.write_text(data+"\n",encoding="utf-8")
                digest=sha(self.s)
                with self.assertRaises((ValueError,AtomError)):
                    self.imp(plaintext=True)
                self.assertFalse(self.db.exists())
                self.assertEqual(sha(self.s),digest)
    def test_invalid_csv_and_oversize_not_published(self):
        f=self.d/"source.csv"
        cases=["wrong,header\n",",".join(NAMES)+'\n0,"unterminated',
               ",".join(NAMES)+r"\n0,word,\N,\N,0,0.25,maybe,\N".replace(r"\n","\n"),
               ",".join(NAMES)+r"\n0,\bad,\N,\N,0,0.25,false,\N".replace(r"\n","\n")]
        for data in cases:
            f.write_text(data,encoding="utf-8")
            with self.assertRaises(ValueError):
                self.imp(f,"csv",plaintext=True)
            self.assertFalse(self.db.exists())
        with self.s.open("wb") as out:
            out.write(b" "*MAX_RECORD+b"x\n")
        with self.assertRaisesRegex(ValueError,"encoded record exceeds"):
            self.imp(plaintext=True)
        self.assertFalse(self.db.exists())
        self.s.write_bytes(b"\xff\xfe\n")
        with self.assertRaises(UnicodeError):
            self.imp(plaintext=True)
        self.assertFalse(self.db.exists())
    def test_duplicate_id_and_unique_index_failure_atomic_publication(self):
        for rows in ([JSON_ROWS[0],JSON_ROWS[0]],
                     [JSON_ROWS[0],(100,*JSON_ROWS[0][1:])]):
            write_jsonl(self.s,rows)
            with self.assertRaises(AtomError):
                self.imp(plaintext=True)
            self.assertFalse(self.db.exists())
    def test_cancel_no_clobber_schema_and_plaintext_guards(self):
        with self.assertRaises(Cancelled):
            self.imp(plaintext=True,cancel=lambda:True)
        self.assertFalse(self.db.exists())
        with self.assertRaises(ValueError):
            self.imp()
        bad=copy.deepcopy(SCHEMA);bad["columns"][0]["name"]="id;drop"
        with self.assertRaises(ValueError):
            validate_schema(bad)
        duplicate=copy.deepcopy(SCHEMA)
        duplicate["indexes"].append({"name":"ix_duplicate","column":"word","unique":True})
        with self.assertRaises(ValueError):
            validate_schema(duplicate)
        self.db.write_bytes(b"untouched")
        with self.assertRaises(FileExistsError):
            self.imp(plaintext=True)
        self.assertEqual(self.db.read_bytes(),b"untouched")
        self.db.unlink()
        self.imp(plaintext=True)
        dest=self.d/"out.csv"
        with self.assertRaisesRegex(ValueError,"plaintext"):
            self.exp(dest,"csv",plaintext=True)
        with self.assertRaises(Cancelled):
            self.exp(dest,"csv",plaintext=True,allow_plaintext_export=True,cancel=lambda:True)
        self.assertFalse(dest.exists())
        dest.write_bytes(b"untouched too")
        with self.assertRaises(FileExistsError):
            self.exp(dest,"csv",plaintext=True,allow_plaintext_export=True)
        self.assertEqual(dest.read_bytes(),b"untouched too")
        bad=copy.deepcopy(SCHEMA);bad["columns"][1]["type"]="INTEGER"
        another=self.d/"mismatch.csv"
        with self.assertRaisesRegex(ValueError,"manifest"):
            export_records(self.db,another,bad,"csv",LIB,plaintext=True,allow_plaintext_export=True)
        self.assertFalse(another.exists())
    def test_empty_tables(self):
        self.s.write_text("",encoding="utf-8")
        self.assertEqual(self.imp(plaintext=True)["records"],0)
        data=self.d/"out.csv"
        self.assertEqual(self.exp(data,"csv",plaintext=True,allow_plaintext_export=True)["records"],0)
        with data.open(newline="") as f:
            self.assertEqual(list(csv.reader(f)),[NAMES])
    def test_mutated_source_rejected_even_if_values_same(self):
        count=16384
        with self.s.open("w",encoding="utf-8") as out:
            for i in range(count):
                out.write(json.dumps(dict(zip(NAMES,(i,"word",None,None,i,0.125,False,None))),separators=(",",":"))+"\n")
        modified=False
        # Change only one whitespace byte; parsed values stay identical.
        content=self.s.read_text()
        self.s.write_text(" "+content)
        def mutate(_):
            nonlocal modified
            if not modified:
                with self.s.open("r+b") as f:
                    f.write(b"\t")
                modified=True
        with self.assertRaisesRegex(ValueError,"source changed"):
            import_records(self.s,self.db,SCHEMA,"jsonl",LIB,plaintext=True,progress=mutate)
        self.assertTrue(modified)
        self.assertFalse(self.db.exists())

if __name__=="__main__":
    unittest.main(verbosity=2)
