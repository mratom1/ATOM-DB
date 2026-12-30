import assert from 'node:assert/strict';
globalThis.self=globalThis;
const {DirectFile,DirectFd}=await import('./dist/worker.mjs');
let bytes=Uint8Array.from({length:300000},(_,i)=>i%251),reads=0,writes=0;
const handle={
 read(out,{at}){reads++;const n=Math.max(0,Math.min(out.length,bytes.length-at));out.set(bytes.subarray(at,at+n));return n;},
 write(src,{at}){writes++;bytes.set(src,at);return src.length;},
 getSize(){return bytes.length;},truncate(n){const b=new Uint8Array(n);b.set(bytes.subarray(0,n));bytes=b;},flush(){}
};
const f=new DirectFile(handle),d=new DirectFd(f);f.activeFd=d;
const read=(at,n)=>{d.fd_seek(BigInt(at),0);const r=d.fd_read(n);assert.equal(r.ret,0);assert.deepEqual(r.data,bytes.slice(at,at+n));};
f.beginReadWindow();read(0,4096);read(4096,4096);for(let i=2;i<20;i++)read(i*4096,4096);
assert.equal(reads,2,'sequential range must use two physical calls');
assert.equal(d.position,81920n);
d.fd_seek(16384n,0);assert.equal(d.fd_write(Uint8Array.of(12,34,56)).nwritten,3);assert.equal(writes,1);read(16384,4096);assert.equal(reads,3);
read(20480,4096);assert.equal(reads,4);
assert.equal(d.fd_filestat_set_size(21000n),0);read(20480,4096);assert.equal(reads,5);read(21000,4096);assert.equal(d.position,21000n);
f.endReadWindow();assert.equal(f.window,null);read(0,4096);read(4096,4096);assert.equal(reads,8);
f.beginReadWindow();read(0,4096);read(4096,4096);const held=f.window;f.endReadWindow();assert.ok(held.every(v=>v===0));
const unauthorized=new DirectFd(f);assert.equal(unauthorized.fd_write(Uint8Array.of(1)).nwritten,0);assert.equal(writes,1);
console.log('PASS read window: physical read coalescing, write invalidation, truncate/EOF, request reset, zeroization, locked write gate');
