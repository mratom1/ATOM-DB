"""Synthetic local fixtures only; verify exact website watcher schema, never publish."""
import hashlib,json,sys,tempfile,unittest
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2];sys.path.insert(0,str(ROOT/'tools'))
from release_website_metadata import NATIVE,OFFLINE,PYTHON_ROLES,TAG,VERSION,metadata,sha
def fixture(p):
    src='a'*40
    def file(n):
        f=p/n;f.write_bytes(n.encode());return {'filename':n,'bytes':f.stat().st_size,'sha256':sha(f)}
    packages=[dict(file(k+'.tar.gz'),platform=k) for k in sorted(NATIVE)]
    offline=[]
    for platform in ['universal',*PYTHON_ROLES]:
        q=file(platform+('.tgz' if platform=='universal' else '.whl'))
        offline.append({'kind':'npm' if platform=='universal' else 'python-wheel','platform':platform,'tag':TAG,'asset':q['filename'],'sha256':q['sha256'],'bytes':q['bytes'],'source':src})
    mf={'version':VERSION,'tag':TAG,'target':src,'packages':packages,'offline_packages':offline,'missing_platforms':[]}
    (p/'RELEASE-MANIFEST.json').write_text(json.dumps(mf))
    (p/'STUDIO-VERIFIED-RELEASES.json').write_text(json.dumps({'version':VERSION,'target':src,'platforms':[{'os':os,'tag':f'studio-pro-{VERSION}-{os}','owner_verified':True,'installers':[dict(file(k+'.zip'),platform=k)]} for os,k in [('windows','windows-x64'),('linux','linux-x64'),('macos','macos-arm64')]]}))
    (p/'SHA256SUMS').write_text('synthetic local fixture only')
    return mf
class Website(unittest.TestCase):
    def test_exact_matrix_and_schema(self):
        with tempfile.TemporaryDirectory() as d:
            p=Path(d);fixture(p);m=metadata(p,True)
            self.assertEqual(set(m),{'version','approved_for_publication','core_tag','source_commit','native','offline','studio','integrity'})
            self.assertEqual({a['platform'] for a in m['native']},NATIVE)
            self.assertEqual({a['kind'] for a in m['offline']},OFFLINE)
            self.assertEqual({a['platform'] for a in m['studio']},{'windows-x64','linux-x64','macos-arm64'})
            self.assertEqual({a['kind'] for a in m['integrity']},{'SHA256SUMS','RELEASE-MANIFEST.json'})
            for key,kind in [('native','platform'),('offline','kind'),('studio','platform'),('integrity','kind')]:
                self.assertTrue(all(set(a)=={kind,'tag','asset','sha256','bytes'} for a in m[key]))
            self.assertFalse((p/'website-release-metadata.json').exists())
    def test_unapproved_rejected(self):
        with tempfile.TemporaryDirectory() as d:
            p=Path(d);fixture(p)
            with self.assertRaises(ValueError):metadata(p,False)
    def test_tampered_file_rejected(self):
        with tempfile.TemporaryDirectory() as d:
            p=Path(d);fixture(p);(p/'android.tar.gz').write_bytes(b'bad')
            with self.assertRaises(ValueError):metadata(p,True)
    def test_missing_offline_rejected(self):
        with tempfile.TemporaryDirectory() as d:
            p=Path(d);m=fixture(p);m['offline_packages'].pop();(p/'RELEASE-MANIFEST.json').write_text(json.dumps(m))
            with self.assertRaises(ValueError):metadata(p,True)
if __name__=='__main__':unittest.main()
