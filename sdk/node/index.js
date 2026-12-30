'use strict';
const path = require('path');
const fs = require('fs');
const manifest = require('./package.json');
// npm may normalize its own installed metadata (e.g. omit cpu). The
// engine's packaged platform/scope are determined by the bundled manifest,
// NOT mutable npm metadata, and the packaged loader can never use a source override.
const metadataPath = path.join(__dirname,'ATOMDB-PACKAGE.json');
const canonicalPath = path.join(__dirname,'PACKAGED-MANIFEST.json');
const packaged = fs.existsSync(metadataPath);
if (!packaged && (Object.hasOwn(manifest,'os') || Object.hasOwn(manifest,'cpu') || fs.existsSync(canonicalPath))) throw new Error('ATOM DB SDK package manifest missing');
if (packaged) {
  const metadata=JSON.parse(fs.readFileSync(metadataPath,'utf8'));
  const canonical=JSON.parse(fs.readFileSync(canonicalPath,'utf8'));
  const allowed=new Set(['linux-x64','linux-arm64','darwin-x64','darwin-arm64','win32-x64','win32-arm64']);
  const platforms=Array.isArray(metadata.platforms)?metadata.platforms:[`${metadata.os}-${metadata.arch}`];
  if (metadata.version!==manifest.version||metadata.napi!==8||typeof metadata.scope!=='string'||!metadata.scope.startsWith('embedded only;')||canonical.name!=='@mratom/atomdb'||canonical.version!==metadata.version||canonical.license!=='Apache-2.0'||!platforms.length||new Set(platforms).size!==platforms.length||platforms.some(v=>!allowed.has(v))||!Array.isArray(canonical.os)||!Array.isArray(canonical.cpu)) throw new Error('ATOM DB SDK package manifest invalid');
  const canonicalPlatforms=canonical.os.flatMap(os=>canonical.cpu.map(cpu=>`${os}-${cpu}`));
  if (new Set(canonicalPlatforms).size!==canonicalPlatforms.length||canonicalPlatforms.length!==platforms.length||canonicalPlatforms.some(v=>!platforms.includes(v))) throw new Error('ATOM DB SDK package platform manifests disagree');
  if (!platforms.includes(`${process.platform}-${process.arch}`)) throw new Error(`ATOM DB SDK package does not support ${process.platform}-${process.arch}`);
}
const native = require((!packaged && process.env.ATOMDB_NODE_ADDON) || path.join(__dirname, 'native', `${process.platform}-${process.arch}`, 'atomdb.node'));
function bounds(rows,bytes){
  if(!Number.isInteger(rows)||rows<1||rows>10000||!Number.isInteger(bytes)||bytes<128||bytes>16*1024*1024)throw new RangeError('row/byte budget outside bounds');
}
class Handle {
  #handle;
  constructor(handle){this.#handle=handle;}
  execute(sql,params=[],visit=null,{maxRows=1000,maxBytes=4*1024*1024}={}){bounds(maxRows,maxBytes);native.execute(this.#handle,sql,params,visit,false,maxRows,maxBytes);}
  each(sql,params=[],visit,{maxRows=1000,maxBytes=4*1024*1024}={}) {
    if(typeof visit!=='function')throw new TypeError('visit callback required');bounds(maxRows,maxBytes);
    native.execute(this.#handle,sql,params,e=>e.kind===2?visit(e.values):true,true,maxRows,maxBytes);
  }
  query(sql,params=[],limit=1000) {
    if(!Number.isInteger(limit)||limit<1||limit>10000)throw new RangeError('query limit 1..10000');
    const rows=[];let bytes=0;
    this.each(sql,params,row=>{
      for(const v of row)bytes+=Buffer.isBuffer(v)?v.length:typeof v==='string'?Buffer.byteLength(v):16;
      if(rows.length>=limit||bytes>16*1024*1024)throw new RangeError('result limit reached; use each() for streaming');
      rows.push(row);return true;
    },{maxRows:limit,maxBytes:4*1024*1024});
    return rows;
  }
  executeAtomicBatch(sql,params=[],visit=null,{maxRows=1000,maxBytes=4*1024*1024}={}){bounds(maxRows,maxBytes);native.execute(this.#handle,sql,params,visit,false,maxRows,maxBytes,true);}
  nativeGeneration(){return native.generation(this.#handle);}
  captureRollbackAnchor(){return native.pqAnchor(this.#handle);}
  rotatePqOwner(publicKey){return native.pqRotate(this.#handle,publicKey);}
  freshPqCopy(destination,owner){return native.pqFreshCopy(this.#handle,destination,owner.publicKey,owner.privateKey);}
  check(){return native.check(this.#handle);}
  close(){native.close(this.#handle);}
}
class Database extends Handle {
  constructor(file, options = {}) {
    const {create=false, password=null, key=null, journaled=false,pqOnly=null,compression=false}=options;
    if(typeof compression!=="boolean"||(compression&&(!create||pqOnly===null)))throw new TypeError("compression is an explicit new PQ relational database option");
    if(pqOnly!==null){
      if(password!==null||key!==null||journaled)throw new TypeError('PQ-only database cannot use password/key fallback or journaled mode');
      const {publicKey,privateKey=null,anchor=null}=pqOnly;
      if(!Buffer.isBuffer(publicKey)||publicKey.length!==1184||(!create&&(!Buffer.isBuffer(privateKey)||privateKey.length!==2400||!Buffer.isBuffer(anchor)||anchor.length!==112)))throw new TypeError('PQ owner public key, and private key + trusted anchor for open, required');
      if(compression&&native.pqCompressionCapability?.()!==1)throw new Error('adaptive relational compression unavailable');
      const args=[file,create,publicKey,privateKey||Buffer.alloc(0),anchor||Buffer.alloc(0)];
      if(compression)args.push(true);super(native.pqOpen(...args));return;
    }
    if(password!==null && (!Buffer.isBuffer(password)||password.length===0))throw new TypeError('password must be a non-empty Buffer');
    if(key!==null && (!Buffer.isBuffer(key)||key.length!==32||password===null))throw new TypeError('key requires password and a 32-byte Buffer');
    if(journaled && password===null)throw new TypeError('journaled requires encryption');
    super(native.open(file,2|(create?1:0)|(password!==null?4:0)|(journaled?8:0),password||Buffer.alloc(0),key||Buffer.alloc(0)));
  }
}
class RemoteDatabase extends Handle {
  constructor(options){
    if(packaged)throw new Error('This distribution is embedded-only; remote connections are not enabled');
    const {address,hostname,caFile,username,password,dbIdentity=null,privateKeyDER=null,timeoutMS=10000,allowClassicalTLS=false}=options;
    if(!Buffer.isBuffer(password)||!password.length)throw new TypeError('password Buffer required');
    if(typeof dbIdentity==='string'&&!/^[0-9a-fA-F]{32}$/.test(dbIdentity))throw new TypeError('expected 32 hex identity digits');
    const id=typeof dbIdentity==='string'?Buffer.from(dbIdentity,'hex'):dbIdentity||Buffer.alloc(0);
    if((id.length>0)!==!!privateKeyDER||(id.length&&(!Buffer.isBuffer(id)||id.length!==16||!Buffer.isBuffer(privateKeyDER))))throw new TypeError('pinned DB identity and private DER both required');
    super(native.remoteOpen(address,hostname,path.resolve(caFile),username,password,id,privateKeyDER||Buffer.alloc(0),timeoutMS,allowClassicalTLS));
  }
  check(){throw new Error('local integrity check requires embedded database');}
}
function int64(value){if(typeof value!=='bigint')throw new TypeError('int64 requires BigInt');return Object.freeze({type:'i64',value});}
function generatePqOwner(){return native.pqGenerate();}
function pqOwnerCapability(){return native.pqCapability();}
function pqCompressionCapability(){return native.pqCompressionCapability?.()??0;}
module.exports={Database,RemoteDatabase,int64,generatePqOwner,pqOwnerCapability,pqCompressionCapability};
