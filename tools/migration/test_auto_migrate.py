import os,sqlite3,tempfile,unittest
from pathlib import Path
from migrate import detect,inspect,migrate
from atomdb import Database,Unsigned
class AutoMigrate(unittest.TestCase):
    def test_detect_header_and_native_strict(self):
        with tempfile.TemporaryDirectory() as d:
            src=Path(d)/'wrong-extension.data';dest=Path(d)/'new.atomdb'
            with sqlite3.connect(src) as db:
                db.execute('CREATE TABLE t(id INTEGER PRIMARY KEY,x TEXT NOT NULL)');db.execute("INSERT INTO t VALUES(1,'မြန်မာ')")
            self.assertEqual(detect(source_file=src),'sqlite')
            self.assertEqual(inspect(source_file=src)['mode'],'strict')
            original=src.read_bytes();r=migrate(src,None,dest,os.getenv('ATOMDB_NATIVE_LIBRARY'),b'fixture',progress=lambda _:None)
            self.assertEqual(r['records'],1);self.assertEqual(src.read_bytes(),original)
            with Database(None,dest,password=b'fixture') as db:self.assertEqual(db.get('t',1),(Unsigned(1),'မြန်မာ'))
    def test_detect_unimplemented_without_connect(self):
        for dsn,kind in [('mysql://not-real/db','mysql'),('mongodb+srv://not-real/db','mongodb')]:
            self.assertEqual(detect(source_dsn=dsn),kind);self.assertEqual(inspect(source_dsn=dsn)['mode'],'unsupported')
        self.assertEqual(detect(source_dsn='postgresql://not-real/db'),'postgresql')
    def test_reject_unknown_file(self):
        with tempfile.TemporaryDirectory() as d:
            src=Path(d)/'a.sqlite';src.write_bytes(b'not sqlite')
            with self.assertRaises(ValueError):detect(source_file=src)
if __name__=='__main__':unittest.main()
