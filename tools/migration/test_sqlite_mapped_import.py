import tempfile,unittest,sqlite3,os,struct,hashlib
from pathlib import Path
from sqlite_mapped_import import migrate
from sqlite_to_atomdb import Database
class Mapped(unittest.TestCase):
 def test_real_infinity_rowid_and_no_clobber(self):
  with tempfile.TemporaryDirectory() as tmp:
   p=Path(tmp)/'source.sqlite';target=Path(tmp)/'dest.atomdb'
   c=sqlite3.connect(p);c.execute('CREATE TABLE "Mixed Case"("2b" INTEGER, measurement REAL, id TEXT)')
   c.executemany('INSERT INTO "Mixed Case" VALUES(?,?,?)',[(2,float('inf'),'x'),(3,-float('inf'),'မြန်မာ'),(4,2.5,'z'),(None,None,'null')]);c.commit();c.close()
   before=hashlib.sha256(p.read_bytes()).digest()
   r=migrate(p,target,os.environ['ATOMDB_NATIVE_LIBRARY'],b'fixture',lambda _:None)
   self.assertEqual(r['records'],4);self.assertEqual(r['tables'][0]['columns'][1]['codec'],'ieee754_binary64_big_endian')
   with Database(os.environ['ATOMDB_NATIVE_LIBRARY'],target,password=b'fixture') as db:
    rows=[];db.execute('SELECT measurement FROM mixed_case ORDER BY id',on_row=rows.append)
    self.assertEqual(rows,[(struct.pack('>d',float('inf')),),(struct.pack('>d',-float('inf')),),(struct.pack('>d',2.5),),(None,)])
   with self.assertRaises(FileExistsError):migrate(p,target,os.environ['ATOMDB_NATIVE_LIBRARY'],b'fixture',lambda _:None)
   self.assertEqual(before,hashlib.sha256(p.read_bytes()).digest())
if __name__=='__main__':unittest.main()
