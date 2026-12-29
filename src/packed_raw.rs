//! Opt-in native compact raw B+tree (mode 5). Existing formats remain unchanged.
use super::{Db, Entry, Error, Page, Result, Stats, Tx, Value, COMPACT_RAW_VERSION, COMPRESSED_RAW_VERSION, MAX_VALUE, PAGE_HEADER};
use std::path::Path;

pub struct CompactRawDb { db: Db }
impl CompactRawDb {
    pub fn create(path: impl AsRef<Path>, page_size: u32) -> Result<Self> {
        Ok(Self { db: Db::create_mode(path, page_size, COMPACT_RAW_VERSION)? })
    }
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Ok(Self { db: Db::open_mode(path, COMPACT_RAW_VERSION)? })
    }
    pub fn create_encrypted(path: impl AsRef<Path>, page_size:u32,password:&[u8],key:Option<&[u8;32]>) -> Result<Self> {
        Ok(Self { db: Db::create_encrypted_mode(path,page_size,COMPACT_RAW_VERSION,password,key)? })
    }
    pub fn open_encrypted(path:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>) -> Result<Self> {
        Ok(Self {db:Db::open_encrypted_mode(path,COMPACT_RAW_VERSION,password,key)?})
    }
    /// Explicit opt-in compression: each inline value independently compressed.
    /// Never silently converts an existing mode-5 file.
    pub fn create_compressed(path:impl AsRef<Path>,ps:u32)->Result<Self>{
        Ok(Self{db:Db::create_mode(path,ps,COMPRESSED_RAW_VERSION)?})
    }
    pub fn open_compressed(path:impl AsRef<Path>)->Result<Self>{
        Ok(Self{db:Db::open_mode(path,COMPRESSED_RAW_VERSION)?})
    }
    pub fn create_compressed_encrypted(path:impl AsRef<Path>,ps:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        Ok(Self{db:Db::create_encrypted_mode(path,ps,COMPRESSED_RAW_VERSION,password,key)?})
    }
    pub fn open_compressed_encrypted(path:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        Ok(Self{db:Db::open_encrypted_mode(path,COMPRESSED_RAW_VERSION,password,key)?})
    }
    pub fn transaction(&mut self)->Result<Tx<'_>> { self.db.transaction() }
    pub fn get(&mut self,key:u64)->Result<Option<Vec<u8>>> { self.db.get(key) }
    pub fn scan(&mut self,lo:u64,hi:u64,visitor:impl FnMut(u64,&[u8])->Result<bool>)->Result<()> { self.db.scan(lo,hi,visitor) }
    pub fn verify_each(&mut self,visitor:impl FnMut(u64,&[u8])->Result<()>)->Result<u64> { self.db.verify_each(visitor) }
    pub fn check(&mut self)->Result<u64> { self.verify_each(|_,_|Ok(())) }
    pub fn stats(&self)->Result<Stats>{self.db.stats()}
    /// Enable bounded reuse of pages unreachable from both valid superblocks.
    /// Subsequent transactions refresh automatically as the committed file grows.
    pub fn enable_page_reuse(&mut self,policy:crate::packed_reuse::ReusePolicy)->Result<()>{
        self.db.configure_packed_reuse(policy)
    }
    pub fn reuse_stats(&self)->crate::packed_reuse::ReuseStats{
        self.db.reuse.as_ref().map_or_else(Default::default,|p|p.stats())
    }
    pub fn configure_buffers(&mut self,read_bytes:usize,dirty_bytes:usize)->Result<()> { self.db.configure_buffers(read_bytes,dirty_bytes) }
    /// Compact into a new independent database of the same native format.
    /// The original remains untouched; do not replace it in place or treat
    /// the copy as the same database identity/history.
    pub fn compact_copy(&mut self,destination:impl AsRef<Path>,credentials:Option<(&[u8],Option<&[u8;32]>)>)->Result<crate::compact::CompactReport>{
        let version=self.db.stats()?.format_version;
        if !matches!(version,COMPACT_RAW_VERSION|COMPRESSED_RAW_VERSION){
            return Err(Error::Invalid("invalid compact raw source format"));
        }
        copy_to_mode(&mut self.db,destination.as_ref(),credentials,version)
    }
}
/// Non-destructive conversion: preserve all logical records and encryption state.
/// Staging is created in the destination directory and published only after exact reopen.
pub fn copy_to_compact(source:&mut Db,dest:impl AsRef<Path>,credentials:Option<(&[u8],Option<&[u8;32]>)>)->Result<crate::compact::CompactReport>{
    copy_to_mode(source,dest.as_ref(),credentials,COMPACT_RAW_VERSION)
}
pub fn copy_to_compressed(source:&mut Db,dest:impl AsRef<Path>,credentials:Option<(&[u8],Option<&[u8;32]>)>)->Result<crate::compact::CompactReport>{
    copy_to_mode(source,dest.as_ref(),credentials,COMPRESSED_RAW_VERSION)
}
fn copy_to_mode(source:&mut Db,dest:&Path,credentials:Option<(&[u8],Option<&[u8;32]>)>,target_mode:u32)->Result<crate::compact::CompactReport>{
    if source.file.pq_only(){return Err(Error::Invalid("PQ-only source requires fresh owner-encrypted copy"));}
    let stats=source.stats()?;
    if (stats.format_version!=super::VERSION&&stats.format_version!=target_mode)||stats.header_degraded||stats.encrypted!=credentials.is_some(){
        return Err(Error::Invalid("healthy native raw source required; encrypted source requires encrypted destination"));
    }
    if credentials.is_some_and(|(p,_)|p.is_empty()||p.len()>1024){return Err(Error::Invalid("invalid destination credential"));}
    crate::backup::require_new(dest)?;crate::journal::ensure_no_association(dest)?;crate::journal::ensure_no_pending(dest)?;
    let count=source.check()?;
    let (file,path)=tempfile::NamedTempFile::new_in(crate::backup::parent_of(dest))?.into_parts();
    let backing=match credentials{
        Some((password,key))=>crate::encrypted_file::Backing::init_encrypted(file,target_mode,stats.page_size,password,key)?,
        None=>{super::lock_file(&file)?;crate::encrypted_file::Backing::Plain(file)}
    };
    let mut target=Db::create_on(backing,stats.page_size,target_mode)?;
    let mut tx=target.transaction()?;let n=tx.bulk_load_sorted(source.cursor()?)?;
    if n!=count{return Err(Error::Corrupt("packed conversion count"));}
    tx.commit()?;drop(target);
    let mut target=match credentials{
        Some((password,key))=>Db::open_encrypted_mode(&path,target_mode,password,key)?,
        None=>Db::open_mode(&path,target_mode)?
    };
    if target.check()?!=count{return Err(Error::Corrupt("packed conversion integrity count"));}
    crate::compact::compare_cursors(source.cursor()?,target.cursor()?)?;
    let bytes=target.stats()?.physical_file_bytes;drop(target);
    crate::backup::publish(path,dest)?;
    Ok(crate::compact::CompactReport{records:count,source_bytes:stats.physical_file_bytes,destination_bytes:bytes})
}
// Per-record bounded codecs. Tail run (codec 1) handles repeats of any byte;
// LZ4 block (codec 2) handles general repeated sequences. Retain raw if neither
// saves space; compressed lengths always strictly smaller after metadata.
// A tiny bounded exact four-byte match probe before general LZ4.
// Collisions may hide potential matches (compression is optional), never alter
// decoded bytes. Saves general codec setup on incompressible binary records.
fn lz4_candidate(v:&[u8])->bool{
    let mut table=[0u32;64];let mut occupied=0u64;
    for bytes in v.chunks_exact(4){
        let x=u32::from_le_bytes(bytes.try_into().unwrap());
        // Mix both high and low bits before selecting the bucket. A single
        // multiply collapsed adjacent periodic words (e.g. 00..0f) into
        // identical buckets and repeatedly overwrote the useful matches.
        let mut hash=x^(x>>16);
        hash=hash.wrapping_mul(0x7feb352d);
        hash^=hash>>15;
        let idx=(hash&63) as usize;
        let bit=1u64<<idx;
        if occupied&bit!=0&&table[idx]==x{return true;}
        occupied|=bit;table[idx]=x;
    }
    false
}
pub(super) fn compress(v:&[u8])->Value{
    if v.len()<8||v.len()>512{return Value::Inline(v.to_vec());}
    let mut best:Option<(u8,Vec<u8>)>=None;
    let fill=v[v.len()-1];let end=v.iter().rposition(|&x|x!=fill).map_or(0,|i|i+1);
    if end+3<v.len(){let mut d=v[..end].to_vec();d.push(fill);best=Some((1,d));}
    // Skip expensive general codec if already extremely compact.
    if best.as_ref().is_none_or(|(_,d)|d.len()>8)&&lz4_candidate(v){
        let d=lz4_flex::block::compress(v);
        if d.len()+2<v.len()&&best.as_ref().is_none_or(|(_,b)|d.len()<b.len()){best=Some((2,d));}
    }
    match best{Some((codec,data))=>Value::Compressed{codec,raw_len:v.len() as u16,data},None=>Value::Inline(v.to_vec())}
}
pub(super) fn decompress(codec:u8,raw_len:u16,data:&[u8])->Result<Vec<u8>>{
    let len=raw_len as usize;
    if len>512||data.is_empty()||data.len()+2>=len{return Err(Error::Corrupt("compressed inline bounds"));}
    match codec{
        1=>{let (fill,prefix)=data.split_last().ok_or(Error::Corrupt("compressed tail"))?;if prefix.last()==Some(fill){return Err(Error::Corrupt("noncanonical tail run"));}let mut out=prefix.to_vec();out.resize(len,*fill);Ok(out)}
        2=>{let mut out=vec![0u8;len];let n=lz4_flex::block::decompress_into(data,&mut out).map_err(|_|Error::Corrupt("invalid LZ4 record"))?;if n!=len{return Err(Error::Corrupt("LZ4 length mismatch"));}Ok(out)}
        _=>Err(Error::Corrupt("unknown compression codec"))
    }
}
fn var_len(v:u64)->usize { ((64-v.leading_zeros()).max(1) as usize+6)/7 }
fn put_delta(b:&mut [u8],pos:&mut usize,mut v:u64){
    while v>=128 { b[*pos]=(v as u8&127)|128;*pos+=1;v>>=7;}
    b[*pos]=v as u8;*pos+=1;
}
fn take_delta(b:&[u8],pos:&mut usize)->Result<u64>{
    // Sequential and nearby keys are typically one byte. For a longer
    // unsigned LEB128 value the terminating group must be nonzero:
    // equivalent canonicality check without recomputing varint length.
    let c=*b.get(*pos).ok_or(Error::Corrupt("packed key truncation"))?;*pos+=1;
    if c<128{return Ok(u64::from(c));}
    let mut v=u64::from(c&127);
    for i in 1..10{
        let c=*b.get(*pos).ok_or(Error::Corrupt("packed key truncation"))?;*pos+=1;
        if i==9 && c>1{return Err(Error::Corrupt("packed key overflow"));}
        v|=u64::from(c&127)<<(i*7);
        if c&128==0{
            if c==0{return Err(Error::Corrupt("noncanonical packed key"));}
            return Ok(v)
        }
    }
    Err(Error::Corrupt("packed key overflow"))
}
pub(super) fn cost(previous:Option<u64>,key:u64,value:&Value)->usize {
    var_len(previous.map_or(0,|p|key-p))+2+match value{Value::Inline(v)=>v.len(),Value::Compressed{data,..}=>data.len()+2,_=>12}
}
pub(super) fn size(entries:&[Entry])->usize {
    let mut previous=None;let mut n=PAGE_HEADER;
    for e in entries{n+=cost(previous,e.key,&e.value);previous=Some(e.key);}
    n
}
#[cfg(test)]
pub(super) fn encode(entries:&[Entry],b:&mut [u8])->Result<()>{encode_mode(entries,b,false)}
pub(super) fn encode_mode(entries:&[Entry],b:&mut [u8],compressed:bool)->Result<()> {encode_with_limit(entries,b,compressed,512)}
fn relational_inline_limit(ps:usize)->usize{((ps-PAGE_HEADER)/2).saturating_sub(super::LEAF_SLOT)}
pub(super) fn encode_relational(entries:&[Entry],b:&mut [u8])->Result<()>{let limit=relational_inline_limit(b.len());encode_with_limit(entries,b,false,limit)}
fn encode_with_limit(entries:&[Entry],b:&mut [u8],compressed:bool,limit:usize)->Result<()> {
    if entries.windows(2).any(|e|e[0].key>=e[1].key)||size(entries)>b.len(){return Err(Error::Invalid("packed leaf ordering/size"));}
    b[4]=5;super::set32(b,8,entries.len() as u32);
    super::set64(b,16,entries.first().map_or(0,|e|e.key));
    let mut pos=PAGE_HEADER;let mut previous=None;
    for e in entries{
        put_delta(b,&mut pos,previous.map_or(0,|p|e.key-p));previous=Some(e.key);
        match &e.value{
            Value::Inline(data)=>{
                if data.len()>limit{return Err(Error::Invalid("packed inline limit"));}
                b[pos..pos+2].copy_from_slice(&(data.len() as u16).to_le_bytes());pos+=2;
                b[pos..pos+data.len()].copy_from_slice(data);pos+=data.len();
            }
            Value::Compressed{codec,raw_len,data}=>{
                if !compressed||!matches!(*codec,1|2)||data.is_empty()||*raw_len>512||data.len()+2>=*raw_len as usize{return Err(Error::Invalid("compressed inline mode/bounds"));}
                let tag=((*codec as u16)<<12)|data.len() as u16;
                b[pos..pos+2].copy_from_slice(&tag.to_le_bytes());pos+=2;
                b[pos..pos+2].copy_from_slice(&raw_len.to_le_bytes());pos+=2;
                b[pos..pos+data.len()].copy_from_slice(data);pos+=data.len();
            }
            Value::Overflow{first,len}=>{
                b[pos..pos+2].copy_from_slice(&u16::MAX.to_le_bytes());pos+=2;
                super::set64(b,pos,*first);super::set32(b,pos+8,*len);pos+=12;
            }
        }
    }
    super::set32(b,12,(pos-PAGE_HEADER) as u32);Ok(())
}
pub(super) fn decode_entries_mode(b:&[u8],id:u64,compressed:bool,emit:impl FnMut(super::PointEntry))->Result<()>{decode_with_limit(b,id,compressed,512,emit)}
pub(super) fn decode_rel_entries(b:&[u8],id:u64,emit:impl FnMut(super::PointEntry))->Result<()>{decode_with_limit(b,id,false,relational_inline_limit(b.len()),emit)}
fn decode_with_limit(b:&[u8],id:u64,compressed:bool,limit:usize,mut emit:impl FnMut(super::PointEntry))->Result<()>{
    let n=super::u32_at(b,8) as usize;let used=super::u32_at(b,12) as usize;
    let base=super::u64_at(b,16);
    if b[5..8]!=[0;3]||used>b.len()-PAGE_HEADER||n>used/3||(n==0&&(base!=0||used!=0))||
        b[PAGE_HEADER+used..].iter().any(|&x|x!=0){return Err(Error::Corrupt("packed leaf bounds/padding"));}
    let data=&b[..PAGE_HEADER+used];let mut pos=PAGE_HEADER;let mut key=base;
    for i in 0..n{
        let delta=take_delta(data,&mut pos)?;
        if (i==0)!=(delta==0){return Err(Error::Corrupt("packed leaf ordering"));}
        key=key.checked_add(delta).ok_or(Error::Corrupt("packed key addition"))?;
        let tag=data.get(pos..pos+2).ok_or(Error::Corrupt("packed value tag"))?;pos+=2;
        let len=u16::from_le_bytes(tag.try_into().unwrap());
        let e=if len==u16::MAX{
            let pointer_offset=pos;let d=data.get(pos..pos+12).ok_or(Error::Corrupt("packed overflow descriptor"))?;pos+=12;
            let first=super::u64_at(d,0);let len=super::u32_at(d,8);
            if first==0||first>=id||len as usize<=limit||len as usize>MAX_VALUE{return Err(Error::Corrupt("packed overflow bounds"));}
            super::PointEntry::overflow(key,pointer_offset,len)
        }else if compressed&&matches!(len>>12,1|2){
            let codec=(len>>12) as u8;let stored_len=len&0xfff;
            let raw=u16::from_le_bytes(data.get(pos..pos+2).ok_or(Error::Corrupt("compressed length"))?.try_into().unwrap());pos+=2;
            if stored_len==0||raw>512||usize::from(stored_len)+2>=usize::from(raw){return Err(Error::Corrupt("compressed inline descriptor"));}
            let offset=pos;let payload=data.get(pos..pos+stored_len as usize).ok_or(Error::Corrupt("compressed payload truncation"))?;pos+=stored_len as usize;
            if codec==1&&payload.len()>1&&payload[payload.len()-2]==payload[payload.len()-1]{return Err(Error::Corrupt("noncanonical compressed tail"));}
            super::PointEntry::compressed(key,offset,u32::from(raw),stored_len,codec)
        }else{
            if len as usize>limit{return Err(Error::Corrupt("packed inline limit"));}
            data.get(pos..pos+len as usize).ok_or(Error::Corrupt("packed value truncation"))?;
            let offset=pos;pos+=len as usize;
            super::PointEntry::inline(key,offset,u32::from(len))
        };
        emit(e);
    }
    if pos!=data.len(){return Err(Error::Corrupt("packed trailing data"));}
    Ok(())
}
#[cfg(test)]
pub(super) fn decode(b:&[u8],id:u64)->Result<Page>{decode_mode(b,id,false)}
pub(super) fn decode_mode(b:&[u8],id:u64,compressed:bool)->Result<Page>{
    let n=super::u32_at(b,8) as usize;if n>(b.len()-PAGE_HEADER)/3{return Err(Error::Corrupt("packed leaf count"));}
    let mut entries=Vec::with_capacity(n);decode_entries_mode(b,id,compressed,|e|entries.push(Entry{key:e.key,value:super::descriptor_value(b,e)}))?;Ok(Page::Leaf(entries))
}

