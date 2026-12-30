"""Fail-closed release tests; synthetic manifests only, no network or publish."""
import copy, hashlib, json, sys, tempfile, unittest
from pathlib import Path
from unittest.mock import patch
ROOT=Path(__file__).resolve().parents[2]
sys.path.insert(0,str(ROOT/'tools'))
import publish_release_042 as r
from qa.package_browser_042 import package,verify_runtime,FILES
H='a'*64;S='b'*40
def pin(run,job='job'):return dict(run=run,source=S,artifact_id=1,artifact='artifact',job=job,outer_sha256=H,sha256=H)
def manifest():
    runs={k:i for i,k in enumerate(r.GATES,1)}
    native=[]
    for p in sorted(r.PLATFORMS):
        e=dict(pin(runs[r.NATIVE_GATE[p]],r.MAC_RELEASE_JOBS.get(p,'job')),platform=p)
        if p=='android':e['runtime']=pin(runs['android'])
        native.append(e)
    return dict(version=r.VERSION,tag=r.TAG,target=S,validation_runs=runs,native=native,browser=[dict(pin(runs['adaptive'],f'browser-pq ({b})'),browser=b) for b in ('chromium','firefox')],macos_validation=[dict(pin(runs['apple'],job),platform=p,artifact=f'atomdb-desktop-pq-macos-{p.split(chr(45))[1]}-{S}',build_sha256=H) for p,job in r.MAC_RELEASE_JOBS.items()],node_manifest_sha256=H,python_manifest_sha256=H,studio_manifest_sha256=H)
def runtime():
    return b'PASS actual owner rotation, old owner denied and new owner exact integrity\nPASS PQ-only offline reload with rotated owner\nRESULT {"denials":6,"bytes":100,"records":2,"magic":"ATOMENC3","compression":true}\n'
