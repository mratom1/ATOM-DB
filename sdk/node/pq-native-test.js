'use strict';
// Native, no mocks. Run source with ATOMDB_NODE_ADDON or installed package.
const assert=require('node:assert/strict'),fs=require('node:fs'),os=require('node:os'),path=require('node:path');
const sdk=process.env.ATOMDB_NODE_ADDON?require('./index.js'):require('@mratom/atomdb');
function testPq(){
 const {Database,generatePqOwner}=sdk;
 const tmp=fs.mkdtempSync(path.join(os.tmpdir(),'atomdb-pq-only-'));
 const file=path.join(tmp,'test.atomdb');
 const first=generatePqOwner(),second=generatePqOwner();let db;
 try{
  db=new Database(file,{create:true,pqOnly:{publicKey:first.publicKey}});
  db.execute('CREATE TABLE t(id UNSIGNED PRIMARY KEY, word TEXT)');
  const gen=db.nativeGeneration();
  db.executeAtomicBatch('INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)',[1n,'မြန်မာ',2n,'🌍']);
  assert.equal(db.nativeGeneration(),gen+1n);
  assert.throws(()=>db.executeAtomicBatch('INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)',[3n,'new',1n,'duplicate']));
  assert.equal(db.nativeGeneration(),gen+1n);
  const anchor=db.captureRollbackAnchor();db.close();db=null;
  assert.equal(fs.readFileSync(file).subarray(0,8).toString(),'ATOMENC3');
  assert.throws(()=>new Database(file,{password:Buffer.from('wrong')}));
  assert.throws(()=>new Database(file,{pqOnly:{...second,anchor}}));
  db=new Database(file,{pqOnly:{...first,anchor}});
  assert.deepEqual(db.query('SELECT word FROM t ORDER BY id'),[['မြန်မာ'],['🌍']]);
  assert.equal(db.rotatePqOwner(second.publicKey),1n);
  const next=db.captureRollbackAnchor();db.close();db=null;
  assert.throws(()=>new Database(file,{pqOnly:{...first,anchor:next}}));
  assert.throws(()=>new Database(file,{pqOnly:{...second,anchor}}));
  db=new Database(file,{pqOnly:{...second,anchor:next}});
  assert.deepEqual(db.check(),{tables:1n,records:2n});
  const copy=path.join(tmp,'fresh.atomdb'),before=db.captureRollbackAnchor();
  const fresh=db.freshPqCopy(copy,first);
  assert.deepEqual(db.captureRollbackAnchor(),before);
  assert.throws(()=>db.freshPqCopy(copy,first));
  const reopened=new Database(copy,{pqOnly:{...first,anchor:fresh}});
  try{assert.deepEqual(reopened.check(),{tables:1n,records:2n});}finally{reopened.close();}
  console.log('NODE PQ-ONLY: native atomic/rollback/generation, exact reopen, ML-KEM owner rotation and downgrade denial PASS');
 }finally{if(db)db.close();first.privateKey.fill(0);second.privateKey.fill(0);fs.rmSync(tmp,{recursive:true,force:true});}
}
testPq();
