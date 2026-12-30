#!/usr/bin/env python3
"""Registry publication preflight: exact stable GitHub 0.4.2 assets first."""
import argparse, json, os
from publish_release_scoped_042 import ROOT, REPO, VERSION, TAG, api, need, sha256, load_json, check_manifest, verify_approval, verify_main, verify_studio, tag_sha_optional, SCOPE

def check(kind):
    need(kind in ('npm','python'),'bad registry')
    need(os.environ.get('GITHUB_REPOSITORY')==REPO and os.environ.get('GITHUB_REF')=='refs/heads/main','registry restricted to approved main')
    root=ROOT/'release';mfile=root/'verified-release-0.4.2.json';m=load_json(mfile);check_manifest(m);verify_approval(mfile,load_json(root/'release-approved-0.4.2.json'));verify_main(m);verify_studio(m,root/'studio-release-0.4.2.json')
    r=api('releases/tags/'+TAG)
    need(r.get('tag_name')==TAG and not r.get('draft') and not r.get('prerelease') and tag_sha_optional()==m['target'],'stable exact 0.4.2 GitHub release absent')
    assets={a['name']:a for a in r['assets']}
    import tempfile
    from pathlib import Path
    from publish_release_scoped_042 import gh
    with tempfile.TemporaryDirectory() as tmp:
        f=Path(tmp)/'RELEASE-MANIFEST.json';gh('release','download',TAG,'--repo',REPO,'--dir',tmp,'--pattern',f.name)
        need(assets[f.name]['digest']=='sha256:'+sha256(f),'stable manifest digest mismatch')
        rm=load_json(f);need(rm['target']==m['target'] and rm['scope']==SCOPE and rm['studio_missing_os']==['macos'] and rm['missing_platforms']==[] and rm['tooling_commit']==m['tooling_commit'],'stable release scope mismatch')
        need(all(rm[k]==m[k] for k in ('node_manifest_sha256','python_manifest_sha256','studio_manifest_sha256')),'stable approved distributions mismatch')
    if kind=='npm':
        p=root/'npm-packages-0.4.2.json';v=load_json(p);approval=root/'npm-publish-approved-0.4.2.json'
        need(sha256(p)==m['node_manifest_sha256'] and v['source']==m['target'],'npm manifest changed')
        need(load_json(approval)=={'project':'@mratom/atomdb','version':VERSION,'manifest_sha256':sha256(p),'publish':True},'pinned npm approval absent')
        expected={v['universal']['filename']:v['universal']['sha256'],'NODE-PACKAGE-MANIFEST.json':sha256(p)}
    else:
        p=root/'python-packages-0.4.2.json';v=load_json(p);approval=root/'pypi-publish-approved-0.4.2.json'
        need(sha256(p)==m['python_manifest_sha256'] and v['source']==m['target'],'PyPI manifest changed')
        need(load_json(approval)=={'project':'atomdb-sdk','version':VERSION,'manifest_sha256':sha256(p),'publish':True},'pinned PyPI approval absent')
        # Published Python package manifest is normalized by prepare_python; all six
        # wheel SHA256 values are independently pinned in the approved source manifest.
        expected={x['filename']:x['sha256'] for x in v['wheels']}
    for n,h in expected.items():need(n in assets and assets[n].get('digest')=='sha256:'+h and assets[n].get('state')=='uploaded','stable release distribution differs')
    print('Stable exact release and pinned '+kind+' approval verified.')
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('kind',choices=['npm','python']);check(p.parse_args().kind)
