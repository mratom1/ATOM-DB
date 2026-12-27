'use strict';
const assert=require('node:assert/strict'),fs=require('node:fs'),os=require('node:os'),path=require('node:path');
const {Database,int64}=require('@mratom/atomdb');
const crypto=require('node:crypto');
const pkgRoot=path.dirname(require.resolve('@mratom/atomdb/package.json'));
const metadata=JSON.parse(fs.readFileSync(path.join(pkgRoot,'package.json'),'utf8'));
assert.ok(metadata.os.includes(process.platform));
assert.ok(metadata.cpu.includes(process.arch));
assert.ok(metadata.os.length===1 || metadata.os.length===3);
assert.ok(metadata.cpu.length===1 || metadata.cpu.length===2);
assert.equal(metadata.license,'Apache-2.0');
assert.equal(metadata.name,'@mratom/atomdb');
for(const line of fs.readFileSync(path.join(pkgRoot,'CHECKSUMS.sha256'),'utf8').trim().split(/\r?\n/)) {
  const match=/^([a-f0-9]{64})  (.+)$/.exec(line);
  assert.ok(match,'checksum manifest row');
  assert.equal(crypto.createHash('sha256').update(fs.readFileSync(path.join(pkgRoot,match[2]))).digest('hex'),match[1],match[2]);
}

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
