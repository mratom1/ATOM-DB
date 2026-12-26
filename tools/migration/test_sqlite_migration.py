"""Execute real migration against compiled C ABI; no mocked engine."""
import hashlib, os, sqlite3, tempfile, time, unittest
from contextlib import closing
from pathlib import Path
from sqlite_to_atomdb import migrate,inspect_source
from atomdb import Database,AtomError,Unsigned

LIB=os.environ["ATOMDB_NATIVE_LIBRARY"]
PW=b"fixture migration secret"
KEY=b"Q"*32
def sha(p):
    h=hashlib.sha256()
    with p.open("rb") as f:
        for block in iter(lambda:f.read(65536),b""):h.update(block)
    return h.hexdigest()
def make(path,n):
    with closing(sqlite3.connect(path)) as c,c:
        c.execute("CREATE TABLE words(id INTEGER PRIMARY KEY, word TEXT NOT NULL, n INTEGER, value REAL, payload BLOB)")
        c.execute("CREATE TABLE category(id INTEGER PRIMARY KEY, name TEXT)")
        c.executemany("INSERT INTO category VALUES(?,?)",[(0,"မြန်မာ"),(1,None)])
        c.execute("CREATE INDEX ix_words ON words(word)")
        c.execute("CREATE UNIQUE INDEX ix_num ON words(n)")
        c.executemany("INSERT INTO words VALUES(?,?,?,?,?)",((i,"မြန်မာ😀"+str(i) if i%13 else "",-i,float(i)/8 if i%7 else None,bytes([i%256,0]) if i%9 else b"") for i in range(n)))
class Tests(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory();self.d=Path(self.tmp.name)
        self.s=self.d/"source.sqlite";self.out=self.d/"target.atomdb"
    def tearDown(self):self.tmp.cleanup()
    def test_real_encrypted_migration_and_reopen(self):
        make(self.s,1024);before=sha(self.s)
        r=migrate(self.s,self.out,LIB,password=PW,key=KEY,progress=lambda _:None)
        self.assertEqual(r["records"],1026);self.assertEqual(r["tables"],2)
        self.assertEqual(sha(self.s),before)
        with Database(LIB,self.out,password=PW,key=KEY) as db:
            got=[];db.execute("SELECT word,n,value,payload FROM words WHERE id=?",(Unsigned(257),),got.append)
            self.assertEqual(got,[("မြန်မာ😀257",-257,32.125,b"\x01\x00")])
            self.assertEqual(db.check(),(2,1026))
        with self.assertRaises(AtomError):Database(LIB,self.out,password=b"wrong",key=KEY)
        with self.assertRaises(FileExistsError):migrate(self.s,self.out,LIB,password=PW,key=KEY)
    def test_schema_plan_does_not_touch_source_and_includes_similarly_named_table(self):
        with closing(sqlite3.connect(self.s)) as c,c:
            c.execute("CREATE TABLE sqlitex_words(id INTEGER PRIMARY KEY, v TEXT)")
        before=sha(self.s)
        plan=inspect_source(self.s)
        self.assertEqual(plan[0]["table"],"sqlitex_words")
        self.assertEqual(sha(self.s),before);self.assertFalse(self.out.exists())
    def test_unsupported_schema_and_source_unchanged(self):
        with closing(sqlite3.connect(self.s)) as c,c:c.execute("CREATE TABLE unsupported(id INTEGER PRIMARY KEY, v TEXT DEFAULT 'x')")
        before=sha(self.s)
        with self.assertRaises(ValueError):migrate(self.s,self.out,LIB,password=PW)
        self.assertFalse(self.out.exists());self.assertEqual(sha(self.s),before)
    def test_negative_key_denial(self):
        with closing(sqlite3.connect(self.s)) as c,c:
            c.execute("CREATE TABLE words(id INTEGER PRIMARY KEY,v TEXT)");c.execute("INSERT INTO words VALUES(-1,'x')")
        with self.assertRaises(ValueError):migrate(self.s,self.out,LIB,password=PW)
        self.assertFalse(self.out.exists())
    def test_dynamic_type_denial(self):
        with closing(sqlite3.connect(self.s)) as c,c:
            c.execute("CREATE TABLE words(id INTEGER PRIMARY KEY,v INTEGER)");c.execute("INSERT INTO words VALUES(1,'bad')")
        with self.assertRaises(ValueError):migrate(self.s,self.out,LIB,password=PW)
        self.assertFalse(self.out.exists())
if __name__=="__main__":unittest.main(verbosity=2)
