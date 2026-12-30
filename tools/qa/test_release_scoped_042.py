"""No network/publish: exact scoped release fail-closed tests."""
import copy,json,sys,tempfile,unittest
from pathlib import Path
from unittest.mock import patch
ROOT=Path(__file__).resolve().parents[2];sys.path.insert(0,str(ROOT/'tools'))
import publish_release_scoped_042 as r
import publish_release_042 as strict
from qa.test_release_042_gate import manifest,H,S
from qa.test_release_website_metadata import fixture
from release_website_metadata_scoped_042 import metadata
from release_website_metadata import metadata as full_metadata
def scoped():
    m=manifest()
    for e in m['native']:
        e.update(source=r.TARGET,run=r.RUNS[r.NATIVE_GATE[e['platform']]])
        if e['platform']=='android':e['runtime'].update(source=r.TARGET,run=r.RUNS['android'])
    for e in m['browser']:e.update(source=r.TARGET,run=r.RUNS['adaptive'])
    for e in m['macos_validation']:e.update(source=r.TARGET,run=r.RUNS['apple'],artifact=e['artifact'].replace(S,r.TARGET))
    return dict(m,target=r.TARGET,validation_runs=r.RUNS.copy(),scope=r.SCOPE,studio_missing_os=['macos'],tooling_commit=S)
def trees():
    a={'src/lib.rs':('100644','blob','1'),'.github/workflows/publish-node-registry.yml':('100644','blob','2'),'.github/workflows/publish-python-registry.yml':('100644','blob','2'),'tools/publish_release_042.py':('100644','blob','3'),'Cargo.lock':('100644','blob','4')}
    b=dict(a,**{k:('100644','blob','5') for k in r.SCOPE_FILES})
    c=dict(b,**{k:('100644','blob','6') for k in r.APPROVAL_FILES})
    return a,b,c
class Scope(unittest.TestCase):
    def test_exact_scope_and_strict_separate(self):
        r.check_manifest(scoped())
        with self.assertRaises(ValueError):strict.check_manifest(scoped())
    def test_undeclared_scope_rejected(self):
        m=scoped();m.pop('scope')
        with self.assertRaises(ValueError):r.check_manifest(m)
    def test_missing_core_platform_rejected(self):
        m=scoped();m['native'].pop()
        with self.assertRaises(ValueError):r.check_manifest(m)
    def test_wrong_run_rejected(self):
        m=scoped();m['validation_runs']['apple']+=1
        with self.assertRaises(ValueError):r.check_manifest(m)
    def test_wrong_target_rejected(self):
        m=scoped();m['target']=S
        with self.assertRaises(ValueError):r.check_manifest(m)
    def test_wrong_missing_os_rejected(self):
        m=scoped();m['studio_missing_os']=[]
        with self.assertRaises(ValueError):r.check_manifest(m)
    def test_tree_exact(self):r.verify_tree_scope(*trees())
    def test_core_input_changed(self):
        a,b,c=trees();b['Cargo.lock']=c['Cargo.lock']=('100644','blob','9')
        with self.assertRaises(ValueError):r.verify_tree_scope(a,b,c)
    def test_package_script_changed(self):
        a,b,c=trees();b['tools/prepare_python_distribution.py']=c['tools/prepare_python_distribution.py']=('100644','blob','9')
        with self.assertRaises(ValueError):r.verify_tree_scope(a,b,c)
    def test_after_review_tool_tampered(self):
        a,b,c=trees();c['tools/publish_release_scoped_042.py']=('100644','blob','9')
        with self.assertRaises(ValueError):r.verify_tree_scope(a,b,c)
    def test_existing_full_path_tampered(self):
        a,b,c=trees();b['tools/publish_release_042.py']=c['tools/publish_release_042.py']=('100644','blob','9')
        with self.assertRaises(ValueError):r.verify_tree_scope(a,b,c)
    def test_incomplete_tree_rejected(self):
        with patch.object(r,'api',side_effect=[{'sha':S,'tree':{'sha':S}},{'truncated':True,'tree':[]}]):
            with self.assertRaises(ValueError):r.tree_blobs(S)
    def test_scoped_approval(self):
        with tempfile.TemporaryDirectory() as d:
            p=Path(d)/'manifest';p.write_text(json.dumps(scoped()))
            a={'project':'ATOM DB','version':'0.4.2','manifest_sha256':r.sha256(p),'publish':True,'scope':r.SCOPE,'studio_missing_os':['macos'],'target':r.TARGET,'tooling_commit':S}
            r.verify_approval(p,a)
            for key in ('scope','studio_missing_os','tooling_commit'):
                b=copy.deepcopy(a);b.pop(key)
                with self.assertRaises(ValueError):r.verify_approval(p,b)
    def test_scoped_metadata_and_full_rejection(self):
        with tempfile.TemporaryDirectory() as d:
            p=Path(d);m=fixture(p);m.update(scope=r.SCOPE,studio_missing_os=['macos']);(p/'RELEASE-MANIFEST.json').write_text(json.dumps(m))
            s=json.loads((p/'STUDIO-VERIFIED-RELEASES.json').read_text());s.update(scope=r.SCOPE,studio_missing_os=['macos']);s['platforms'].pop();(p/'STUDIO-VERIFIED-RELEASES.json').write_text(json.dumps(s))
            out=metadata(p,True)
            self.assertEqual(set(out),{'version','approved_for_publication','core_tag','source_commit','native','offline','studio','integrity'})
            self.assertEqual(len(out['native']),8);self.assertEqual(len(out['offline']),7);self.assertEqual(len(out['integrity']),2);self.assertEqual({a['platform'] for a in out['studio']},{'windows-x64','linux-x64'})
            with self.assertRaises(ValueError):full_metadata(p,True)
            with self.assertRaises(ValueError):metadata(p,False)
            s['platforms'].pop();(p/'STUDIO-VERIFIED-RELEASES.json').write_text(json.dumps(s))
            with self.assertRaises(ValueError):metadata(p,True)
    def test_studio_scope_rejected_early(self):
        with tempfile.TemporaryDirectory() as d:
            p=Path(d)/'studio';m=scoped()
            for bad in ([],[{'os':'windows'}],[{'os':'windows'},{'os':'macos'}],[{'os':'windows'},{'os':'linux'},{'os':'macos'}]):
                p.write_text(json.dumps(dict(version=r.VERSION,target=r.TARGET,scope=r.SCOPE,studio_missing_os=['macos'],platforms=bad)))
                m['studio_manifest_sha256']=r.sha256(p)
                with self.assertRaises(ValueError):r.verify_studio(m,p)
if __name__=='__main__':unittest.main()
