"""Metadata regression fixtures only; no native SDK execution is claimed."""
import hashlib,json,shutil,subprocess,sys,tempfile,unittest
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
SDK=ROOT/'sdk/node';sys.path.insert(0,str(ROOT/'tools'))
from package_node_sdk import reject_casefold_collisions,package_tarball,prepare_trust,verify_after_install,npm_command,npm_environment,checked
sha=lambda b:hashlib.sha256(b).hexdigest()

class Metadata(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory();self.root=Path(self.tmp.name)
        self.pkg=self.root/'node_modules/@mratom/atomdb';self.pkg.mkdir(parents=True)
        self.target=subprocess.check_output(['node','-p','`${process.platform}-${process.arch}`'],text=True).strip()
        os_,arch=self.target.split('-');self.meta={'name':'@mratom/atomdb','version':'0.4.1','license':'Apache-2.0','os':[os_],'cpu':[arch],'files':['native']}
        self.original=(json.dumps(self.meta,indent=2)+'\n').encode()
        entries={'package.json':self.original,'PACKAGED-MANIFEST.json':self.original,'ATOMDB-PACKAGE.json':json.dumps({'version':'0.4.1','napi':8,'scope':'embedded only; fixture metadata','os':os_,'arch':arch}).encode(),f'native/{self.target}/atomdb.node':b'metadata fixture, not real native binary'}
        for name,b in entries.items():
            p=self.pkg/name;p.parent.mkdir(parents=True,exist_ok=True);p.write_bytes(b)
        (self.pkg/'CHECKSUMS.sha256').write_text(''.join(f'{sha(b)}  {name}\n' for name,b in entries.items()),encoding='utf-8',newline='\n')
        self.trusted=self.root/'trusted.sha256';shutil.copyfile(self.pkg/'CHECKSUMS.sha256',self.trusted)
        # Run exact consumer metadata checks, stopping before real native import.
        source=(SDK/'consumer-test.js').read_text().split("const {Database,int64}=require('@mratom/atomdb');",1)[0]
        assert 'original packaged package.json' in source
        self.verify=self.root/'metadata-only-qa.js';self.verify.write_text(source,encoding='utf-8')
    def tearDown(self):self.tmp.cleanup()
    def run_verify(self):return subprocess.run(['node',str(self.verify),str(self.trusted),sha(self.original)],cwd=self.root,text=True,capture_output=True)
    def write_installed(self,obj): (self.pkg/'package.json').write_text(json.dumps(obj),encoding='utf-8')
    def test_casefold_collision(self):
        with self.assertRaisesRegex(ValueError,'case-insensitive'):reject_casefold_collisions(['package.json','PACKAGE.json'])
        with self.assertRaisesRegex(ValueError,'case-insensitive'):reject_casefold_collisions(['licenses/Rust/LICENSE','licenses/rust/NOTICE'])
        reject_casefold_collisions(['package.json','ATOMDB-PACKAGE.json','PACKAGED-MANIFEST.json'])
    def test_exact_and_semantic(self):
        self.assertEqual(self.run_verify().returncode,0)
        self.write_installed(self.meta);r=self.run_verify();self.assertEqual(r.returncode,0,r.stderr);self.assertIn('semantic equivalence',r.stdout)
    def test_cpu_only_omission_and_inventory_row(self):
        self.write_installed({k:v for k,v in self.meta.items() if k!='cpu'})
        r=self.run_verify();self.assertEqual(r.returncode,0,r.stderr);self.assertIn('omitted cpu only',r.stdout)
        manifest=self.pkg/'CHECKSUMS.sha256';text=manifest.read_text();text=text.replace(sha(self.original)+'  package.json',sha((self.pkg/'package.json').read_bytes())+'  package.json');manifest.write_text(text)
        r=self.run_verify();self.assertEqual(r.returncode,0,r.stderr)
        manifest.write_text(text.replace(sha(self.original)+'  PACKAGED-MANIFEST.json','0'*64+'  PACKAGED-MANIFEST.json'));r=self.run_verify();self.assertNotEqual(r.returncode,0);self.assertIn('installed checksum row changed',r.stderr)
    def test_unexpected_fields(self):
        bad={k:v for k,v in self.meta.items() if k!='cpu'};bad['version']='9.9.9';self.write_installed(bad);r=self.run_verify();self.assertNotEqual(r.returncode,0);self.assertIn('Differing metadata fields: cpu,version',r.stderr)
    def test_canonical_tamper(self):
        self.write_installed({k:v for k,v in self.meta.items() if k!='cpu'});(self.pkg/'PACKAGED-MANIFEST.json').write_text(json.dumps(self.meta));r=self.run_verify();self.assertNotEqual(r.returncode,0);self.assertIn('trusted original npm manifest SHA',r.stderr)
    def test_missing_bundle_gate_rejects_before_addon(self):
        (self.pkg/'index.js').write_text((SDK/'index.js').read_text());(self.pkg/'ATOMDB-PACKAGE.json').unlink()
        r=subprocess.run(['node','-e',"require('@mratom/atomdb')"],cwd=self.root,capture_output=True,text=True);self.assertNotEqual(r.returncode,0);self.assertIn('package manifest missing',r.stderr)
    def test_real_offline_npm_metadata_fixture(self):
        pack=self.root/'archive.tgz';package_tarball(self.pkg,pack);proof,inventory=prepare_trust(self.pkg,pack,self.root)
        consumer=self.root/'consumer';consumer.mkdir();local=consumer/'atomdb-local.tgz';shutil.copyfile(pack,local)
        (consumer/'package.json').write_text(json.dumps({'name':'metadata-test','version':'1.0.0','private':True,'dependencies':{'@mratom/atomdb':'file:./atomdb-local.tgz'}}),encoding='utf-8')
        env=npm_environment(self.root);checked(*npm_command(),'install','--offline','--ignore-scripts','--no-audit','--no-fund',cwd=consumer,env=env,capture=True)
        shutil.copyfile(self.verify,consumer/'verify.js');qa=checked('node','verify.js',inventory,proof[2],cwd=consumer,env=env,capture=True)
        verify_after_install(self.pkg,pack,local,inventory,proof)
if __name__=='__main__':unittest.main()
