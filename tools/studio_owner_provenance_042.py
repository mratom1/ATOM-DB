"""Verify owner-signed exact independent Studio rebuild provenance.
Only the two independently reviewed 0.4.2 payloads are accepted. No private CI
token is required by the public publisher. This does not claim byte identity
with the standalone SDK; the owner's signature binds the separately verified
private CI artifacts, source, compiler command, actual binary and upgrade proof.
"""
import base64,hashlib,json,re,subprocess,tempfile
from pathlib import Path

OWNER_KEY="BOQg0G95z065xdmd5njpal9bWU4-gNACXNFXA9ochg0"
PROVENANCE_DOMAIN=b"ATOM-STUDIO-PRO-BUILD-PROVENANCE-V1\x00"
MANIFEST_DOMAIN=b"ATOM-STUDIO-PRO-RELEASE-V1\x00"
TARGET="616673bed3e6ddccce8f06436ee3148bffd41812"
ENGINE="1158001cacc480a035626d178ff6117ef2d17cd3"
SCOPE="core-full_studio-windows-linux"
EXPECTED_PAYLOAD_SHA={
    "windows-x64":"6581825e9d02f828209cca51f92b9c4bc4a19739b2898164efe57ee2108140ca",
    "linux-x64":"e99293cee804b97d0f7714f85ba4fb2b389cb1cd2e325890465f0720d12a372a",
}

def need(ok,msg):
    if not ok:raise ValueError(msg)
def digest(data):return hashlib.sha256(data).hexdigest()
def b64decode_exact(s):
    need(isinstance(s,str) and bool(re.fullmatch(r'[A-Za-z0-9_-]+',s)) and len(s)%4!=1,'invalid base64url')
    raw=base64.urlsafe_b64decode(s+'='*(-len(s)%4))
    need(base64.urlsafe_b64encode(raw).rstrip(b'=').decode('ascii')==s,'noncanonical base64url')
    return raw

def json_no_duplicates(raw):
    def pairs(items):
        out={}
        for k,v in items:
            need(k not in out,'duplicate signed JSON key')
            out[k]=v
        return out
    return json.loads(raw.decode('utf-8'),object_pairs_hook=pairs,parse_constant=lambda _:(_ for _ in ()).throw(ValueError('invalid JSON constant')))

def verify_token(token,prefix,domain):
    need(isinstance(token,str) and len(token)<=262144 and token==token.strip(),'invalid signed token size/whitespace')
    p=token.split('.');need(len(p)==3 and p[0]==prefix,'wrong signed token type')
    raw=b64decode_exact(p[1]);sig=b64decode_exact(p[2]);key=b64decode_exact(OWNER_KEY)
    need(len(sig)==64 and len(key)==32,'invalid Ed25519 key/signature size')
    # Standard Ed25519 SPKI DER prefix, followed by the fixed 32-byte public key.
    with tempfile.TemporaryDirectory(prefix='atomdb-owner-signature-') as td:
        d=Path(td)
        (d/'key.der').write_bytes(bytes.fromhex('302a300506032b6570032100')+key)
        (d/'message.bin').write_bytes(domain+raw);(d/'signature.bin').write_bytes(sig)
        p=subprocess.run(['openssl','pkeyutl','-verify','-pubin','-keyform','DER','-inkey',str(d/'key.der'),'-rawin','-in',str(d/'message.bin'),'-sigfile',str(d/'signature.bin')],capture_output=True,timeout=30)
        need(p.returncode==0,'owner Ed25519 signature verification failed')
    obj=json_no_duplicates(raw)
    need(type(obj) is dict,'signed JSON document must be object')
    return raw,obj

def verify_provenance_token(proof,target):
    need(set(proof)=={'kind','platform','provenance_token'} and proof['kind']=='owner-signed-studio-native-rebuild','invalid independent build proof')
    platform=proof['platform'];need(platform in EXPECTED_PAYLOAD_SHA,'unsupported Studio platform')
    raw,obj=verify_token(proof['provenance_token'],'ASPRP1',PROVENANCE_DOMAIN)
    need(digest(raw)==EXPECTED_PAYLOAD_SHA[platform],'signed provenance differs from independently reviewed exact CI artifact evidence')
    need(raw==json.dumps(obj,sort_keys=True,separators=(',',':'),ensure_ascii=True).encode('ascii'),'noncanonical provenance JSON')
    need(obj['schema']==1 and obj['scope']==SCOPE and obj['version']=='0.4.2' and obj['product']=='ATOM DB Studio Pro','wrong owner proof scope/product')
    need(obj['platform']==platform and obj['core_target']==target==TARGET and obj['engine_source']==ENGINE,'wrong Studio engine/source provenance')
    need(obj['qa']['upgrade'] is True and obj['qa']['signed_inventory'] is True and obj['qa']['launch'] is True,'owner upgrade QA evidence absent')
    return obj

def verify_public_installer(obj,release,download):
    i=obj['installer'];b=obj['build'];platform=obj['platform']
    # The outer master manifest and verified GitHub asset metadata must refer
    # to these independently signed exact public bytes and release IDs.
    need(release['id']==i['release_id'],'public release ID differs from owner proof')
    assets={a['name']:a for a in release['assets']}
    a=assets[i['filename']]
    need(a['id']==i['asset_id'] and a['size']==i['bytes'] and a['digest']=='sha256:'+i['sha256'],'public installer asset differs from owner proof')
    f=download/i['filename'];need(f.stat().st_size==i['bytes'] and digest(f.read_bytes())==i['sha256'],'public installer bytes differ from signed provenance')
    manifest=(download/'studio-pro-release.manifest').read_bytes();need(digest(manifest)==i['manifest_sha256'],'signed installed manifest file changed')
    token=manifest.decode('ascii').strip();need(digest(token.encode('ascii'))==i['manifest_token_sha256'],'owner installed manifest token changed')
    _,m=verify_token(token,'ASPRM1',MANIFEST_DOMAIN)
    need(m['version']=='0.4.2' and m['platform']==platform.split('-')[0] and m['arch']=='x64' and m['build_id']==i['build_id'],'owner installed manifest identity differs')
    libs=[x for x in m['files'] if x['path']==b['native_path']]
    need(len(libs)==1 and libs[0]['sha256']==b['native_sha256'] and libs[0]['bytes']==b['native_bytes'],'installed native library differs from owner-signed independent build')
    need(digest((download/'PACKAGE-QA.txt').read_bytes())==obj['qa']['report_sha256'],'actual upgrade QA report differs')
    checksum=(download/'verified-installer.sha256').read_text().split()
    need(checksum==[i['sha256'],i['filename']],'public installer checksum differs')
    return True
