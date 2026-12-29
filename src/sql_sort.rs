//! Bounded external SQL sort/DISTINCT. All spill data is authenticated ciphertext.
use super::*;
use std::{cmp::Ordering,collections::BTreeSet,fs::{self,File,OpenOptions},io::{BufReader,BufWriter,Read,Write},path::PathBuf};
use chacha20poly1305::{XChaCha20Poly1305,KeyInit,XNonce,Tag,aead::AeadInPlace};
use zeroize::Zeroizing;
const RUN_BYTES:usize=4*1024*1024;
const ROW_BYTES:usize=1024*1024;
const DISK_BYTES:u64=4*1024*1024*1024;
const FAN_IN:usize=8;
const MAX_RUNS:usize=4096;
const MAGIC:&[u8;8]=b"ATSORT01";
const MAX_COLUMNS:usize=257;
const HEADER:u64=24;
const FRAME_OVERHEAD:u64=21;
#[derive(Debug)]
pub(super) struct SortQuery{
    pub table:String,pub projection:Vec<String>,pub filter:Option<Filter>,pub distinct:bool,
    pub order:Vec<(String,bool)>,pub limit:Option<u64>,pub offset:u64,
}
struct Checked{indices:Vec<Option<usize>>,names:Vec<String>,order:Order}
#[derive(Clone,Copy)]
struct Order{keys:[Option<(usize,bool)>;8]}
#[derive(Debug,PartialEq)]
struct SortRow{id:u64,values:Vec<Value>}
fn compare_values(a:&[Value],b:&[Value])->Ordering{
    for (a,b) in a.iter().zip(b){let o=analytics::cmp(a,b);if o!=Ordering::Equal{return o;}}
    a.len().cmp(&b.len())
}
impl Order{
    fn single(key:usize,descending:bool)->Self{let mut keys=[None;8];keys[0]=Some((key,descending));Self{keys}}
    fn compare(self,a:&SortRow,b:&SortRow)->Ordering{
        for (i,descending) in self.keys.into_iter().flatten(){
            let mut o=analytics::cmp(&a.values[i],&b.values[i]);if descending{o=o.reverse();}
            if o!=Ordering::Equal{return o;}
        }
        compare_values(&a.values,&b.values).then_with(||a.id.cmp(&b.id))
    }
}
fn check(q:&SortQuery,s:&Schema)->Result<Checked>{
    validate_filter(s,&q.filter)?;
    let names=if q.projection==["*"]{std::iter::once("id".into()).chain(s.columns.iter().map(|c|c.name.clone())).collect::<Vec<_>>()}else{q.projection.clone()};
    if names.is_empty()||names.len()>MAX_COLUMNS{return Err(Error::Invalid("sort projection limit"));}
    let indices=names.iter().map(|n|if n=="id"{Ok(None)}else{s.column_index(n).map(Some)}).collect::<Result<Vec<_>>>()?;
    let mut keys=[None;8];
    if q.order.len()>keys.len(){return Err(Error::Invalid("ORDER BY key limit"));}
    for (i,(col,descending)) in q.order.iter().enumerate(){
        let key=names.iter().position(|n|n==col).ok_or(Error::Invalid("ORDER BY column must be projected"))?;
        keys[i]=Some((key,*descending));
    }
    let order=Order{keys};
    Ok(Checked{indices,names,order})
}
fn value_payload(v:&Value)->usize{match v{Value::Text(s)=>s.len(),Value::Blob(b)=>b.len(),Value::Json(j)=>j.as_bytes().len(),Value::Uuid(_)=>16,Value::Decimal(_)=>17,_=>0}}
fn row_cost(values:&[Value])->Result<usize>{
    values.iter().try_fold(128usize,|n,v|n.checked_add(64).and_then(|x|x.checked_add(value_payload(v))).ok_or(Error::Invalid("sort row size overflow")))
}
fn project(row:Row,indices:&[Option<usize>])->Result<SortRow>{
    let n=indices.iter().try_fold(128usize,|n,i|{
        n.checked_add(64).and_then(|x|x.checked_add(i.map_or(0,|i|value_payload(&row.values[i])))).ok_or(Error::Invalid("sort projection size overflow"))
    })?;
    if n>ROW_BYTES{return Err(Error::Invalid("sort projected row exceeds 1 MiB"));}
    Ok(SortRow{id:row.id,values:indices.iter().map(|i|i.map_or(Value::Unsigned(row.id),|i|row.values[i].clone())).collect()})
}
fn field(out:&mut Vec<u8>,b:&[u8])->Result<()>{
    let n=u32::try_from(b.len()).map_err(|_|Error::Invalid("sort field length"))?;
    out.extend_from_slice(&n.to_le_bytes());out.extend_from_slice(b);Ok(())
}
fn pack(row:&SortRow)->Result<Zeroizing<Vec<u8>>>{
    if row.values.len()>MAX_COLUMNS||row_cost(&row.values)?>ROW_BYTES{return Err(Error::Invalid("sort row bound"));}
    let mut b=Zeroizing::new(Vec::new());b.extend_from_slice(&row.id.to_le_bytes());b.extend_from_slice(&(row.values.len()as u16).to_le_bytes());
    for v in &row.values{
        match v{
            Value::Null=>b.push(0),
            Value::Integer(n)=>{b.push(1);b.extend_from_slice(&n.to_le_bytes());},
            Value::Unsigned(n)=>{b.push(2);b.extend_from_slice(&n.to_le_bytes());},
            Value::Real(n) if n.is_finite()=>{b.push(3);b.extend_from_slice(&n.to_le_bytes());},
            Value::Real(_)=>return Err(Error::Invalid("nonfinite sort value")),
            Value::Boolean(n)=>{b.push(4);b.push(u8::from(*n));},
            Value::Text(s)=>{b.push(5);field(&mut b,s.as_bytes())?;},
            Value::Blob(s)=>{b.push(6);field(&mut b,s)?;},
            Value::Uuid(s)=>{b.push(7);b.extend_from_slice(s);},
            Value::Decimal(s)=>{b.push(8);b.extend_from_slice(s.as_bytes());},
            Value::Date(s)=>{b.push(9);b.extend_from_slice(s.as_bytes());},
            Value::Time(s)=>{b.push(10);b.extend_from_slice(s.as_bytes());},
            Value::Timestamp(s)=>{b.push(11);b.extend_from_slice(s.as_bytes());},
            Value::Json(j)=>{b.push(12);field(&mut b,j.as_bytes())?;},
        }
    }
    if b.len()>ROW_BYTES{return Err(Error::Invalid("encoded sort row too large"));}
    Ok(b)
}
fn take<'a>(b:&mut &'a[u8],n:usize)->Result<&'a[u8]>{
    if b.len()<n{return Err(Error::Corrupt("truncated encrypted sort row"));}
    let (x,rest)=b.split_at(n);*b=rest;Ok(x)
}
fn unpack(mut b:&[u8])->Result<SortRow>{
    if b.len()>ROW_BYTES{return Err(Error::Corrupt("sort row length"));}
    let id=u64::from_le_bytes(take(&mut b,8)?.try_into().unwrap());
    let n=u16::from_le_bytes(take(&mut b,2)?.try_into().unwrap())as usize;
    if n==0||n>MAX_COLUMNS{return Err(Error::Corrupt("sort column count"));}
    let mut values=Vec::with_capacity(n);
    for _ in 0..n{
        let v=match take(&mut b,1)?[0]{
            0=>Value::Null,
            1=>Value::Integer(i64::from_le_bytes(take(&mut b,8)?.try_into().unwrap())),
            2=>Value::Unsigned(u64::from_le_bytes(take(&mut b,8)?.try_into().unwrap())),
            3=>{let r=f64::from_le_bytes(take(&mut b,8)?.try_into().unwrap());if !r.is_finite(){return Err(Error::Corrupt("nonfinite sort real"));}Value::Real(r)},
            4=>match take(&mut b,1)?[0]{0=>Value::Boolean(false),1=>Value::Boolean(true),_=>return Err(Error::Corrupt("sort Boolean"))},
            ty@5..=6=>{
                let len=u32::from_le_bytes(take(&mut b,4)?.try_into().unwrap())as usize;let raw=take(&mut b,len)?;
                if ty==5{Value::Text(std::str::from_utf8(raw).map_err(|_|Error::Corrupt("sort UTF8"))?.to_owned())}else{Value::Blob(raw.to_vec())}
            },
            7=>Value::Uuid(take(&mut b,16)?.try_into().unwrap()),
            8=>Value::Decimal(crate::relational::Decimal::from_bytes(take(&mut b,17)?.try_into().unwrap()).map_err(|_|Error::Corrupt("invalid sort decimal"))?),
            9=>Value::Date(crate::relational::Date::from_bytes(take(&mut b,4)?.try_into().unwrap()).map_err(|_|Error::Corrupt("invalid sort date"))?),
            10=>Value::Time(crate::relational::Time::from_bytes(take(&mut b,8)?.try_into().unwrap()).map_err(|_|Error::Corrupt("invalid sort time"))?),
            11=>Value::Timestamp(crate::relational::Timestamp::from_bytes(take(&mut b,8)?.try_into().unwrap()).map_err(|_|Error::Corrupt("invalid sort timestamp"))?),
            12=>{let len=u32::from_le_bytes(take(&mut b,4)?.try_into().unwrap())as usize;if len>crate::relational::MAX_JSON_BYTES{return Err(Error::Corrupt("sort JSON bound"));}let raw=take(&mut b,len)?;Value::Json(crate::relational::Json::parse(std::str::from_utf8(raw).map_err(|_|Error::Corrupt("sort JSON UTF8"))?).map_err(|_|Error::Corrupt("sort JSON syntax"))?)},
            _=>return Err(Error::Corrupt("sort value type")),
        };values.push(v);
    }
    if !b.is_empty()||row_cost(&values)?>ROW_BYTES{return Err(Error::Corrupt("invalid sort row length"));}
    Ok(SortRow{id,values})
}
fn nonce(id:&[u8;16],seq:u64)->[u8;24]{
    let mut n=[0;24];n[..16].copy_from_slice(id);n[16..].copy_from_slice(&seq.to_le_bytes());n
}
fn aad(id:&[u8;16],seq:u64,kind:u8,len:u32)->[u8;37]{
    let mut a=[0;37];a[..8].copy_from_slice(MAGIC);a[8..24].copy_from_slice(id);a[24..32].copy_from_slice(&seq.to_le_bytes());a[32]=kind;a[33..].copy_from_slice(&len.to_le_bytes());a
}
fn random(b:&mut[u8])->Result<()>{getrandom::getrandom(b).map_err(|_|Error::Invalid("secure sort RNG unavailable"))}
fn cipher(key:&[u8;32])->Result<XChaCha20Poly1305>{XChaCha20Poly1305::new_from_slice(key).map_err(|_|Error::Invalid("sort key length"))}
#[derive(Debug)]
struct Run{path:PathBuf,id:[u8;16],count:u64,bytes:u64}
struct Spill{dir:tempfile::TempDir,key:Zeroizing<[u8;32]>,ids:BTreeSet<[u8;16]>,used:u64,limit:u64,seq:u64}
impl Spill{
    fn new(limit:u64)->Result<Self>{
        let mut key=Zeroizing::new([0;32]);random(&mut *key)?;
        let mut builder=tempfile::Builder::new();builder.prefix("atomdb-sort-");
        #[cfg(unix)]{
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        Ok(Self{dir:builder.tempdir()?,key,ids:BTreeSet::new(),used:0,limit,seq:0})
    }
    fn charge(&mut self,n:u64)->Result<()>{
        let v=self.used.checked_add(n).ok_or(Error::Invalid("sort temporary disk overflow"))?;
        if v>self.limit{return Err(Error::Invalid("sort temporary disk budget exceeded"));}self.used=v;Ok(())
    }
    fn writer(&mut self)->Result<RunWriter>{
        let mut id=[0;16];random(&mut id)?;
        if !self.ids.insert(id){return Err(Error::Invalid("duplicate sort run identity"));}
        self.seq=self.seq.checked_add(1).ok_or(Error::Invalid("sort run number overflow"))?;
        let path=self.dir.path().join(format!("run-{:016x}",self.seq));
        let mut opts=OpenOptions::new();opts.write(true).create_new(true);
        #[cfg(unix)]{use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600);}
        self.charge(HEADER)?;
        let mut file=BufWriter::with_capacity(64*1024,opts.open(&path)?);
        file.write_all(MAGIC)?;file.write_all(&id)?;
        Ok(RunWriter{file,cipher:cipher(&self.key)?,run:Run{path,id,count:0,bytes:HEADER}})
    }
    fn remove(&mut self,run:Run)->Result<()>{
        fs::remove_file(run.path)?;self.used=self.used.checked_sub(run.bytes).ok_or(Error::Corrupt("sort disk accounting"))?;Ok(())
    }
}
struct RunWriter{file:BufWriter<File>,cipher:XChaCha20Poly1305,run:Run}
impl RunWriter{
    fn frame(&mut self,spill:&mut Spill,kind:u8,buf:&mut[u8])->Result<()>{
        let len=u32::try_from(buf.len()).map_err(|_|Error::Invalid("sort frame length"))?;
        let bytes=FRAME_OVERHEAD.checked_add(u64::from(len)).ok_or(Error::Invalid("sort frame accounting"))?;
        spill.charge(bytes)?;
        let tag=self.cipher.encrypt_in_place_detached(XNonce::from_slice(&nonce(&self.run.id,self.run.count)),&aad(&self.run.id,self.run.count,kind,len),buf).map_err(|_|Error::Invalid("sort encryption failed"))?;
        self.file.write_all(&[kind])?;self.file.write_all(&len.to_le_bytes())?;self.file.write_all(buf)?;self.file.write_all(&tag)?;
        self.run.bytes=self.run.bytes.checked_add(bytes).ok_or(Error::Invalid("sort file length overflow"))?;
        Ok(())
    }
    fn row(&mut self,spill:&mut Spill,row:&SortRow)->Result<()>{
        let mut buf=pack(row)?;self.frame(spill,0,&mut buf)?;
        self.run.count=self.run.count.checked_add(1).ok_or(Error::Invalid("sort sequence exhausted"))?;Ok(())
    }
    fn finish(mut self,spill:&mut Spill)->Result<Run>{
        self.frame(spill,1,&mut [])?;self.file.flush()?;
        Ok(self.run)
    }
}
struct RunReader{file:BufReader<File>,cipher:XChaCha20Poly1305,id:[u8;16],count:u64,seq:u64,ended:bool}
impl RunReader{
    fn open(run:&Run,key:&[u8;32])->Result<Self>{
        let mut file=BufReader::with_capacity(64*1024,File::open(&run.path)?);
        if file.get_ref().metadata()?.len()!=run.bytes{return Err(Error::Corrupt("sort run file length mismatch"));}
        let mut h=[0;24];file.read_exact(&mut h)?;
        if &h[..8]!=MAGIC||h[8..]!=run.id{return Err(Error::Corrupt("sort run identity mismatch"));}
        Ok(Self{file,cipher:cipher(key)?,id:run.id,count:run.count,seq:0,ended:false})
    }
    fn next(&mut self)->Result<Option<SortRow>>{
        self.next_frame(0)?.map(|b|unpack(&b)).transpose()
    }
    fn next_frame(&mut self,data_kind:u8)->Result<Option<Zeroizing<Vec<u8>>>>{
        if self.ended{return Ok(None);}
        let mut head=[0;5];self.file.read_exact(&mut head)?;
        let kind=head[0];let len=u32::from_le_bytes(head[1..].try_into().unwrap());
        let end=self.seq==self.count;
        if (end&&(kind!=1||len!=0))||(!end&&(kind!=data_kind||len==0||len as usize>ROW_BYTES)){return Err(Error::Corrupt("sort frame shape/count"));}
        let mut buf=Zeroizing::new(vec![0;len as usize]);self.file.read_exact(&mut buf)?;
        let mut tag=[0;16];self.file.read_exact(&mut tag)?;
        self.cipher.decrypt_in_place_detached(XNonce::from_slice(&nonce(&self.id,self.seq)),&aad(&self.id,self.seq,kind,len),&mut buf,Tag::from_slice(&tag)).map_err(|_|Error::Corrupt("sort frame authentication failed"))?;
        if end{
            let mut extra=[0];if self.file.read(&mut extra)?!=0{return Err(Error::Corrupt("sort trailing data"));}
            self.ended=true;return Ok(None);
        }
        self.seq=self.seq.checked_add(1).ok_or(Error::Corrupt("sort sequence overflow"))?;
        Ok(Some(buf))
    }
}
fn merge(runs:&[Run],key:&[u8;32],order:Order,mut visit:impl FnMut(SortRow)->Result<()>)->Result<()>{
    if runs.is_empty()||runs.len()>FAN_IN{return Err(Error::Invalid("sort merge fan-in"));}
    let mut readers=runs.iter().map(|r|RunReader::open(r,key)).collect::<Result<Vec<_>>>()?;
    let mut heads=readers.iter_mut().map(RunReader::next).collect::<Result<Vec<_>>>()?;
    loop{
        let i=heads.iter().enumerate().filter_map(|(i,h)|h.as_ref().map(|r|(i,r))).min_by(|(_,a),(_,b)|order.compare(a,b)).map(|(i,_)|i);
        let Some(i)=i else{break;};
        visit(heads[i].take().unwrap())?;
        heads[i]=readers[i].next()?;
    }
    Ok(())
}
struct Sorter{order:Order,distinct:bool,rows:Vec<SortRow>,bytes:usize,runs:Vec<Run>,spill:Option<Spill>,run_limit:usize,disk_limit:u64}
impl Sorter{
    fn new(order:Order,run_limit:usize,disk_limit:u64)->Self{Self{order,distinct:false,rows:Vec::new(),bytes:0,runs:Vec::new(),spill:None,run_limit,disk_limit}}
    fn with_distinct(mut self,distinct:bool)->Self{self.distinct=distinct;self}
    fn push(&mut self,row:SortRow)->Result<()>{
        let n=row_cost(&row.values)?;
        if n>ROW_BYTES||n>self.run_limit{return Err(Error::Invalid("sort row exceeds run memory budget"));}
        if self.bytes.checked_add(n).is_none_or(|x|x>self.run_limit){self.flush()?;}
        self.bytes+=n;self.rows.push(row);Ok(())
    }
    fn flush(&mut self)->Result<()>{
        if self.rows.is_empty(){return Ok(());}
        if self.runs.len()>=MAX_RUNS{return Err(Error::Invalid("sort run count budget exceeded"));}
        if self.spill.is_none(){self.spill=Some(Spill::new(self.disk_limit)?);}
        let spill=self.spill.as_mut().unwrap();
        self.rows.sort_unstable_by(|a,b|self.order.compare(a,b));
        // Identical projected tuples are adjacent under every allowed order.
        if self.distinct{self.rows.dedup_by(|a,b|compare_values(&a.values,&b.values)==Ordering::Equal);}
        let mut writer=spill.writer()?;
        for row in self.rows.drain(..){writer.row(spill,&row)?;}
        self.runs.push(writer.finish(spill)?);self.bytes=0;Ok(())
    }
    fn finish(self,mut visit:impl FnMut(SortRow)->Result<()>)->Result<()>{
        self.finish_controlled(&mut QueryControl::default(),|row,_|visit(row))
    }
    fn finish_controlled(mut self,control:&mut QueryControl,mut visit:impl FnMut(SortRow,&mut QueryControl)->Result<()>)->Result<()>{
        control.check()?;
        if self.runs.is_empty(){
            self.rows.sort_unstable_by(|a,b|self.order.compare(a,b));if self.distinct{self.rows.dedup_by(|a,b|compare_values(&a.values,&b.values)==Ordering::Equal);}for row in self.rows{control.charge()?;visit(row,control)?;}return Ok(());
        }
        self.flush()?;
        let spill=self.spill.as_mut().unwrap();
        while self.runs.len()>FAN_IN{
            let old=std::mem::take(&mut self.runs);
            let mut iter=old.into_iter();
            loop{
                let group=iter.by_ref().take(FAN_IN).collect::<Vec<_>>();
                if group.is_empty(){break;}
                if group.len()==1{self.runs.extend(group);continue;}
                let mut writer=spill.writer()?;
                // Cipher uses a temporary copied, zeroizing query key, avoiding a borrow of spill during output.
                let key=Zeroizing::new(*spill.key);
                let mut previous:Option<Vec<Value>>=None;
                merge(&group,&key,self.order,|row|{
                    control.charge()?;
                    if self.distinct{
                        if previous.as_ref().is_some_and(|p|compare_values(p,&row.values)==Ordering::Equal){return Ok(());}
                        previous=Some(row.values.clone());
                    }
                    writer.row(spill,&row)
                })?;
                self.runs.push(writer.finish(spill)?);
                for run in group{spill.remove(run)?;}
            }
        }
        merge(&self.runs,&spill.key,self.order,|row|{control.charge()?;visit(row,control)})?;
        for run in self.runs{spill.remove(run)?;}
        Ok(())
    }
}
/// Authenticated bounded spill for partial GROUP BY COUNT(*) results.
pub(super) struct GroupCountSorter(Sorter);
impl GroupCountSorter{
    pub(super) fn new(descending:bool)->Self{Self(Sorter::new(Order::single(0,descending),RUN_BYTES,DISK_BYTES))}
    pub(super) fn push(&mut self,key:Value,count:u64)->Result<()>{
        self.0.push(SortRow{id:count,values:vec![key]})
    }
    pub(super) fn finish(self,control:&mut QueryControl,mut visit:impl FnMut(Value,u64,&mut QueryControl)->Result<()>)->Result<()>{
        self.0.finish_controlled(control,|mut row,c|{
            if row.values.len()!=1||row.id==0{return Err(Error::Corrupt("group count sort shape"));}
            visit(row.values.pop().unwrap(),row.id,c)
        })
    }
}
/// Internal bounded encrypted external sort of unsigned hash/row-ID pairs.
/// Keeps no row payload or original key text in spill runs.
const PAIR_FRAME_KIND:u8=2;
const PAIR_BLOCK_BYTES:usize=64*1024;
// Bound both active merge fan-in and the number of unique run IDs retained
// under one ephemeral spill key.
const MAX_PAIR_RUN_IDS:usize=MAX_RUNS*16;
struct PairWriter{writer:RunWriter,block:Zeroizing<Vec<u8>>,block_limit:usize}
impl PairWriter{
    fn new(spill:&mut Spill,limit:usize)->Result<Self>{
        if spill.ids.len()>=MAX_PAIR_RUN_IDS{return Err(Error::Invalid("index pair run ID budget"));}
        Ok(Self{writer:spill.writer()?,block:Zeroizing::new(Vec::with_capacity(limit)),block_limit:limit})
    }
    fn flush_block(&mut self,spill:&mut Spill)->Result<()>{
        if self.block.is_empty(){return Ok(());}
        self.writer.frame(spill,PAIR_FRAME_KIND,&mut self.block)?;
        self.writer.run.count=self.writer.run.count.checked_add(1).ok_or(Error::Invalid("pair frame sequence overflow"))?;
        self.block.clear();Ok(())
    }
    fn push(&mut self,spill:&mut Spill,pair:(u64,u64))->Result<()>{
        if self.block.len()+16>self.block_limit{self.flush_block(spill)?;}
        self.block.extend_from_slice(&pair.0.to_le_bytes());
        self.block.extend_from_slice(&pair.1.to_le_bytes());Ok(())
    }
    fn finish(mut self,spill:&mut Spill)->Result<Run>{self.flush_block(spill)?;self.writer.finish(spill)}
}
struct PairReader{reader:RunReader,block:Zeroizing<Vec<u8>>,offset:usize,last:Option<(u64,u64)>}
impl PairReader{
    fn open(run:&Run,key:&[u8;32])->Result<Self>{
        Ok(Self{reader:RunReader::open(run,key)?,block:Zeroizing::new(Vec::new()),offset:0,last:None})
    }
    fn next(&mut self)->Result<Option<(u64,u64)>>{
        if self.offset==self.block.len(){
            let Some(block)=self.reader.next_frame(PAIR_FRAME_KIND)? else{return Ok(None);};
            if block.is_empty()||block.len()>PAIR_BLOCK_BYTES||block.len()%16!=0{return Err(Error::Corrupt("index pair block shape"));}
            self.block=block;self.offset=0;
        }
        let pair=(u64::from_le_bytes(self.block[self.offset..self.offset+8].try_into().unwrap()),
            u64::from_le_bytes(self.block[self.offset+8..self.offset+16].try_into().unwrap()));
        if self.last.is_some_and(|old|old>pair){return Err(Error::Corrupt("unordered index pair run"));}
        self.last=Some(pair);self.offset+=16;Ok(Some(pair))
    }
}
fn merge_pair_runs(runs:&[Run],key:&[u8;32],mut visit:impl FnMut((u64,u64))->Result<()>)->Result<()>{
    if runs.is_empty()||runs.len()>FAN_IN{return Err(Error::Invalid("index pair merge fan-in"));}
    let mut readers=runs.iter().map(|r|PairReader::open(r,key)).collect::<Result<Vec<_>>>()?;
    let mut heads=readers.iter_mut().map(PairReader::next).collect::<Result<Vec<_>>>()?;
    loop{
        let next=heads.iter().enumerate().filter_map(|(i,p)|p.map(|pair|(i,pair))).min_by_key(|x|x.1);
        let Some((i,pair))=next else{break;};
        visit(pair)?;heads[i]=readers[i].next()?;
    }Ok(())
}
fn merge_pair_group(spill:&mut Spill,runs:Vec<Run>,limit:usize)->Result<Run>{
    let mut out=PairWriter::new(spill,limit)?;
    let key=Zeroizing::new(*spill.key);
    merge_pair_runs(&runs,&key,|pair|out.push(spill,pair))?;
    let run=out.finish(spill)?;
    for old in runs{spill.remove(old)?;}Ok(run)
}
pub(crate) struct IndexPairSorter{
    pairs:Vec<(u64,u64)>,
    max_pairs:usize,
    block_limit:usize,
    runs:Vec<(u32,Run)>,
    spill:Option<Spill>,
}
impl IndexPairSorter{
    /// Compact fixed-size pairs; large sets spill sorted authenticated
    /// blocks instead of one AEAD frame and allocated Value per pair.
    /// Leveled fan-in bounds active runs even under small memory budgets.
    pub(crate) fn new(memory_bytes:usize)->Self{
        let budget=memory_bytes.clamp(4096,16*1024*1024);
        Self{pairs:Vec::new(),max_pairs:budget/16,block_limit:budget.min(PAIR_BLOCK_BYTES)/16*16,runs:Vec::new(),spill:None}
    }
    fn flush(&mut self)->Result<()>{
        if self.pairs.is_empty(){return Ok(());}
        self.pairs.sort_unstable();
        if self.spill.is_none(){self.spill=Some(Spill::new(DISK_BYTES)?);}
        let spill=self.spill.as_mut().unwrap();
        let mut out=PairWriter::new(spill,self.block_limit)?;
        for pair in self.pairs.drain(..){out.push(spill,pair)?;}
        self.runs.push((0,out.finish(spill)?));
        loop{
            let n=self.runs.len();if n<FAN_IN{break;}
            let level=self.runs[n-1].0;
            if !self.runs[n-FAN_IN..].iter().all(|r|r.0==level){break;}
            let old=self.runs.split_off(n-FAN_IN).into_iter().map(|r|r.1).collect();
            let run=merge_pair_group(spill,old,self.block_limit)?;
            self.runs.push((level.checked_add(1).ok_or(Error::Invalid("index pair merge level"))?,run));
        }
        Ok(())
    }
    pub(crate) fn push(&mut self,hash:u64,row_id:u64)->Result<()>{
        if self.pairs.len()==self.max_pairs{self.flush()?;}
        if self.pairs.len()==self.pairs.capacity(){
            let cap=self.pairs.capacity();let next=cap.saturating_mul(2).max(64).min(self.max_pairs);
            self.pairs.try_reserve_exact(next-cap).map_err(|_|Error::Invalid("index pair memory allocation"))?;
        }
        self.pairs.push((hash,row_id));Ok(())
    }
    pub(crate) fn finish(mut self,mut visit:impl FnMut(u64,u64)->Result<()>)->Result<()>{
        if self.runs.is_empty(){
            self.pairs.sort_unstable();for(key,id)in self.pairs{visit(key,id)?;}return Ok(());
        }
        self.flush()?;drop(self.pairs);
        let spill=self.spill.as_mut().unwrap();
        let mut runs=self.runs.into_iter().map(|r|r.1).collect::<Vec<_>>();
        while runs.len()>FAN_IN{
            let old=std::mem::take(&mut runs);let mut iter=old.into_iter();
            loop{
                let group=iter.by_ref().take(FAN_IN).collect::<Vec<_>>();
                if group.is_empty(){break;}
                if group.len()==1{runs.extend(group);}
                else{runs.push(merge_pair_group(spill,group,self.block_limit)?);}
            }
        }
        merge_pair_runs(&runs,&spill.key,|p|visit(p.0,p.1))?;
        for run in runs{spill.remove(run)?;}Ok(())
    }
}
fn ordered_desc_index<'a>(t:&'a crate::relational::TableInfo,q:&SortQuery)->Option<&'a str>{
    if q.distinct||q.limit.is_none()||q.order.len()!=2||q.order[1]!=("id".into(),true)||!q.order[0].1{return None;}
    let col=t.schema.column_index(&q.order[0].0).ok()?;
    if t.schema.columns[col].nullable{return None;}
    t.indexes.iter().find(|i| i.column as usize==col&&i.entries==t.rows&&!i.unique&&i.predicate.is_none()&&i.included.is_empty()&&i.key_kind==crate::relational::IndexKeyKind::Numeric).map(|i|i.name.as_str())
}
pub(super) fn explain(tx:&mut RelTx<'_>,q:&SortQuery,out:&mut dyn FnMut(Event)->Result<()>)->Result<()>{
    let t=tx.table(&q.table)?;check(&q,&t.schema)?;
    if let Some(index)=ordered_desc_index(&t,q){
        out(Event::Columns(vec!["plan".into()]))?;
        return out(Event::Row(vec![Value::Text(format!("ORDERED DESCENDING POSTING INDEX {index} LIMIT EARLY STOP"))]));
    }
    let plan=choose_plan(&t,&q.filter,false,false)?;
    out(Event::Columns(vec!["plan".into()]))?;
    out(Event::Row(vec![Value::Text(format!("BOUNDED EXTERNAL{} SORT (ENCRYPTED SPILL) -> {}",if q.distinct{" DISTINCT"}else{""},plan_label(&plan)))]))
}
pub(super) fn execute(tx:&mut RelTx<'_>,q:SortQuery,control:&mut QueryControl,out:&mut dyn FnMut(Event)->Result<()>)->Result<()>{
    let t=tx.table(&q.table)?;let checked=check(&q,&t.schema)?;
    let plan=choose_plan(&t,&q.filter,false,false)?;
    out(Event::Columns(checked.names))?;
    if q.limit==Some(0){return Ok(());}
    if let Some(index)=ordered_desc_index(&t,&q){
        let mut skip=q.offset;let mut emitted=0u64;let limit=q.limit.unwrap();
        tx.scan_posting_desc(&q.table,index,|row|{
            control.charge()?;
            if predicate(&t.schema,&row,&q.filter)?{
                if skip>0{skip-=1;}else{
                    out(Event::Row(project(row,&checked.indices)?.values))?;
                    emitted=emitted.checked_add(1).ok_or(Error::Invalid("sort result count overflow"))?;
                }
            }
            Ok(emitted<limit)
        })?;
        return Ok(());
    }
    let mut sorter=Sorter::new(checked.order,RUN_BYTES,DISK_BYTES).with_distinct(q.distinct);
    let mut visit=|row:Row|->Result<bool>{
        control.charge()?;
        if predicate(&t.schema,&row,&q.filter)?{sorter.push(project(row,&checked.indices)?)?;}Ok(true)
    };
    match plan{
        Plan::Primary(id)=>{if let Some(r)=tx.get(&q.table,id)?{visit(r)?;}},
        Plan::PrimaryRange(range)=>{if let Some((lo,hi))=range{tx.scan(&q.table,lo,hi,&mut visit)?;}},
        Plan::UniqueEq(_,column,value)=>{if let Some(r)=tx.lookup_unique(&q.table,&column,&value)?{visit(r)?;}},
        Plan::UniqueRange(_,column,range)=>{if let Some((lo,hi))=range{tx.scan_unique_encoded(&q.table,&column,lo,hi,&mut visit)?;}},
        Plan::PostingEq(_,column,key)=>{if let Some(k)=key{tx.scan_posting_encoded(&q.table,&column,k,k,&mut visit)?;}},
        Plan::PostingRange(_,column,range)=>{if let Some((lo,hi))=range{tx.scan_posting_encoded(&q.table,&column,lo,hi,&mut visit)?;}},
        Plan::TextEq(_,column,value)=>tx.scan_text_eq(&q.table,&column,&value,&mut visit)?,
        Plan::CompositeEq(index,values)=>tx.scan_composite_eq(&q.table,&index,&values,&mut visit)?,
        Plan::PartialEq(index,value,_)=>tx.scan_partial_eq(&q.table,&index,&value,&mut visit)?,
        Plan::FullTextEq(_,column,query)=>tx.scan_fulltext_match(&q.table,&column,&query,&mut visit)?,
        Plan::Scan=>tx.scan(&q.table,0,u64::MAX,&mut visit)?,
        Plan::MetadataCount=>return Err(Error::Corrupt("unexpected sort metadata plan")),
    }
    let mut previous:Option<Vec<Value>>=None;let mut emitted=0u64;let mut skip=q.offset;
    sorter.finish_controlled(control,|row,_|{
        // Continue authenticating every run even after LIMIT, without outputting extra rows.
        if q.limit.is_some_and(|n|emitted>=n){return Ok(());}
        if q.distinct&&previous.as_ref().is_some_and(|p|compare_values(p,&row.values)==Ordering::Equal){return Ok(());}
        if q.distinct{previous=Some(row.values.clone());}
        if skip>0{skip-=1;return Ok(());}
        out(Event::Row(row.values))?;
        emitted=emitted.checked_add(1).ok_or(Error::Invalid("sort result count overflow"))?;Ok(())
    })
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn compact_pair_sort_exact_in_memory_and_authenticated_external_fallback(){
        for count in [200usize,1200,3000]{
            let mut sorter=IndexPairSorter::new(4096);let mut expected=Vec::new();
            for id in (0..count as u64).rev(){let key=(id.wrapping_mul(7919))%37;sorter.push(key,id).unwrap();expected.push((key,id));}
            assert_eq!(sorter.spill.is_some(),count>256);
            expected.sort_unstable();let mut got=Vec::new();sorter.finish(|k,id|{got.push((k,id));Ok(())}).unwrap();assert_eq!(got,expected);
        }
    }
    #[test]
    fn encrypted_pair_block_tamper_and_format_confusion_fail_closed(){
        let mut spill=Spill::new(1024*1024).unwrap();
        let mut out=PairWriter::new(&mut spill,4096).unwrap();
        for id in 0..300u64{out.push(&mut spill,(id%1,id)).unwrap();}
        let run=out.finish(&mut spill).unwrap();
        let original=fs::read(&run.path).unwrap();
        // General row reader cannot accept the authenticated pair kind.
        assert!(RunReader::open(&run,&spill.key).unwrap().next().is_err());
        let mut bad=original.clone();bad[HEADER as usize+5]^=1;fs::write(&run.path,&bad).unwrap();
        assert!(PairReader::open(&run,&spill.key).unwrap().next().is_err());
        fs::write(&run.path,&original).unwrap();let mut reader=PairReader::open(&run,&spill.key).unwrap();
        for id in 0..300u64{assert_eq!(reader.next().unwrap(),Some((0,id)));}assert!(reader.next().unwrap().is_none());
        drop(reader);spill.remove(run).unwrap();
    }
    fn row(id:u64,text:&str)->SortRow{SortRow{id,values:vec![Value::Text(text.into())]}}
    fn make_run(spill:&mut Spill)->Run{
        let mut w=spill.writer().unwrap();w.row(spill,&row(1,"private-marker-aaaaaaaa")).unwrap();w.row(spill,&row(2,"private-marker-bbbbbbbb")).unwrap();w.finish(spill).unwrap()
    }
    #[test]
    fn encrypted_frames_identity_sequence_end_and_tamper_fail_closed(){
        let mut spill=Spill::new(1024*1024).unwrap();let a=make_run(&mut spill);let b=make_run(&mut spill);
        assert_ne!(a.id,b.id);
        #[cfg(unix)]{
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&a.path).unwrap().permissions().mode()&0o077,0);
            assert_eq!(fs::metadata(spill.dir.path()).unwrap().permissions().mode()&0o077,0);
        }
        let original=fs::read(&a.path).unwrap();let other=fs::read(&b.path).unwrap();
        assert!(!original.windows(b"private-marker".len()).any(|w|w==b"private-marker"));assert_ne!(original,other);
        let mut rd=RunReader::open(&a,&spill.key).unwrap();assert_eq!(rd.next().unwrap().unwrap(),row(1,"private-marker-aaaaaaaa"));assert_eq!(rd.next().unwrap().unwrap(),row(2,"private-marker-bbbbbbbb"));assert!(rd.next().unwrap().is_none());drop(rd);
        let mut tamper=original.clone();tamper[HEADER as usize+5]^=0x80;fs::write(&a.path,&tamper).unwrap();
        assert!(RunReader::open(&a,&spill.key).unwrap().next().is_err());
        fs::write(&a.path,&other).unwrap();assert!(RunReader::open(&a,&spill.key).is_err());
        let mut replay=original.clone();let size=u32::from_le_bytes(original[HEADER as usize+1..HEADER as usize+5].try_into().unwrap())as usize+FRAME_OVERHEAD as usize;
        let first=HEADER as usize;replay[first+size..first+2*size].copy_from_slice(&original[first..first+size]);fs::write(&a.path,&replay).unwrap();
        let mut rd=RunReader::open(&a,&spill.key).unwrap();assert!(rd.next().unwrap().is_some());assert!(rd.next().is_err());drop(rd);
        let mut final_bad=original.clone();*final_bad.last_mut().unwrap()^=1;fs::write(&a.path,&final_bad).unwrap();
        let mut rd=RunReader::open(&a,&spill.key).unwrap();assert!(rd.next().unwrap().is_some());assert!(rd.next().unwrap().is_some());assert!(rd.next().is_err());drop(rd);
        fs::write(&a.path,&original[..original.len()-1]).unwrap();assert!(RunReader::open(&a,&spill.key).is_err());
        let mut wrong=Zeroizing::new([0;32]);random(&mut *wrong).unwrap();fs::write(&a.path,&original).unwrap();
        assert!(RunReader::open(&a,&wrong).unwrap().next().is_err());
        let dir=spill.dir.path().to_owned();drop(spill);assert!(!dir.exists());
    }
    #[test]
    fn actual_multi_pass_merge_exact_and_cleanup_on_cancel_or_disk_bound(){
        let order=Order::single(0,true);
        let mut sorter=Sorter::new(order,512,1024*1024);
        let mut reference=vec![];
        for i in 0..100{
            let text=format!("{:03}",i%17);sorter.push(row(i,&text)).unwrap();reference.push(row(i,&text));
        }
        assert!(sorter.runs.len()>FAN_IN);
        let dir=sorter.spill.as_ref().unwrap().dir.path().to_owned();
        reference.sort_unstable_by(|a,b|order.compare(a,b));let mut actual=vec![];
        sorter.finish(|row|{actual.push(row);Ok(())}).unwrap();assert_eq!(actual,reference);assert!(!dir.exists());
        let mut cancelled=Sorter::new(order,512,1024*1024);
        for i in 0..20{cancelled.push(row(i,"cancel")).unwrap();}
        let dir=cancelled.spill.as_ref().unwrap().dir.path().to_owned();
        assert!(cancelled.finish(|_|Err(Error::Invalid("cancel fixture"))).is_err());assert!(!dir.exists());
        let mut limited=Sorter::new(order,512,64);
        limited.push(row(1,"budget")).unwrap();limited.push(row(2,"budget")).unwrap();
        assert!(limited.push(row(3,"budget")).is_err());
        let dir=limited.spill.as_ref().unwrap().dir.path().to_owned();drop(limited);assert!(!dir.exists());
    }
    #[test]
    fn run_and_intermediate_distinct_pruning_exact_tuple_semantics(){
        let order=Order::single(0,true);
        let mut sorter=Sorter::new(order,512,1024*1024).with_distinct(true);
        for i in 0..100{sorter.push(row(i,&format!("{:03}",i%7))).unwrap();}
        assert!(sorter.runs.len()>FAN_IN);
        let dir=sorter.spill.as_ref().unwrap().dir.path().to_owned();
        let mut actual=vec![];sorter.finish(|r|{
            if actual.last().is_none_or(|p:&SortRow|compare_values(&p.values,&r.values)!=Ordering::Equal){actual.push(r);}Ok(())
        }).unwrap();
        assert_eq!(actual,(0..7).rev().map(|i|row(i,&format!("{i:03}"))).collect::<Vec<_>>());
        assert!(!dir.exists());
    }
    #[test]
    fn typed_sort_codec_exact_and_mutated_frames_bounded(){
        let row=SortRow{id:u64::MAX,values:vec![Value::Null,Value::Integer(-99),Value::Unsigned(u64::MAX),Value::Real(2.5),Value::Boolean(true),Value::Text("မြန်မာ😀".into()),Value::Blob(vec![0,255]),Value::Uuid([0xfe;16]),Value::Decimal(crate::relational::Decimal::parse("123456789.0123456789").unwrap()),Value::Date(crate::relational::Date::new(-1).unwrap()),Value::Time(crate::relational::Time::new(86399999999).unwrap()),Value::Timestamp(crate::relational::Timestamp::new(-1).unwrap())]};
        let packed=pack(&row).unwrap();assert_eq!(unpack(&packed).unwrap(),row);
        use crate::fuzz_regression::{Rng,mutate};
        let mut rng=Rng(0x12edb192fcad1234);let mut valid=0;
        for _ in 0..100_000{let b=mutate(&mut rng,packed.to_vec(),true);if unpack(&b).is_ok(){valid+=1;}}
        assert!(valid>0&&valid<100_000);
    }
}
