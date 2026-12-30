#!/usr/bin/env python3
"""Attach exact approved registry-format packages to the existing 0.4.1 GitHub release.
This job has no registry credentials or OIDC authorization and never publishes registries.
"""
import hashlib,json,os,shutil,tempfile
from pathlib import Path
from prepare_node_distribution import prepare as prepare_node
from prepare_python_distribution import prepare as prepare_python
from publish_verified_sdk_release import api,gh,need,sha256

ROOT=Path(__file__).resolve().parents[1]
TAG="sdk-0.4.1-licensed-20261230"
REPO="mratom1/ATOM-DB"
RELEASE_ID=503430846
SOURCE="311103d02e1231eac8b6fa59c5e9ab393a7388ce"
VERSION="0.4.1"

def verify_approval(approval):
    need(set(approval)<= {"tag","target","version","node_manifest_sha256","python_manifest_sha256"} and
        approval.get("tag")==TAG and approval.get("target")==SOURCE and approval.get("version")==VERSION and
        "node_manifest_sha256" in approval,"incorrect GitHub offline asset approval")
    result={}
    for name,key in (("node","node_manifest_sha256"),("python","python_manifest_sha256")):
        if key not in approval:continue
        filename="npm-packages-0.4.1.json" if name=="node" else "python-packages-0.4.1.json"
        path=ROOT/"release"/filename
        need(sha256(path)==approval[key],"approved manifest changed")
        m=json.loads(path.read_text())
        need(m["source"]==SOURCE and m["version"]==VERSION,"different product source or version")
        result[name]=(path,m)
    return result

def check_release():
    r=api(f"releases/{RELEASE_ID}")
    need(r["id"]==RELEASE_ID and r["tag_name"]==TAG and r["target_commitish"]==SOURCE and not r["draft"] and r["prerelease"],"unexpected GitHub SDK release")
    ref=api(f"git/ref/tags/{TAG}")["object"]
    if ref["type"]=="tag":ref=api(f"git/tags/{ref['sha']}")["object"]
    need(ref["type"]=="commit" and ref["sha"]==SOURCE,"wrong release source tag")
    return r
def upload(files,work):
    r=check_release()
    prior={a["name"]:(a["size"],a.get("digest")) for a in r["assets"]}
    for f in files:
        expected=(f.stat().st_size,"sha256:"+sha256(f))
        current=check_release()
        matches=[a for a in current["assets"] if a["name"]==f.name]
        if matches:
            need(len(matches)==1 and (matches[0]["size"],matches[0].get("digest"))==expected,"conflicting asset; no overwrite")
        else:
            gh("release","upload",TAG,f,"--repo",REPO)
    readback=work/"readback";readback.mkdir()
    for f in files:
        gh("release","download",TAG,"--repo",REPO,"--dir",readback,"--pattern",f.name)
        need(sha256(readback/f.name)==sha256(f),"public download differs")
    final={a["name"]:(a["size"],a.get("digest")) for a in check_release()["assets"]}
    need(all(final.get(n)==v for n,v in prior.items()),"prior native artifact changed")
    need(all(final.get(f.name)==(f.stat().st_size,"sha256:"+sha256(f)) for f in files),"new asset published digest mismatch")
    print("GitHub offline SDK assets published and actual download readback verified:",[f.name for f in files])
def main():
    need(os.environ.get("GITHUB_REPOSITORY")==REPO and os.environ.get("GITHUB_REF")=="refs/heads/main","not approved main")
    approval=json.loads((ROOT/"release/github-offline-assets-0.4.1.json").read_text())
    manifests=verify_approval(approval)
    check_release()
    with tempfile.TemporaryDirectory(prefix="atomdb-github-offline-") as temp:
        work=Path(temp); staged=[]
        p,m=manifests["node"]
        # The common Node preparation gate validates a local approval before verifying and installing
        # the package. This temporary file never enters the repository and cannot trigger npm.
        tmpgate=work/"local-prepare-gate.json"
        tmpgate.write_text(json.dumps({"project":"@mratom/atomdb","version":VERSION,"manifest_sha256":sha256(p),"publish":True}))
        nout=work/"node";prepare_node(p,tmpgate,nout)
        tgz=list((nout/"dist").glob("*.tgz"));need(len(tgz)==1,"unexpected Node inventory")
        node_sums=work/"NODE-SHA256SUMS";shutil.copy2(nout/"dist/SHA256SUMS",node_sums)
        node_inventory=work/"NODE-PACKAGE-MANIFEST.json";shutil.copy2(p,node_inventory)
        staged+=tgz+[node_sums,node_inventory]
        if "python" in manifests:
            p,m=manifests["python"]; pout=work/"python"
            prepare_python(m,pout)
            wheels=list((pout/"dist").glob("*.whl"));need(len(wheels)==6,"exact six wheel matrix required")
            staged+=wheels+[pout/"PYTHON-SHA256SUMS",pout/"PYTHON-PACKAGE-MANIFEST.json"]
        upload(staged,work)
if __name__=="__main__":main()

