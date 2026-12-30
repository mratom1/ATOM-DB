import assert from 'node:assert/strict';
import {PackedResultWriter,readPackedRows} from './packed.mjs';
const m=new ArrayBuffer(4096),d=new DataView(m),b=new Uint8Array(m),e=0,p=64;
function event(kind,count){d.setUint32(e,kind,true);d.setUint32(e+8,p,true);d.setUint32(e+12,count,true);}
function cell(i,tag,bytes){const a=p+i*40;d.setUint32(a,tag,true);if(bytes){const off=1024+i*128; b.set(bytes,off);d.setUint32(a+32,off,true);d.setUint32(a+36,bytes.length,true);}return a;}
const enc=new TextEncoder(),w=new PackedResultWriter();
event(1,13);for(let i=0;i<13;i++)cell(i,5,enc.encode('c'+i));w.event(m,e);
event(2,13);cell(0,0);d.setBigInt64(cell(1,1)+8,-9223372036854775808n,true);d.setBigUint64(cell(2,2)+16,18446744073709551615n,true);d.setFloat64(cell(3,3)+24,0.125,true);d.setBigUint64(cell(4,4)+16,1n,true);cell(5,5,enc.encode('မြန်မာ🎬'));cell(6,6,Uint8Array.of(1,0,255));cell(7,7,new Uint8Array(16).fill(7));cell(8,8,new Uint8Array(17).fill(8));d.setBigInt64(cell(9,9)+8,-123n,true);d.setBigUint64(cell(10,10)+16,12345n,true);d.setBigInt64(cell(11,11)+8,-456n,true);cell(12,12,enc.encode('{"a":"မြန်မာ"}'));w.event(m,e);
const packet=w.finish(),row=[...readPackedRows(packet)][0];w.clear();
assert.deepEqual(row,[null,-9223372036854775808n,{type:'u64',value:18446744073709551615n},0.125,true,'မြန်မာ🎬',Uint8Array.of(1,0,255),{type:'uuid',value:new Uint8Array(16).fill(7)},{type:'decimal',value:new Uint8Array(17).fill(8)},{type:'date',value:-123n},{type:'time',value:12345n},{type:'timestamp',value:-456n},{type:'json',value:'{"a":"မြန်မာ"}'}]);
assert.throws(()=>[...readPackedRows({...packet,data:packet.data.slice(0,-1)})],/truncated/);
assert.throws(()=>[...readPackedRows({...packet,data:new Uint8Array([...new Uint8Array(packet.data),0]).buffer})],/trailing/);
const invalid=packet.data.slice();new Uint8Array(invalid)[0]=255;assert.throws(()=>[...readPackedRows({...packet,data:invalid})],/unknown/);
assert.throws(()=>[...readPackedRows({...packet,rowCount:100001})],/invalid/);
console.log('PASS all 13 value tags, Unicode, bounds, malformed packet rejection');
