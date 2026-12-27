import pathlib,os,tempfile,unittest,struct
import pyarrow as pa, pyarrow.parquet as pq
import records as r
SPEC={"table":"items","columns":[{"name":"id","type":"UNSIGNED","nullable":False},{"name":"n","type":"INTEGER","nullable":False},{"name":"amount","type":"REAL","nullable":True},{"name":"active","type":"BOOLEAN","nullable":False},{"name":"name","type":"TEXT","nullable":True},{"name":"data","type":"BLOB","nullable":True}],"indexes":[{"name":"ix_name","column":"name","unique":False}]}
PASSWORD=b"disposable parity fixture"
class ParquetTest(unittest.TestCase):
 def test_exact_roundtrip_and_fences(self):
  with tempfile.TemporaryDirectory() as td:
   p=pathlib.Path(td);source=p/"data.parquet";db=p/"native.atomdb";out=p/"out.parquet";copy=p/"copy.atomdb"
   rows=[(2**64-1,-2**63,-0.0,True,"မြန်မာ",b"\x00\xff"),(0,2**63-1,1.25,False,None,b""),(4,-1,None,True,"",None)]
   schema=r._arrow_schema(SPEC["columns"])
   pq.write_table(pa.Table.from_arrays([pa.array([v[i] for v in rows],type=schema.field(i).type) for i in range(len(schema))],schema=schema),source,row_group_size=2,write_page_checksum=True)
   before=source.read_bytes()
   self.assertEqual(r.import_records(source,db,SPEC,"parquet",password=PASSWORD,key=b"x"*32,progress=lambda _:None)["records"],3)
   self.assertEqual(source.read_bytes(),before);original=db.read_bytes()
   with self.assertRaises(FileExistsError):r.import_records(source,db,SPEC,"parquet",password=PASSWORD)
   self.assertEqual(db.read_bytes(),original)
   with self.assertRaises(ValueError):r.export_records(db,out,SPEC,"parquet",password=PASSWORD,key=b"x"*32)
   self.assertFalse(out.exists())
   self.assertEqual(r.export_records(db,out,SPEC,"parquet",password=PASSWORD,key=b"x"*32,allow_plaintext_export=True,progress=lambda _:None)["records"],3)
   with out.open("rb") as f:
    values=list(r._records(r.ParquetInput(f),SPEC["columns"],"parquet"))
   expected=sorted([r._row(row,SPEC["columns"],"parquet") for row in rows],key=lambda row:row[0])
   self.assertTrue(all(r._exact(a,b) for a,b in zip(values,expected)))
   self.assertEqual(r.import_records(out,copy,SPEC,"parquet",password=PASSWORD,progress=lambda _:None)["records"],3)
   self.assertEqual(db.read_bytes(),original)
   with self.assertRaises(r.Cancelled):r.import_records(source,p/"cancel.atomdb",SPEC,"parquet",password=PASSWORD,cancel=lambda:True)
   self.assertFalse((p/"cancel.atomdb").exists())
 def test_reject_wrong_schema_and_corrupt_footer(self):
  with tempfile.TemporaryDirectory() as td:
   p=pathlib.Path(td);src=p/"bad.parquet"
   pq.write_table(pa.table({"id":pa.array([1],type=pa.int64()),"n":[2]}),src)
   with self.assertRaises(ValueError):r.import_records(src,p/"bad.atomdb",SPEC,"parquet",password=PASSWORD)
   self.assertFalse((p/"bad.atomdb").exists())
   src.write_bytes(b"PAR1"+b"bad data"+b"\xff\xff\xff\xffPAR1")
   with self.assertRaises(ValueError):r.import_records(src,p/"bad.atomdb",SPEC,"parquet",password=PASSWORD)
   self.assertFalse((p/"bad.atomdb").exists())
if __name__=="__main__":unittest.main()
