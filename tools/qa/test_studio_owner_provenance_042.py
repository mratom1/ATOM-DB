"""Local ephemeral test key; never uses owner private key or publishes."""
import base64,copy,hashlib,json,subprocess,sys,tempfile,unittest
from pathlib import Path
from unittest.mock import patch
ROOT=Path(__file__).resolve().parents[2];sys.path.insert(0,str(ROOT/'tools'))
import studio_owner_provenance_042 as r

def enc(b):return base64.urlsafe_b64encode(b).rstrip(b'=').decode('ascii')
def canonical(x):return json.dumps(x,sort_keys=True,separators=(',',':'),ensure_ascii=True).encode('ascii')
class OwnerProof(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory();self.addCleanup(self.tmp.cleanup);self.d=Path(self.tmp.name)
        self.key=self.d/'key.pem';subprocess.run(['openssl','genpkey','-algorithm','ED25519','-out',str(self.key)],check=True,capture_output=True)
        pub=subprocess.run(['openssl','pkey','-in',str(self.key),'-pubout','-outform','DER'],check=True,capture_output=True).stdout
        self.keypatch=patch.object(r,'OWNER_KEY',enc(pub[-32:]));self.keypatch.start();self.addCleanup(self.keypatch.stop)
        self.pub=self.d/'public';self.pub.mkdir()
        installer=b'installer bytes';(self.pub/'app.exe').write_bytes(installer);qa=b'owner upgrade pass';(self.pub/'PACKAGE-QA.txt').write_bytes(qa)
        sha=r.digest(installer);(self.pub/'verified-installer.sha256').write_text(sha+'  app.exe\n')
        self.manifest={'version':'0.4.2','platform':'windows','arch':'x64','build_id':'test-build','files':[{'path':'atomdb.dll','sha256':'f'*64,'bytes':9}]}
        mt=self.sign(self.manifest,'ASPRM1',r.MANIFEST_DOMAIN);(self.pub/'studio-pro-release.manifest').write_text(mt+'\n')
        self.obj={'schema':1,'scope':r.SCOPE,'version':'0.4.2','product':'ATOM DB Studio Pro','platform':'windows-x64','core_target':r.TARGET,'engine_source':r.ENGINE,'studio_source':'b'*40,'build':{'run':123,'job':1,'artifact_id':9,'outer_sha256':'a'*64,'compile_command':'cargo actual','native_path':'atomdb.dll','native_sha256':'f'*64,'native_bytes':9},'qa':{'upgrade':True,'signed_inventory':True,'launch':True,'report_sha256':r.digest(qa)},'installer':{'release_id':7,'asset_id':8,'filename':'app.exe','sha256':sha,'bytes':len(installer),'manifest_sha256':r.digest((self.pub/'studio-pro-release.manifest').read_bytes()),'manifest_token_sha256':r.digest(mt.encode('ascii')),'build_id':'test-build'}}
        self.release={'id':7,'assets':[{'id':8,'name':'app.exe','size':len(installer),'digest':'sha256:'+sha}]}
        self.pinpatch=patch.dict(r.EXPECTED_PAYLOAD_SHA,{'windows-x64':r.digest(canonical(self.obj))});self.pinpatch.start();self.addCleanup(self.pinpatch.stop)
    def sign(self,obj,prefix='ASPRP1',domain=r.PROVENANCE_DOMAIN):
        raw=canonical(obj);msg=self.d/'msg';sig=self.d/'sig'
        msg.write_bytes(domain+raw);subprocess.run(['openssl','pkeyutl','-sign','-inkey',str(self.key),'-rawin','-in',str(msg),'-out',str(sig)],check=True,capture_output=True)
        return prefix+'.'+enc(raw)+'.'+enc(sig.read_bytes())
    def proof(self,obj=None,**kw):return {'kind':'owner-signed-studio-native-rebuild','platform':'windows-x64','provenance_token':self.sign(obj if obj is not None else self.obj,**kw)}
    def test_valid(self):
        v=r.verify_provenance_token(self.proof(),r.TARGET);self.assertTrue(r.verify_public_installer(v,self.release,self.pub))
    def test_wrong_domain(self):
        with self.assertRaises(ValueError):r.verify_provenance_token(self.proof(domain=r.MANIFEST_DOMAIN),r.TARGET)
    def test_wrong_key(self):
        p=self.proof()
        with patch.object(r,'OWNER_KEY',enc(b'x'*32)):
            with self.assertRaises(ValueError):r.verify_provenance_token(p,r.TARGET)
    def test_malicious_resigned_payload(self):
        for path,value in [(('engine_source',),'c'*40),(('core_target',),'a'*40),(('scope',),'other'),(('platform',),'linux-x64'),(('build','native_sha256'),'e'*64),(('build','run'),987),(('build','outer_sha256'),'d'*64),(('build','compile_command'),'different'),(('qa','upgrade'),False),(('installer','manifest_sha256'),'c'*64),(('installer','sha256'),'c'*64)]:
            x=copy.deepcopy(self.obj);p=x
            for k in path[:-1]:p=p[k]
            p[path[-1]]=value
            with self.subTest(path=path):
                with self.assertRaises(ValueError):r.verify_provenance_token(self.proof(x),r.TARGET)
    def test_wrong_target(self):
        with self.assertRaises(ValueError):r.verify_provenance_token(self.proof(),'a'*40)
    def test_unproven_fields(self):
        p=self.proof();p['claimed_same_input']=True
        with self.assertRaises(ValueError):r.verify_provenance_token(p,r.TARGET)
    def test_manifest_tampered(self):
        p=self.pub/'studio-pro-release.manifest';p.write_bytes(p.read_bytes()+b'X')
        with self.assertRaises(ValueError):r.verify_public_installer(self.obj,self.release,self.pub)
    def test_installer_tampered(self):
        (self.pub/'app.exe').write_bytes(b'tampered')
        with self.assertRaises(ValueError):r.verify_public_installer(self.obj,self.release,self.pub)
    def test_actual_asset_id_tampered(self):
        self.release['assets'][0]['id']=99
        with self.assertRaises(ValueError):r.verify_public_installer(self.obj,self.release,self.pub)
    def test_native_signed_inventory_wrong(self):
        obj=copy.deepcopy(self.obj);obj['build']['native_sha256']='e'*64
        with self.assertRaises(ValueError):r.verify_public_installer(obj,self.release,self.pub)
    def test_qa_tampered(self):
        (self.pub/'PACKAGE-QA.txt').write_bytes(b'tampered')
        with self.assertRaises(ValueError):r.verify_public_installer(self.obj,self.release,self.pub)
    def test_signature_tampered(self):
        p=self.proof();x=p['provenance_token'].split('.');x[2]=enc(b'Z'*64);p['provenance_token']='.'.join(x)
        with self.assertRaises(ValueError):r.verify_provenance_token(p,r.TARGET)
if __name__=='__main__':unittest.main()
