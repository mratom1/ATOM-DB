// Version 1 portable typed result packet: tag, fixed-width numeric value or
// length-prefixed bytes. Only authenticated native SQL results enter this path.
const MAX=8*1024*1024, decoder=new TextDecoder('utf-8',{fatal:true});
export class PackedResultWriter{
  constructor(){this.bytes=new Uint8Array(16384);this.view=new DataView(this.bytes.buffer);this.used=0;this.columns=null;this.rows=0;}
  reserve(n){if(n<0||n>MAX-this.used)throw Error('packed result byte limit; paginate');if(this.used+n>this.bytes.length){const b=new Uint8Array(Math.min(MAX,Math.max(this.used+n,this.bytes.length*2)));b.set(this.bytes.subarray(0,this.used));this.bytes.fill(0);this.bytes=b;this.view=new DataView(b.buffer);}}
  event(native,event){
    const d=new DataView(native),kind=d.getUint32(event,true),ptr=d.getUint32(event+8,true),count=d.getUint32(event+12,true);
    if(count>4096)throw Error('packed column limit');
    if(kind===1){if(this.columns!==null)throw Error('packed result requires one rowset');this.columns=[];for(let i=0;i<count;i++){const p=ptr+i*40;if(d.getUint32(p,true)!==5)throw Error('column name type');this.columns.push(decoder.decode(new Uint8Array(native,d.getUint32(p+32,true),d.getUint32(p+36,true))));}return;}
    if(kind===4)return;
    if(kind!==2||this.columns===null||count!==this.columns.length||this.rows>=100000)throw Error('packed result row limit or shape');
    for(let i=0;i<count;i++){
      const p=ptr+i*40,tag=d.getUint32(p,true);
      if(tag===0){this.reserve(1);this.bytes[this.used++]=0;continue;}
      if(tag===4){this.reserve(2);let n=d.getBigUint64(p+16,true);if(n!==0n&&n!==1n)throw Error('invalid Boolean');this.bytes[this.used++]=tag;this.bytes[this.used++]=Number(n);continue;}
      if(tag===1||tag===2||tag===3||tag===9||tag===10||tag===11){
        this.reserve(9);this.bytes[this.used++]=tag;
        const from=p+(tag===3?24:tag===2||tag===10?16:8);
        this.bytes.set(new Uint8Array(native,from,8),this.used);this.used+=8;continue;
      }
      if(tag===5||tag===6||tag===7||tag===8||tag===12){
        const from=d.getUint32(p+32,true),len=d.getUint32(p+36,true);
        this.reserve(5+len);this.bytes[this.used++]=tag;this.view.setUint32(this.used,len,true);this.used+=4;
        this.bytes.set(new Uint8Array(native,from,len),this.used);this.used+=len;continue;
      }
      throw Error('unknown result type');
    }
    this.rows++;
  }
  finish(){if(this.columns===null)throw Error('packed result requires a rowset');return {format:1,columns:this.columns,rowCount:this.rows,data:this.bytes.slice(0,this.used).buffer};}
  clear(){this.bytes.fill(0);}
}
export function* readPackedRows(packet){
  if(packet?.format!==1||!(packet.data instanceof ArrayBuffer)||packet.data.byteLength>MAX||!Array.isArray(packet.columns)||packet.columns.length>4096||!packet.columns.every(c=>typeof c==='string')||!Number.isSafeInteger(packet.rowCount)||packet.rowCount<0||packet.rowCount>100000)throw Error('invalid packed result');
  const b=new Uint8Array(packet.data),d=new DataView(packet.data),width=packet.columns.length;
  let pos=packet.dataOffset??0;if(!Number.isSafeInteger(pos)||pos<0||pos>b.length)throw Error('invalid packet offset');function need(n){if(n>b.length-pos)throw Error('truncated packed result');}
  const typed={2:'u64',7:'uuid',8:'decimal',9:'date',10:'time',11:'timestamp',12:'json'};
  for(let r=0;r<packet.rowCount;r++){
    const row=new Array(width);
    for(let i=0;i<width;i++){
      need(1);const tag=b[pos++];let v;
      if(tag===0)v=null;
      else if(tag===4){need(1);let flag=b[pos++];if(flag>1)throw Error('invalid Boolean');v=flag===1;}
      else if(tag===1||tag===9||tag===11){need(8);v=d.getBigInt64(pos,true);pos+=8;}
      else if(tag===2||tag===10){need(8);v=d.getBigUint64(pos,true);pos+=8;}
      else if(tag===3){need(8);v=d.getFloat64(pos,true);pos+=8;if(!Number.isFinite(v))throw Error('invalid REAL');}
      else if(tag===5||tag===6||tag===7||tag===8||tag===12){need(4);const n=d.getUint32(pos,true);pos+=4;need(n);const data=b.subarray(pos,pos+n);pos+=n;if(tag===7&&n!==16||tag===8&&n!==17)throw Error('invalid binary type width');v=tag===5||tag===12?decoder.decode(data):data.slice();}
      else throw Error('unknown packed result tag');
      row[i]=typed[tag]?{type:typed[tag],value:v}:v;
    }
    yield row;
  }
  if(pos!==b.length)throw Error('trailing bytes in packed result');
}