pub(super) fn decode_relational(b:&[u8],id:u64)->Result<Page>{
    let n=super::u32_at(b,8) as usize;if n>(b.len()-PAGE_HEADER)/3{return Err(Error::Corrupt("packed leaf count"));}
    let mut entries=Vec::with_capacity(n);decode_rel_entries(b,id,|e|entries.push(Entry{key:e.key,value:super::descriptor_value(b,e)}))?;Ok(Page::Leaf(entries))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_malformed_packed_data(){
        let mut page=vec![0u8;4096];
        let es=[Entry{key:0,value:Value::Inline(vec![1,2])},Entry{key:u64::MAX,value:Value::Inline(vec![])}];
        encode(&es,&mut page).unwrap();assert!(decode(&page,5).is_ok());
        let mut bad=page.clone();bad[PAGE_HEADER]=128;assert!(decode(&bad,5).is_err());
        let mut bad=page.clone();bad[4095]=1;assert!(decode(&bad,5).is_err());
        let mut bad=page.clone();super::super::set32(&mut bad,8,u32::MAX);assert!(decode(&bad,5).is_err());
        let mut bad=page.clone();super::super::set64(&mut bad,16,1);assert!(decode(&bad,5).is_err());
        let mut bad=page.clone();super::super::set32(&mut bad,12,2);assert!(decode(&bad,5).is_err());
    }
}
#[cfg(test)]
mod point_validation {
    use super::*;
    #[test]
    fn point_and_scan_validate_identically(){
        let e=vec![Entry{key:5,value:Value::Inline(vec![1,2,3])},Entry{key:7,value:Value::Overflow{first:1,len:1024}}];
        for version in [super::super::VERSION,COMPACT_RAW_VERSION]{
            let good=super::super::encode_page_for_mode(&Page::Leaf(e.clone()),4096,version).unwrap();
            assert!(super::super::decode_page_for_mode(&good,2,version).is_ok());
            assert!(super::super::decode_point_page(good.clone(),2,version).is_ok());
            let mut malformed=good;super::super::set32(&mut malformed,8,u32::MAX);
            let checksum=super::super::crc(&malformed[4..]);super::super::set32(&mut malformed,0,checksum);
            assert!(super::super::decode_page_for_mode(&malformed,2,version).is_err());
            assert!(super::super::decode_point_page(malformed,2,version).is_err());
        }
    }
}
#[cfg(test)]
mod compression_tests{
    use super::*;
    #[test]
    fn codecs_round_trip_and_refuse_bad_lengths(){
        let samples=[vec![7;512],b"repeated phrase: abc def ghi ".repeat(15),(0..128).map(|k|(k*177%251)as u8).collect()];
        for sample in samples{
            match compress(&sample){
                Value::Inline(v)=>assert_eq!(v,sample),
                Value::Compressed{codec,raw_len,data}=>assert_eq!(decompress(codec,raw_len,&data).unwrap(),sample),
                _=>panic!("unexpected overflow")
            }
        }
        assert!(decompress(2,512,b"bad").is_err());assert!(decompress(1,2,b"a").is_err());
        assert!(decompress(1,600,b"a").is_err());assert!(decompress(9,64,b"a").is_err());
    }
}

