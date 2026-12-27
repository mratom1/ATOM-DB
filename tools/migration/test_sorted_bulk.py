import tempfile,unittest,sys,os
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[2]/'sdk/python'))
from atomdb import Database,Unsigned,TimestampMicros,AtomError
class SortedBulk(unittest.TestCase):
 def test_exact_and_rollback(self):
    with tempfile.TemporaryDirectory() as tmp:
      p=Path(tmp)/'test.atomdb'
      with Database(None,p,create=True,password=b'fixture') as db:
       db.execute('CREATE TABLE r(id UNSIGNED PRIMARY KEY,word TEXT,n INTEGER)')
       def broken():
        yield (1,'temporary',-1)
        raise ValueError('cancel fixture')
       with self.assertRaises(ValueError):db.bulk_insert_sorted('r',broken())
       self.assertEqual(db.check(),(1,0))
       for invalid in [[(2,'a',1),(1,'b',2)],[(1,'a',1),(1,'b',2)],[(1,'bad')]]:
        with self.assertRaises(AtomError):db.bulk_insert_sorted('r',invalid)
        self.assertEqual(db.check(),(1,0))
       self.assertEqual(db.bulk_insert_sorted('r',((i,'မြန်မာ',-i) for i in range(10000))),10000)
       with self.assertRaises(AtomError):db.bulk_insert_sorted('r',[(10000,'bad',1)])
       db.execute('CREATE TABLE ts(id UNSIGNED PRIMARY KEY,t TIMESTAMP)')
       self.assertEqual(db.bulk_insert_sorted('ts',[(0,TimestampMicros(-1)),(2,TimestampMicros(1000000))]),2)
       db.execute('CREATE TABLE indexed(id UNSIGNED PRIMARY KEY,x TEXT); CREATE INDEX ix ON indexed(x)')
       with self.assertRaises(AtomError):db.bulk_insert_sorted('indexed',[(1,'x')])
      with Database(None,p,password=b'fixture') as db:
       self.assertEqual(db.check(),(3,10002));got=[]
       db.execute('SELECT * FROM r ORDER BY id',on_row=got.append)
       self.assertEqual(got,[(Unsigned(i),'မြန်မာ',-i) for i in range(10000)])
if __name__=='__main__':unittest.main()
