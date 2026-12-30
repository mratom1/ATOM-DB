import { WASI, File as MemFile, PreopenDirectory, ConsoleStdout, SyncOPFSFile, OpenSyncOPFSFile, wasi as W } from "./vendor/index.js";
import {acquireDatabase} from "./storage-lock.mjs";
// One fixed guest path per isolated origin-private database directory.
const DB="entry.atomdb", PATH="/db/"+DB;
const sidecars=[DB+".wal",DB+".wal.pitr-association",DB+".wal.shard-association"];
const allowed=new Set(["create","rel-create","put","get","delete","check","rel-check","sql","stats"]);
let busy=false;
let compiled=null;
function getModule(){return compiled??=WebAssembly.compileStreaming(fetch(new URL("./atomdb.wasm",import.meta.url))).catch(e=>{compiled=null;throw e;});}
// Unlike the generic shim, there is no Math.random fallback, or insecure
// no-op file sync. All storage writes go directly to the exclusive OPFS handle.
export class DirectFile extends SyncOPFSFile {
  // Bounded transient raw-frame readahead. Never cache decrypted engine pages
  // here. A window belongs to a single request while the OPFS handle is locked.
  beginReadWindow(){this.endReadWindow();this.window=new Uint8Array(128*1024);this.windowAt=-1;this.windowLen=0;this.lastReadEnd=-1;}
  endReadWindow(){this.window?.fill(0);this.window=null;this.windowAt=-1;this.windowLen=0;this.lastReadEnd=-1;}
  invalidateReadWindow(){this.windowAt=-1;this.windowLen=0;this.lastReadEnd=-1;}
  readBytes(size,at){
    if(!this.window||size>this.window.length||!size)return null;
    if(at>=this.windowAt&&at+size<=this.windowAt+this.windowLen){this.lastReadEnd=at+size;return this.window.slice(at-this.windowAt,at-this.windowAt+size);}
    // Only prefetch sequential reads; random lookup retains the ordinary path.
    if(this.lastReadEnd!==at){this.lastReadEnd=at+size;return null;}
    this.windowAt=at;this.windowLen=this.handle.read(this.window,{at});
    const n=Math.min(this.windowLen,size);this.lastReadEnd=at+n;return this.window.slice(0,n);
  }
  path_open(flags, rights, fdflags) {
    if(flags & W.OFLAGS_TRUNC) return {ret:W.ERRNO_PERM,fd_obj:null};
    const fd=new DirectFd(this); if(fdflags & W.FDFLAGS_APPEND) fd.fd_seek(0n,W.WHENCE_END);
    return {ret:W.ERRNO_SUCCESS,fd_obj:fd};
  }
}
export class DirectFd extends OpenSyncOPFSFile {
  fd_seek(offset,whence){const old=this.position;const r=super.fd_seek(offset,whence);if(r.offset>BigInt(Number.MAX_SAFE_INTEGER)){this.position=old;return {ret:W.ERRNO_INVAL,offset:0n};}return r;}
  fd_read(size){
    if(this.file.activeFd===this&&this.position>=0n&&this.position<=BigInt(Number.MAX_SAFE_INTEGER)){
      const data=this.file.readBytes(size,Number(this.position));if(data!==null){this.position+=BigInt(data.length);return {ret:W.ERRNO_SUCCESS,data};}
    }
    return super.fd_read(size);
  }
  fd_write(data){if(this.file.activeFd!==this)return {ret:W.ERRNO_PERM,nwritten:0};if(this.position+BigInt(data.byteLength)>BigInt(Number.MAX_SAFE_INTEGER))return {ret:W.ERRNO_INVAL,nwritten:0};this.file.invalidateReadWindow();return super.fd_write(data);}
  fd_allocate(offset,len){if(this.file.activeFd!==this)return W.ERRNO_PERM;if(offset<0n||len<0n||offset+len>BigInt(Number.MAX_SAFE_INTEGER))return W.ERRNO_INVAL;this.file.invalidateReadWindow();return super.fd_allocate(offset,len);}
  fd_filestat_set_size(size){if(this.file.activeFd!==this)return W.ERRNO_PERM;if(size<0n||size>BigInt(Number.MAX_SAFE_INTEGER))return W.ERRNO_INVAL;this.file.invalidateReadWindow();return super.fd_filestat_set_size(size);}
  fd_sync(){if(this.file.activeFd!==this)return W.ERRNO_PERM;return super.fd_sync();}
  fd_tell(){return {ret:0,offset:this.position};}
  fd_filestat_get(){return {ret:0,filestat:this.file.stat()};}
}
export class Mount extends PreopenDirectory {
  constructor(entries, file, creating){super("/db",entries);this.file=file;this.creating=creating;this.used=false;}
  path_open(flags,path,oflags,rights,inherit,fdflags){
    if((oflags & W.OFLAGS_CREAT) && path===DB && this.creating && !this.used){
      if(!(oflags & W.OFLAGS_EXCL)) return {ret:W.ERRNO_PERM,fd_obj:null};
      this.used=true; this.dir.contents.set(DB,this.file);
      return this.file.path_open(oflags,rights,fdflags);
    }
    if(oflags & W.OFLAGS_CREAT) return {ret: this.dir.contents.has(path)? W.ERRNO_EXIST: W.ERRNO_PERM,fd_obj:null};
    return super.path_open(flags,path,oflags,rights,inherit,fdflags);
  }
  path_link(){return W.ERRNO_PERM;} path_unlink_file(){return W.ERRNO_PERM;}
  path_rename(){return W.ERRNO_PERM;} path_create_directory(){return W.ERRNO_PERM;}
}
export async function exists(dir,name){try{return await dir.getFileHandle(name);}catch(e){if(e.name==="NotFoundError") return null;throw e;}}
async function run({name,command,args=[],password}){
  if(!/^[a-zA-Z0-9_-]{1,64}$/.test(name)||!allowed.has(command)||!Array.isArray(args)||args.some(a=>typeof a!=="string"||a.includes("\0")||a.length>1048576)) throw Error("invalid browser database request");
  const counts={create:1,"rel-create":1,put:2,get:1,delete:1,check:0,"rel-check":0,sql:1,stats:0};
  if(args.length>counts[command]||(!["create","rel-create"].includes(command)&&args.length!==counts[command]))throw Error("invalid command arguments");
  if(password!==undefined&&(typeof password!=="string"||!password.isWellFormed()))throw Error("invalid password input");
  if(args.some(a=>!a.isWellFormed()))throw Error("invalid Unicode input");
  const secret=password===undefined?null:new TextEncoder().encode(password);
  if(secret && (!secret.length||secret.length>1024))throw Error("invalid password length");
  try{const module=await getModule();const lock=await acquireDatabase(name);try{
    const dir=lock.dir;
    for(const sidecar of sidecars)if(await exists(dir,sidecar))throw Error("unsupported sidecar present; native recovery required");
    const creating=command==="create"||command==="rel-create";
    const old=await exists(dir,DB);
    if(creating&&old)throw Error("database already exists");
    if(!creating&&!old)throw Error("database not found");
    const fileHandle=old??await dir.getFileHandle(DB,{create:true});
    // No readwrite-unsafe mode and no fallback to an in-memory fake file.
    const handle=await fileHandle.createSyncAccessHandle();
    const file=new DirectFile(handle);const entries=new Map();
    if(!creating)entries.set(DB,file);
    const passFile=secret?new MemFile(secret,{readonly:true}):null;if(passFile)entries.set("password",passFile);
    const mount=new Mount(entries,file,creating);
    const out=[],err=[];let outputBytes=0;const capture=(list,line)=>{outputBytes+=new TextEncoder().encode(line).length+1;if(outputBytes>8*1024*1024)throw Error("output limit exceeded; check commit outcome before retry");list.push(line);};const argv=["atomdb",...(secret?["--encrypted","/db/password"]:[]),command,PATH,...args];
    const runtime=new WASI(argv,[],[new MemFile([]).path_open(0,0n,0).fd_obj,ConsoleStdout.lineBuffered(s=>capture(out,s)),ConsoleStdout.lineBuffered(s=>capture(err,s)),mount],{debug:false});
    // Shim 0.4.2 incorrectly sizes argv using UTF-16 code units; native WASI
    // expects UTF-8 bytes. Supply a checked matching byte size for Unicode.
    const argvSize=argv.reduce((n,a)=>n+new TextEncoder().encode(a).length+1,0);
    runtime.wasiImport.args_sizes_get=(argc,size)=>{const m=new DataView(runtime.inst.exports.memory.buffer);m.setUint32(argc,argv.length,true);m.setUint32(size,argvSize,true);return 0;};
    let held=null;let owner=null;let verified=false;
    const close=runtime.wasiImport.fd_close;
    runtime.wasiImport.fd_close=(fd)=>{if(held===fd){held=null;owner=null;file.activeFd=null;}return close(fd);};
    runtime.wasiImport.random_get=(ptr,len)=>{
      try{const mem=runtime.inst.exports.memory.buffer;if(!Number.isSafeInteger(ptr)||!Number.isSafeInteger(len)||ptr<0||len<0||ptr+len>mem.byteLength)return W.ERRNO_INVAL;
        const dest=new Uint8Array(mem,ptr,len);for(let i=0;i<len;i+=65536)self.crypto.getRandomValues(dest.subarray(i,i+65536));return 0;
      }catch{return W.ERRNO_IO;}
    };
    try{
      const instance=await WebAssembly.instantiate(module,{wasi_snapshot_preview1:runtime.wasiImport,atomdb_browser:{emit_event(){throw Error("reactor-only callback in CLI runtime");},next_bulk_row(){throw Error("reactor-only bulk callback in CLI runtime");}},atomdb_opfs:{
        lock_descriptor(fd){const f=runtime.fds[fd];if(!lock||held!==null||!(f instanceof DirectFd)||f.file!==file||file.handle!==handle)return 1;held=fd;owner=f;file.activeFd=f;verified=true;return 0;},
        unlock_descriptor(fd){if(held!==fd||runtime.fds[fd]!==owner)return 1;held=null;owner=null;file.activeFd=null;return 0;}
      }});
      let code;try{code=runtime.start(instance);}catch(e){throw Error((err.join("\n")||String(e.message??e))+"; native runtime aborted");}
      if(code!==0)throw Error(err.join("\n")||"native engine failed: "+code);
      if(!verified)throw Error("engine did not acquire verified OPFS descriptor lock");
      handle.flush();return {stdout:out.join("\n"),bytes:handle.getSize()};
    }finally{if(passFile)passFile.data.fill(0);if(runtime.inst?.exports?.memory)new Uint8Array(runtime.inst.exports.memory.buffer).fill(0);handle.close();}
  }finally{lock.close();}}finally{if(secret)secret.fill(0);}
}
self.onmessage=async({data})=>{if(busy){self.postMessage({id:data.id,error:"worker busy"});return;}busy=true;try{self.postMessage({id:data.id,result:await run(data)});}catch(e){self.postMessage({id:data.id,error:String(e.message??e)});}finally{busy=false;}};
