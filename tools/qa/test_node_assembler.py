"""Metadata/checksum-only unit fixtures; these are NOT native SDK tests."""
import json,sys,tarfile,tempfile,unittest
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
import assemble_node_sdk as a

class Assembly(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory();self.root=Path(self.tmp.name);self.commit='b'*40;self.inputs=[]
        for os_,cpu in sorted(a.EXPECTED):
            folder=self.root/f'{os_}-{cpu}';folder.mkdir();src=folder/'package';src.mkdir()
            def write(rel,value):
                f=src/rel;f.parent.mkdir(exist_ok=True,parents=True);f.write_text(value)
            for rel in a.SHARED:write(rel,'unit fixture '+rel)
            node={'name':'@mratom/atomdb','version':'0.4.2','license':'Apache-2.0','private':True,'scripts':{},'os':[os_],'cpu':[cpu]}
            write('package.json',json.dumps(node));write('PACKAGED-MANIFEST.json',json.dumps(node));write('ATOMDB-PACKAGE.json',json.dumps({'commit':self.commit,'node':'v24.24.0','napi':8,'version':'0.4.2','scope':'embedded only; metadata fixture','os':os_,'arch':cpu}))
            write(f'native/{os_}-{cpu}/atomdb.node','fixture only');write(f'native/{os_}-{cpu}/{a.LIB[os_]}','fixture only')
            write('third-party-licenses/DEPENDENCY-LICENSES.txt',os_+' '+cpu+'\n');write('third-party-licenses/example/LICENSE','fixture license')
            write('CHECKSUMS.sha256',''.join(f'{a.sha(f)}  {rel}\n' for rel,f in sorted(a.files(src).items())))
            pack=folder/'fixture.tgz'
            with tarfile.open(pack,'w:gz') as t:t.add(src,arcname='package')
            Path(str(pack)+'.sha256').write_text(f'{a.sha(pack)}  {pack.name}\n')
            (folder/'PACKAGED_NODE_TEST_RESULT.txt').write_text('NODE SDK: real encrypted create (synthetic report used only for unit test)\nNODE SDK: offline npm consumer import and embedded-only remote gate passed\nNODE PQ-ONLY: native atomic/rollback/generation, exact reopen, ML-KEM owner rotation and downgrade denial PASS\nNODE SDK real adaptive PQ create, exact row, anchor reopen PASS\n')
            self.inputs.append(pack)
    def tearDown(self): self.tmp.cleanup()
    def test_private_and_public(self):
        for pub in (False,True):
            dst=self.root/str(pub);dst.mkdir();a.assemble(self.inputs,dst,self.commit,pub)
            node=json.loads((dst/'package.json').read_text());self.assertEqual(node['private'],not pub);self.assertEqual('publishConfig' in node,pub)
            self.assertEqual(len(list((dst/'native').iterdir())),6)
            self.assertEqual((dst/'package.json').read_bytes(),(dst/'PACKAGED-MANIFEST.json').read_bytes())
            self.assertEqual(len((dst/'third-party-licenses/DEPENDENCY-LICENSES.txt').read_text().splitlines()),6)
    def test_wrong_commit(self):
        dst=self.root/'wrong';dst.mkdir()
        with self.assertRaises(ValueError):a.assemble(self.inputs,dst,'a'*40,False)
    def test_missing_platform(self):
        dst=self.root/'missing';dst.mkdir()
        with self.assertRaises(ValueError):a.assemble(self.inputs[:-1],dst,self.commit,False)
    def test_returned_digest_is_whole_native_tarball(self):
        pack=self.inputs[0]
        _,_,_,_,digest=a.verify_tarball(pack,self.root/'hash-readback',self.commit)
        self.assertEqual(digest,a.sha(pack))
        self.assertEqual(digest,Path(str(pack)+'.sha256').read_text().split()[0])
    def test_bad_archive_hash(self):
        with self.inputs[0].open('ab') as f:f.write(b'corrupt')
        dst=self.root/'corrupt';dst.mkdir()
        with self.assertRaises(ValueError):a.assemble(self.inputs,dst,self.commit,False)
if __name__=='__main__':unittest.main()
