'use strict';
const assert=require('node:assert/strict'),fs=require('node:fs');
const {RemoteDatabase}=require('./');
const e=process.env;
const cfg={address:e.ATOMDB_QA_ADDR,hostname:'localhost',caFile:e.ATOMDB_QA_CA,dbIdentity:e.ATOMDB_QA_ID};
const a=new RemoteDatabase({...cfg,username:'owner',password:fs.readFileSync(e.ATOMDB_QA_OWNER_PW),privateKeyDER:fs.readFileSync(e.ATOMDB_QA_OWNER_KEY)});
try{
 a.execute('INSERT INTO items VALUES(?,?)',[7n,'Node မြန်မာ']);
 assert.deepEqual(a.query('SELECT label FROM items WHERE id=?',[7n]),[['Node မြန်မာ']]);
 assert.throws(()=>a.query('DELETE FROM items WHERE id=7'));
 const r=new RemoteDatabase({...cfg,username:'reader',password:fs.readFileSync(e.ATOMDB_QA_READER_PW),privateKeyDER:fs.readFileSync(e.ATOMDB_QA_READER_KEY)});
 try{
  assert.throws(()=>r.execute('DELETE FROM items WHERE id=7'));
  assert.throws(()=>r.query('SELECT label FROM secret'));
  assert.deepEqual(r.query('SELECT label FROM items WHERE id=?',[7n]),[['Node မြန်မာ']]);
 }finally{r.close();}
 console.log('Node remote: real hybrid TLS and ML-DSA key login, CRUD, reader ACL and native read-only gate passed');
}finally{a.close();}
