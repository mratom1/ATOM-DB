import pathlib,tempfile,unittest,json,base64
import records as r
SPEC={"table":"items","columns":[{"name":"id","type":"UNSIGNED","nullable":False},{"name":"name","type":"TEXT","nullable":False},{"name":"data","type":"BLOB","nullable":True}]}
PASSWORD=b"json array disposable fixture"
class JsonArrayTest(unittest.TestCase):
 def test_exact_roundtrip_pretty_and_single_line(self):
  with tempfile.TemporaryDirectory() as td:
   p=pathlib.Path(td);src=p/"data.json";db=p/"native.atomdb";out=p/"out.json"
   rows=[{"id":2**64-1,"name":"မြန်မာ \" [}","data":base64.b64encode(b"\x00\xff").decode()},{"id":0,"name":"newline\nbackslash\\","data":None}]
   src.write_text(json.dumps(rows,ensure_ascii=False,indent=2),encoding="utf-8")
   original=src.read_bytes()
   self.assertEqual(r.import_records(src,db,SPEC,"json",password=PASSWORD,progress=lambda _:None)["records"],2)
   self.assertEqual(r.export_records(db,out,SPEC,"json",password=PASSWORD,allow_plaintext_export=True,progress=lambda _:None)["records"],2)
   self.assertEqual(json.loads(out.read_text()),sorted(rows,key=lambda v:v["id"]))
   self.assertEqual(src.read_bytes(),original)
   row={"id":1,"name":"x","data":""}
   for malformed in ["[", "[{},]", "[{},]", "[{"+'"id":1,"id":2,"name":"x","data":null}]',json.dumps([row])+"{}","[[]]"]:
    src.write_text(malformed)
    with self.assertRaises(ValueError):r.import_records(src,p/"bad.atomdb",SPEC,"json",password=PASSWORD)
    self.assertFalse((p/"bad.atomdb").exists())
 def test_empty_array(self):
  with tempfile.TemporaryDirectory() as td:
   p=pathlib.Path(td);src=p/"empty.json";src.write_text(" [ ] \n")
   db=p/"empty.atomdb";out=p/"out.json"
   self.assertEqual(r.import_records(src,db,SPEC,"json",password=PASSWORD)["records"],0)
   r.export_records(db,out,SPEC,"json",password=PASSWORD,allow_plaintext_export=True)
   self.assertEqual(json.loads(out.read_text()),[])
if __name__=="__main__":unittest.main()