#[cfg(test)]
mod compression_regression {
    use super::*;

    #[test]
    fn deterministic_lossless_corpus_and_corrupt_descriptors() {
        let mut seed = 0x9e3779b97f4a7c15u64;
        let mut codec_seen = [false; 3];
        for len in 0..=512 {
            for style in 0..4 {
                let mut v = vec![0u8; len];
                for (i, b) in v.iter_mut().enumerate() {
                    seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17;
                    *b = match style {
                        0 => seed as u8,
                        1 => (i % 16) as u8,
                        2 if i >= len / 3 => 27,
                        2 => seed as u8,
                        _ => 0,
                    };
                }
                match compress(&v) {
                    Value::Inline(data) => { codec_seen[0] = true; assert_eq!(data, v); }
                    Value::Compressed { codec, raw_len, data } => {
                        codec_seen[usize::from(codec)] = true;
                        assert_eq!(usize::from(raw_len), len);
                        assert!(data.len() + 2 < len);
                        assert_eq!(decompress(codec, raw_len, &data).unwrap(), v);
                    }
                    _ => unreachable!(),
                }
            }
        }
        assert_eq!(codec_seen, [true, true, true]);
        let entry = Entry { key: 42, value: compress(&[7u8; 512]) };
        let good = super::super::encode_page_for_mode(&Page::Leaf(vec![entry]), 4096, COMPRESSED_RAW_VERSION).unwrap();
        for (offset, value) in [
            (PAGE_HEADER + 2, 0xf0), // unknown codec tag
            (PAGE_HEADER + 4, 0xff), // invalid decoded length
        ] {
            let mut malformed = good.clone();
            malformed[offset] = value;
            let checksum = super::super::crc(&malformed[4..]);
            super::super::set32(&mut malformed, 0, checksum);
            assert!(super::super::decode_point_page(malformed.clone(), 2, COMPRESSED_RAW_VERSION).is_err());
            assert!(super::super::decode_page_for_mode(&malformed, 2, COMPRESSED_RAW_VERSION).is_err());
        }
    }
}
