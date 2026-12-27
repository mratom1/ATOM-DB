//! Opt-in native compact raw B+tree (mode 5). Existing formats remain unchanged.
use super::{Db, Entry, Error, Page, Result, Stats, Tx, Value, COMPACT_RAW_VERSION, MAX_VALUE, PAGE_HEADER};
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
    pub fn transaction(&mut self)->Result<Tx<'_>> { self.db.transaction() }
    pub fn get(&mut self,key:u64)->Result<Option<Vec<u8>>> { self.db.get(key) }
    pub fn scan(&mut self,lo:u64,hi:u64,visitor:impl FnMut(u64,&[u8])->Result<bool>)->Result<()> { self.db.scan(lo,hi,visitor) }
    pub fn verify_each(&mut self,visitor:impl FnMut(u64,&[u8])->Result<()>)->Result<u64> { self.db.verify_each(visitor) }
    pub fn check(&mut self)->Result<u64> { self.verify_each(|_,_|Ok(())) }
    pub fn stats(&self)->Result<Stats>{self.db.stats()}
    pub fn configure_buffers(&mut self,read_bytes:usize,dirty_bytes:usize)->Result<()> { self.db.configure_buffers(read_bytes,dirty_bytes) }
}
/// Non-destructive conversion: preserve all logical records and encryption state.
/// Staging is created in the destination directory and published only after exact reopen.
pub fn copy_to_compact(source:&mut Db,dest:impl AsRef<Path>,credentials:Option<(&[u8],Option<&[u8;32]>)>)->Result<crate::compact::CompactReport>{
    let dest=dest.as_ref();let stats=source.stats()?;
    if stats.format_version!=super::VERSION||stats.header_degraded||stats.encrypted!=credentials.is_some(){
        return Err(Error::Invalid("healthy native raw source required; encrypted source requires encrypted destination"));
    }
    if credentials.is_some_and(|(p,_)|p.is_empty()||p.len()>1024){return Err(Error::Invalid("invalid destination credential"));}
    crate::backup::require_new(dest)?;crate::journal::ensure_no_association(dest)?;crate::journal::ensure_no_pending(dest)?;
    let count=source.check()?;
    let (file,path)=tempfile::NamedTempFile::new_in(crate::backup::parent_of(dest))?.into_parts();
    let backing=match credentials{
        Some((password,key))=>crate::encrypted_file::Backing::init_encrypted(file,COMPACT_RAW_VERSION,stats.page_size,password,key)?,
        None=>{super::lock_file(&file)?;crate::encrypted_file::Backing::Plain(file)}
    };
    let mut target=Db::create_on(backing,stats.page_size,COMPACT_RAW_VERSION)?;
    let mut tx=target.transaction()?;let n=tx.bulk_load_sorted(source.cursor()?)?;
    if n!=count{return Err(Error::Corrupt("packed conversion count"));}
    tx.commit()?;drop(target);
    let mut target=match credentials{
        Some((password,key))=>Db::open_encrypted_mode(&path,COMPACT_RAW_VERSION,password,key)?,
        None=>Db::open_mode(&path,COMPACT_RAW_VERSION)?
    };
    if target.check()?!=count{return Err(Error::Corrupt("packed conversion integrity count"));}
    crate::compact::compare_cursors(source.cursor()?,target.cursor()?)?;
    let bytes=target.stats()?.physical_file_bytes;drop(target);
    crate::backup::publish(path,dest)?;
    Ok(crate::compact::CompactReport{records:count,source_bytes:stats.physical_file_bytes,destination_bytes:bytes})
}
fn var_len(mut v:u64)->usize {let mut n=1;while v>=128{v>>=7;n+=1;} n}
fn put_delta(b:&mut [u8],pos:&mut usize,mut v:u64){
    while v>=128 { b[*pos]=(v as u8&127)|128;*pos+=1;v>>=7;}
    b[*pos]=v as u8;*pos+=1;
}
fn take_delta(b:&[u8],pos:&mut usize)->Result<u64>{
    let start=*pos;let mut v=0u64;
    for i in 0..10{
        let c=*b.get(*pos).ok_or(Error::Corrupt("packed key truncation"))?;*pos+=1;
        if i==9 && c>1{return Err(Error::Corrupt("packed key overflow"));}
        v|=u64::from(c&127)<<(i*7);
        if c&128==0{
            if var_len(v)!=*pos-start{return Err(Error::Corrupt("noncanonical packed key"));}
            return Ok(v)
        }
    }
    Err(Error::Corrupt("packed key overflow"))
}
pub(super) fn cost(previous:Option<u64>,key:u64,value:&Value)->usize {
    var_len(previous.map_or(0,|p|key-p))+2+match value{Value::Inline(v)=>v.len(),_=>12}
}
pub(super) fn size(entries:&[Entry])->usize {
    let mut previous=None;let mut n=PAGE_HEADER;
    for e in entries{n+=cost(previous,e.key,&e.value);previous=Some(e.key);}
    n
}
pub(super) fn encode(entries:&[Entry],b:&mut [u8])->Result<()> {
    if entries.windows(2).any(|e|e[0].key>=e[1].key)||size(entries)>b.len(){return Err(Error::Invalid("packed leaf ordering/size"));}
    b[4]=5;super::set32(b,8,entries.len() as u32);
    super::set64(b,16,entries.first().map_or(0,|e|e.key));
    let mut pos=PAGE_HEADER;let mut previous=None;
    for e in entries{
        put_delta(b,&mut pos,previous.map_or(0,|p|e.key-p));previous=Some(e.key);
        match &e.value{
            Value::Inline(data)=>{
                if data.len()>512{return Err(Error::Invalid("packed inline limit"));}
                b[pos..pos+2].copy_from_slice(&(data.len() as u16).to_le_bytes());pos+=2;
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
pub(super) fn decode_entries(b:&[u8],id:u64,mut emit:impl FnMut(super::PointEntry))->Result<()>{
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
            let d=data.get(pos..pos+12).ok_or(Error::Corrupt("packed overflow descriptor"))?;pos+=12;
            let first=super::u64_at(d,0);let len=super::u32_at(d,8);
            if first==0||first>=id||len<=512||len as usize>MAX_VALUE{return Err(Error::Corrupt("packed overflow bounds"));}
            super::PointEntry{key,offset:0,len,first}
        }else{
            if len>512{return Err(Error::Corrupt("packed inline limit"));}
            data.get(pos..pos+len as usize).ok_or(Error::Corrupt("packed value truncation"))?;
            let offset=pos;pos+=len as usize;
            super::PointEntry{key,offset,len:u32::from(len),first:0}
        };
        emit(e);
    }
    if pos!=data.len(){return Err(Error::Corrupt("packed trailing data"));}
    Ok(())
}
pub(super) fn decode(b:&[u8],id:u64)->Result<Page>{
    let n=super::u32_at(b,8) as usize;if n>(b.len()-PAGE_HEADER)/3{return Err(Error::Corrupt("packed leaf count"));}
    let mut entries=Vec::with_capacity(n);decode_entries(b,id,|e|entries.push(Entry{key:e.key,value:super::descriptor_value(b,e)}))?;Ok(Page::Leaf(entries))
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
