"""Execute with ATOMDB_NATIVE_LIBRARY set to the matching Rust library."""
import decimal,tempfile,unittest,uuid,os
from pathlib import Path
from atomdb import Database,ManagedDatabase,Unsigned,DateDays,TimeMicros,TimestampMicros,JsonText,AtomError
class TypedSDK(unittest.TestCase):
    def test_all_native_extended_types_exact_and_reopen(self):
        with tempfile.TemporaryDirectory() as tmp:
            p=Path(tmp)/"test.atomdb"
            expected=(Unsigned(1),uuid.UUID("00000000-1234-4567-89ab-abcdef012345"),decimal.Decimal("-123456789012345678901234567890.12345678"),DateDays(-719162),TimeMicros(86399999999),TimestampMicros(-1),JsonText('{"n":1.000,"m":"မြန်မာ","n":1e0}'))
            with Database(None,p,create=True,password=b"fixture") as db:
                db.execute("CREATE TABLE t(id UNSIGNED PRIMARY KEY,u UUID,d DECIMAL,day DATE,clock TIME,ts TIMESTAMP,j JSON)")
                db.execute_typed("INSERT INTO t VALUES(?,?,?,?,?,?,?)",expected)
                actual=db.query_typed("SELECT * FROM t WHERE id=?",(Unsigned(1),))[0]
                self.assertEqual(actual,expected);self.assertEqual(tuple(map(type,actual)),tuple(map(type,expected)))
                direct=db.get("t",Unsigned(1),typed=True)
                self.assertEqual(direct,expected);self.assertEqual(tuple(map(type,direct)),tuple(map(type,expected)))
                self.assertIsNone(db.get("t",2,typed=True))
                with self.assertRaises(AtomError):db.get("missing",1)
                with self.assertRaises(AtomError):db.get("t",1)
                for bad in (-1,1<<64,True,"1",1.5):
                    with self.assertRaises(AtomError):db.get("t",bad,typed=True)
                self.assertEqual(db.query_typed("SELECT id FROM t WHERE u=?",(expected[1],)),[(Unsigned(1),)])
                self.assertEqual(db.query_typed("SELECT JSON_VALUE(j,?),JSON_EXTRACT(j,'$.n') FROM t WHERE id=?",("$.m",Unsigned(1))),[("မြန်မာ",JsonText("1e0"))])
                self.assertEqual(db.query("SELECT JSON_VALUE(j,'$.m') FROM t WHERE JSON_VALUE(j,'$.m')=? AND id=?",("မြန်မာ",Unsigned(1))),[("မြန်မာ",)])
                with self.assertRaises(AtomError):db.query("SELECT JSON_EXTRACT(j,'$.n') FROM t")

                for bad in (decimal.Decimal("1e1000000"),decimal.Decimal("NaN"),DateDays(-719163),TimeMicros(86400000000),TimestampMicros(253402300800000000),JsonText("{")):
                    with self.assertRaises(AtomError):db.execute_typed("INSERT INTO t(id,u,d,day,clock,ts,j) VALUES (?,?,?,?,?,?,?)",(Unsigned(2),expected[1],bad if isinstance(bad,decimal.Decimal) else expected[2],bad if isinstance(bad,DateDays) else expected[3],bad if isinstance(bad,TimeMicros) else expected[4],bad if isinstance(bad,TimestampMicros) else expected[5],bad if isinstance(bad,JsonText) else expected[6]))
                with self.assertRaises(AtomError):db.execute("SELECT * FROM t WHERE ts=?",(TimestampMicros(-1),))
                with self.assertRaises(AtomError):db.query("SELECT * FROM t")
                with self.assertRaises(AtomError):db.query_typed("DELETE FROM t WHERE id=1")
                self.assertEqual(db.check(),(1,1))
            with Database(None,p,password=b"fixture") as db:
                self.assertEqual(db.query_typed("SELECT * FROM t"),[expected]);self.assertEqual(db.get("t",1,typed=True),expected)
                db.execute("CREATE TABLE b(id UNSIGNED PRIMARY KEY,s TEXT,b BLOB)")
                db.execute("INSERT INTO b VALUES(18446744073709551615,'မြန်မာ',x'00ff')")
                self.assertEqual(db.get("b",2**64-1),(Unsigned(2**64-1),"မြန်မာ",b"\x00\xff"))
                db.execute("UPDATE b SET s='new' WHERE id=18446744073709551615")
                self.assertEqual(db.get("b",2**64-1)[1],"new")
                db.execute("DELETE FROM b WHERE id=18446744073709551615")
                self.assertIsNone(db.get("b",2**64-1))
    def test_extended_sorted_bulk_exact_and_atomic(self):
        with tempfile.TemporaryDirectory() as tmp:
            p=Path(tmp)/"bulk.atomdb"
            row=(Unsigned(1),uuid.UUID("00000000-1234-4567-89ab-abcdef012345"),decimal.Decimal("-123.00001"),DateDays(-719162),TimeMicros(86399999999),TimestampMicros(-1),JsonText('{"n":1.000,"m":"မြန်မာ","n":1e0}'))
            with Database(None,p,create=True,password=b"fixture") as db:
                db.execute("CREATE TABLE t(id UNSIGNED PRIMARY KEY,u UUID,d DECIMAL,day DATE,clock TIME,ts TIMESTAMP,j JSON)")
                with self.assertRaises(AtomError):db.bulk_insert_sorted("t",[row])
                self.assertEqual(db.check(),(1,0))
                for bad in (row[:6]+(JsonText("{"),),row[:3]+(DateDays(-719163),)+row[4:],row[:2]+(decimal.Decimal("NaN"),)+row[3:]):
                    with self.assertRaises(AtomError):db.bulk_insert_sorted("t",[row,(Unsigned(2),)+bad[1:]],typed=True)
                    self.assertEqual(db.check(),(1,0))
                self.assertEqual(db.bulk_insert_sorted("t",[row],typed=True),1)
            with Database(None,p,password=b"fixture") as db:
                actual=db.get("t",1,typed=True);self.assertEqual(actual,row);self.assertEqual(tuple(map(type,actual)),tuple(map(type,row)))
    @unittest.skipUnless(os.name=="posix","managed local database requires Unix")
    def test_direct_managed_lookup_survives_data_key_rotation(self):
        with tempfile.TemporaryDirectory() as tmp:
            p=Path(tmp)/"managed";mg=bytes(range(32))
            with ManagedDatabase(None,p,password=b"old fixture",management_key=mg,create=True) as db:
                db.execute("CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO t VALUES(1,'မြန်မာ')")
                self.assertEqual(db.get("t",1),(Unsigned(1),"မြန်မာ"))
                self.assertEqual(db.rotate_data_key(0,b"new fixture"),1)
                self.assertEqual(db.get("t",1),(Unsigned(1),"မြန်မာ"))
                floor=db.checkpoint()
            with ManagedDatabase(None,p,password=b"new fixture",management_key=mg,minimum_checkpoint=floor) as db:
                self.assertEqual(db.get("t",1),(Unsigned(1),"မြန်မာ"))
                self.assertIsNone(db.get("t",2))
if __name__=="__main__":unittest.main()