class Gate(unittest.TestCase):
    def test_exact_complete_manifest_accepts(self):r.check_manifest(manifest())
    def test_missing_native_rejected(self):
        m=manifest();m['native'].pop()
        with self.assertRaises(ValueError):r.check_manifest(m)
    def test_missing_browser_rejected(self):
        m=manifest();m['browser'].pop()
        with self.assertRaises(ValueError):r.check_manifest(m)
    def test_wrong_source_rejected(self):
        m=manifest();m['native'][0]['source']='c'*40
        with self.assertRaises(ValueError):r.check_manifest(m)
    def test_wrong_run_rejected(self):
        m=manifest();m['native'][0]['run']=987
        with self.assertRaises(ValueError):r.check_manifest(m)
    def test_missing_outer_digest_rejected(self):
        m=manifest();m['native'][0]['outer_sha256']=''
        with self.assertRaises(ValueError):r.check_manifest(m)
    def test_historical_tag_rejected(self):
        m=manifest();m['tag']='sdk-0.4.1-licensed-20261230'
        with self.assertRaises(ValueError):r.check_manifest(m)
    def test_approval_digest_rejected(self):
        with tempfile.TemporaryDirectory() as d:
            p=Path(d)/'m.json';p.write_text(json.dumps(manifest()))
            with self.assertRaises(ValueError):r.verify_approval(p,{'project':'ATOM DB','version':'0.4.2','manifest_sha256':H,'publish':True})
            r.verify_approval(p,{'project':'ATOM DB','version':'0.4.2','manifest_sha256':r.sha256(p),'publish':True})
    def test_ci_candidate_branch_rejected(self):
        run=dict(id=1,workflow_id=r.GATE_IDS['core'],head_sha=S,head_branch='candidate',event='push',name=r.GATES['core'],status='completed',conclusion='success')
        with patch.object(r,'api',return_value=run):
            with self.assertRaises(ValueError):r.check_main_run(1,'core',S)
    def test_ci_cancelled_job_rejected(self):
        run=dict(id=1,workflow_id=r.GATE_IDS['core'],head_sha=S,head_branch='main',event='push',name=r.GATES['core'],status='completed',conclusion='success')
        with patch.object(r,'api',side_effect=[run,{'jobs':[{'conclusion':'success'},{'conclusion':'success'},{'conclusion':'cancelled'}]}]):
            with self.assertRaises(ValueError):r.check_main_run(1,'core',S)
        good=[{'name':'embedded (ubuntu-latest)','conclusion':'success'},{'name':'embedded (windows-latest)','conclusion':'success'},{'name':'release-stage-guard','conclusion':'success','steps':[{'name':'Verify explicit release staging marker','conclusion':'success'}]}]
        with patch.object(r,'api',side_effect=[run,{'jobs':good}]):r.check_main_run(1,'core',S)
    def test_ci_wrong_workflow_rejected(self):
        run=dict(id=1,workflow_id=999,head_sha=S,head_branch='main',event='push',name=r.GATES['core'],status='completed',conclusion='success')
        with patch.object(r,'api',return_value=run):
            with self.assertRaises(ValueError):r.check_main_run(1,'core',S)
    def test_main_change_outside_pinned_manifests_rejected(self):
        with patch.object(r,'api',side_effect=[{'message':'ATOM DB 0.4.2 exact full-release staging: test'},{'object':{'sha':'c'*40}},{'status':'ahead','files':[{'filename':'src/lib.rs'}]}]):
            with self.assertRaises(ValueError):r.verify_main(manifest())
    def test_browser_runtime_rejects_nonadaptive(self):
        verify_runtime(runtime())
        with self.assertRaises(ValueError):verify_runtime(runtime().replace(b'"compression":true',b'"compression":false'))
        with self.assertRaises(ValueError):verify_runtime(runtime().replace(b'"denials":6',b'"denials":5'))
    def test_browser_package_identical_payload(self):
        with tempfile.TemporaryDirectory() as d:
            root=Path(d);dist=root/'dist';dist.mkdir()
            for n in FILES:
                p=dist/n;p.parent.mkdir(parents=True,exist_ok=True)
                if n in ('LICENSE','NOTICE'):p.write_bytes((ROOT/n).read_bytes())
                else:p.write_bytes(b'\0asm' if n.endswith('.wasm') else b'x')
            log=root/'runtime.log';log.write_bytes(runtime())
            proof={}
            for b in ('chromium','firefox'):
                output=root/b;package(dist,log,b,S,output);archive=next(output.glob('*.zip'))
                proof[b]=r.verify_browser(archive,{'browser':b},S)
            self.assertEqual(proof['chromium'],proof['firefox'])
    def test_missing_consolidated_mac_artifact_rejected(self):
        m=manifest();m['macos_validation'].pop()
        with self.assertRaises(ValueError):r.check_manifest(m)
    def test_skipped_consolidated_mac_step_rejected(self):
        run=dict(id=1,workflow_id=r.GATE_IDS['apple'],head_sha=S,head_branch='main',event='push',name=r.GATES['apple'],status='completed',conclusion='success')
        jobs=[{'name':n,'conclusion':'success','steps':[{'name':s,'conclusion':'success'} for s in r.MAC_REQUIRED_STEPS]} for n in r.MAC_RELEASE_JOBS.values()]+[{'name':'ios','conclusion':'success'}]
        with patch.object(r,'api',side_effect=[run,{'jobs':jobs}]):r.check_main_run(1,'apple',S)
        jobs[0]['steps'][0]['conclusion']='skipped'
        with patch.object(r,'api',side_effect=[run,{'jobs':jobs}]):
            with self.assertRaises(ValueError):r.check_main_run(1,'apple',S)
    def test_missing_studio_os_rejected(self):
        with tempfile.TemporaryDirectory() as d:
            p=Path(d)/'studio';p.write_text(json.dumps({'version':r.VERSION,'target':S,'platforms':[]}))
            m=manifest();m['studio_manifest_sha256']=r.sha256(p)
            with self.assertRaises(ValueError):r.verify_studio(m,p)
if __name__=='__main__':unittest.main()
