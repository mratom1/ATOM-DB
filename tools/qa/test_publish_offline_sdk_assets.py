import json,tempfile,sys,unittest
from pathlib import Path
from unittest.mock import patch
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
import publish_verified_offline_sdk_assets as p
class Gate(unittest.TestCase):
 def test_exact_source_and_manifest_digest(self):
  with tempfile.TemporaryDirectory() as d:
   base=Path(d);(base/"release").mkdir()
   f=base/"release/npm-packages-0.4.1.json"
   f.write_text(json.dumps({"source":p.SOURCE,"version":p.VERSION}))
   a={"tag":p.TAG,"target":p.SOURCE,"version":p.VERSION,"node_manifest_sha256":p.sha256(f)}
   with patch.object(p,"ROOT",base):
    self.assertEqual(set(p.verify_approval(a)),{"node"})
    f.write_text("{}")
    with self.assertRaises(ValueError):p.verify_approval(a)
    with self.assertRaises(ValueError):p.verify_approval({**a,"target":"0"*40})
 def test_conflicting_release_asset_never_overwritten(self):
  with tempfile.TemporaryDirectory() as d:
   base=Path(d);f=base/"sdk.tgz";f.write_bytes(b"test")
   r={"assets":[{"name":"sdk.tgz","size":4,"digest":"sha256:"+"0"*64}]}
   with patch.object(p,"check_release",return_value=r),patch.object(p,"gh") as gh:
    with self.assertRaises(ValueError):p.upload([f],base)
    gh.assert_not_called()
 def test_appended_asset_hash_and_previous_assets_unchanged(self):
  with tempfile.TemporaryDirectory() as d:
   base=Path(d);f=base/"sdk.tgz";f.write_bytes(b"test")
   old={"name":"old.zip","size":1,"digest":"sha256:"+"a"*64}
   asset={"name":f.name,"size":f.stat().st_size,"digest":"sha256:"+p.sha256(f)}
   current={"assets":[old]}
   def fake_gh(*a):
    if a[:2]==("release","upload"):current["assets"].append(asset)
    elif a[:2]==("release","download"):(base/"readback"/f.name).write_bytes(f.read_bytes())
    else:self.fail(str(a))
   with patch.object(p,"check_release",return_value=current),patch.object(p,"gh",side_effect=fake_gh) as gh:
    p.upload([f],base);self.assertEqual(gh.call_count,2)
    self.assertEqual(current["assets"],[old,asset])
if __name__=="__main__": unittest.main()

