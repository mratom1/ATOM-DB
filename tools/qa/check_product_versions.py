"""Check active product release metadata without relabeling historical artifacts."""
import json
import re
import sys
import tomllib
import xml.etree.ElementTree as XML
from pathlib import Path

ROOT=Path(__file__).resolve().parents[2]
sys.path.insert(0,str(ROOT/'tools'))
from product_version import product_version

version=product_version()
def text(path): return (ROOT/path).read_text(encoding='utf-8')
def check(label, actual):
    assert actual==version,(label,actual,version)
    print(f"{label}: {actual}")

for lock in ('Cargo.lock','fuzz/Cargo.lock'):
    entries=[x['version'] for x in tomllib.loads(text(lock))['package'] if x['name']=='atomdb']
    assert len(entries)==1,(lock,entries)
    check(lock,entries[0])
check('npm',json.loads(text('sdk/node/package.json'))['version'])
check('PyPI',tomllib.loads(text('sdk/python/pyproject.toml'))['project']['version'])
for p in ('sdk/dart/pubspec.yaml','studio/pubspec.yaml'):
    check(p,re.search(r'^version:\s*([0-9.]+)$',text(p),re.M).group(1))
check('Studio path dependency',re.search(r'(?m)^  atomdb:\n(?:(?: +[^\n]*)\n)*?    version: "([0-9.]+)"',text('studio/pubspec.lock')).group(1))
check('.NET package',XML.fromstring(text('sdk/dotnet/AtomDb/AtomDb.csproj')).findtext('.//Version'))
check('Go local module example',re.search(r'github\.com/mratom1/ATOM-DB/sdk/go v([0-9.]+)',text('examples/developer/go/go.mod')).group(1))
check('C/JNI SDK source',re.search(r'#define ATOMDB_PRODUCT_VERSION "([0-9.]+)"',text('include/atomdb.h')).group(1))
check('Java binding',re.search(r'PRODUCT_VERSION = "([0-9.]+)"',text('sdk/android/java/com/atomdb/AtomDatabase.java')).group(1))
assert 'ABI version 1' in text('include/atomdb.h')
assert 'if(nativeAbi()!=1)' in text('sdk/android/java/com/atomdb/AtomDatabase.java')
print('Product metadata aligned; ABI remains 1. Historical archives and native storage format are separate.')
