const assert=require('node:assert/strict'),fs=require('node:fs'),os=require('node:os'),path=require('node:path');
const sdk=process.env.ATOMDB_NODE_ADDON?require('./index.js'):require('@mratom/atomdb');
const dir=fs.mkdtempSync(path.join(os.tmpdir(),'pq-compress-')),owner=sdk.generatePqOwner();let db;
try{assert.equal(sdk.pqCompressionCapability(),1);const file=path.join(dir,'new'),long='မြန်မာ text '.repeat(1000);
 db=new sdk.Database(file,{create:true,compression:true,pqOnly:{publicKey:owner.publicKey}});
 db.execute('CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT NOT NULL)');db.execute('INSERT INTO t VALUES(?,?)',[1n,long]);const anchor=db.captureRollbackAnchor();db.close();db=null;
 db=new sdk.Database(file,{pqOnly:{...owner,anchor}});assert.deepEqual(db.query('SELECT v FROM t WHERE id=1'),[[long]]);db.close();db=null;
 console.log('NODE SDK real adaptive PQ create, exact row, anchor reopen PASS');
}finally{if(db)db.close();owner.privateKey.fill(0);fs.rmSync(dir,{recursive:true,force:true});}
