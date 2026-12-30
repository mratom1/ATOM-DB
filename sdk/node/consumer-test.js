'use strict';
const assert=require('node:assert/strict'),fs=require('node:fs'),os=require('node:os'),path=require('node:path');
const crypto=require('node:crypto');
const {isDeepStrictEqual}=require('node:util');
const pkgRoot=path.dirname(require.resolve('@mratom/atomdb/package.json'));
const installedBytes=fs.readFileSync(path.join(pkgRoot,'package.json'));
const canonicalBytes=fs.readFileSync(path.join(pkgRoot,'PACKAGED-MANIFEST.json'));
const metadata=JSON.parse(installedBytes);
const canonical=JSON.parse(canonicalBytes);
const bundled=JSON.parse(fs.readFileSync(path.join(pkgRoot,'ATOMDB-PACKAGE.json'),'utf8'));
assert.equal(canonical.name,'@mratom/atomdb');
assert.equal(canonical.version,'0.4.1');
assert.equal(bundled.version,canonical.version);
assert.equal(canonical.license,'Apache-2.0');
assert.ok(canonical.os.includes(process.platform));
assert.ok(canonical.cpu.includes(process.arch));
const platforms=Array.isArray(bundled.platforms)?bundled.platforms:[`${bundled.os}-${bundled.arch}`];
assert.ok(platforms.includes(`${process.platform}-${process.arch}`));
assert.ok(bundled.scope.startsWith('embedded only;'));
const sha=b=>crypto.createHash('sha256').update(b).digest('hex');
function parseInventory(text) {
  const entries=new Map();
  for(const line of text.trim().split(/\r?\n/)) {
    const match=/^([a-f0-9]{64})  (.+)$/.exec(line);
    assert.ok(match,'checksum manifest row');
    const rel=match[2];
    assert.ok(!path.isAbsolute(rel)&&!rel.includes('\\')&&!rel.split('/').includes('..')&&!entries.has(rel),'safe unique checksum path');
    entries.set(rel,match[1]);
  }
  return entries;
}
assert.ok(process.argv[2]&&/^[a-f0-9]{64}$/.test(process.argv[3]||''),'trusted pre-install inventory and original manifest SHA required');
const entries=parseInventory(fs.readFileSync(process.argv[2],'utf8'));
const installedEntries=parseInventory(fs.readFileSync(path.join(pkgRoot,'CHECKSUMS.sha256'),'utf8'));
for(const rel of ['package.json','PACKAGED-MANIFEST.json','ATOMDB-PACKAGE.json',`native/${process.platform}-${process.arch}/atomdb.node`]) assert.ok(entries.has(rel),`missing checksum: ${rel}`);
assert.equal(entries.get('package.json'),entries.get('PACKAGED-MANIFEST.json'),'canonical manifest bytes');
assert.equal(sha(canonicalBytes),process.argv[3],'trusted original npm manifest SHA');
assert.equal(sha(canonicalBytes),entries.get('package.json'),'original packaged package.json');
assert.equal(installedEntries.size,entries.size,'installed checksum inventory size');
const actualMetadataSha=sha(installedBytes), originalMetadataSha=entries.get('package.json');
let normalized=false;
if(actualMetadataSha!==originalMetadataSha) {
  const equivalent=isDeepStrictEqual(metadata,canonical);
  const missingCpu=!Object.hasOwn(metadata,'cpu')&&isDeepStrictEqual({...metadata,cpu:canonical.cpu},canonical);
  if(!equivalent&&!missingCpu) {
    const keys=[...new Set([...Object.keys(metadata),...Object.keys(canonical)])].sort();
    console.error('Unexpected npm metadata keys:',Object.keys(metadata).sort().join(','));
    console.error('Differing metadata fields:',keys.filter(k=>!isDeepStrictEqual(metadata[k],canonical[k])).join(','));
    console.error('Original and installed npm metadata SHA:',originalMetadataSha,actualMetadataSha);
    assert.fail('npm changed non-permitted package metadata');
  }
  normalized=true;
  console.log(`Verified npm package.json normalization: ${missingCpu?'omitted cpu only':'semantic equivalence'}`);
}
for(const [rel,digest] of entries) {
  const installedDigest=installedEntries.get(rel);
  if(rel==='package.json') {
    assert.ok(installedDigest===digest||(normalized&&installedDigest===actualMetadataSha),`npm package.json checksum row changed unexpectedly: ${installedDigest}, expected ${digest}`);
  } else {
    assert.equal(installedDigest,digest,`installed checksum row changed: ${rel}`);
    assert.equal(sha(fs.readFileSync(path.join(pkgRoot,rel))),digest,rel);
  }
}
const {Database,int64}=require('@mratom/atomdb');

const tmp=fs.mkdtempSync(path.join(os.tmpdir(),'atomdb-node-test-'));
const file=path.join(tmp,'data.atomdb'), password=Buffer.from('fixture test password');
let db;
try{
  db=new Database(file,{create:true,password,journaled:process.platform!=='win32'});
  db.execute('CREATE TABLE words(id UNSIGNED PRIMARY KEY, word TEXT, qty INTEGER, data BLOB)');
  db.execute('INSERT INTO words VALUES(?,?,?,?)',[18446744073709551615n,'မြန်မာ😀',7,Buffer.from([0,255])]);
  db.execute("BEGIN; SAVEPOINT p; UPDATE words SET qty=111 WHERE id=18446744073709551615; ROLLBACK TO p; UPDATE words SET qty=8 WHERE id=18446744073709551615; COMMIT;");
  assert.deepEqual(db.query('SELECT word,qty,data FROM words WHERE id=?',[18446744073709551615n]),[['မြန်မာ😀',8n,Buffer.from([0,255])]]);
  assert.throws(()=>db.query('DELETE FROM words WHERE id=18446744073709551615'));
  assert.throws(()=>db.execute('UPDATE words SET qty=90 WHERE id=18446744073709551615',[],e=>e.kind===3?false:true));
  db.execute('INSERT INTO words VALUES(?,?,?,?)',[1n,'signed',int64(9223372036854775807n),Buffer.alloc(0)]);
  assert.deepEqual(db.query('SELECT qty FROM words WHERE id=?',[1n]),[[9223372036854775807n]]);
  db.execute('DELETE FROM words WHERE id=?',[1n]);
  assert.deepEqual(db.check(),{tables:1n,records:1n});db.close();db=null;
  assert.throws(()=>new Database(file,{password:Buffer.from('wrong password')}));
  db=new Database(file,{password});assert.deepEqual(db.query('SELECT qty FROM words'),[[8n]]);
  db.execute('DELETE FROM words WHERE id=?',[18446744073709551615n]);assert.equal(db.check().records,0n);
  console.log('NODE SDK: real encrypted create, UINT64 max, Unicode/blob CRUD, savepoint, cancellation, read-only gate, reopen and wrong password passed');
}finally{if(db)db.close();fs.rmSync(tmp,{recursive:true,force:true});}
assert.throws(()=>new (require('@mratom/atomdb').RemoteDatabase)({}),/embedded-only/);
console.log('NODE SDK: offline npm consumer import and embedded-only remote gate passed');
