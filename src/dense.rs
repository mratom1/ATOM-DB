//! Opt-in extremely compact fixed-width contiguous raw records.
//! Uses the independent native B+ tree and durable encrypted pages, with
//! direct arithmetic point lookup inside each packed leaf. Ordinary v1/v2
//! raw and relational modes are unchanged; existing fixed-width values may be atomically overwritten; arbitrary insert,
//! delete, variable-width CRUD and SQL are not offered by this mode.
use crate::{Db,Result,DENSE_VERSION};
use std::path::Path;
pub struct DenseDb{db:Db}
impl DenseDb{
    pub fn build_encrypted<V:AsRef<[u8]>>(
        path:impl AsRef<Path>,page_size:u32,width:u32,password:&[u8],key:Option<&[u8;32]>,
        rows:impl IntoIterator<Item=Result<(u64,V)>>
    )->Result<Self>{
        if !(1..=512).contains(&width){return Err(crate::Error::Invalid("dense width must be 1..512"));}
        let path=path.as_ref();
        let mut db=Db::create_encrypted_mode(path,page_size,DENSE_VERSION,password,key)?;
        let mut tx=db.transaction()?;tx.bulk_load_dense(width,rows)?;tx.commit()?;
        #[cfg(unix)]
        std::fs::File::open(crate::backup::parent_of(path))?.sync_all()?;
        Ok(Self{db})
    }
    pub fn open_encrypted(path:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        Ok(Self{db:Db::open_encrypted_mode(path,DENSE_VERSION,password,key)?})
    }
    pub fn get(&mut self,key:u64)->Result<Option<Vec<u8>>>{self.db.get(key)}
    pub fn scan(&mut self,lo:u64,hi:u64,visitor:impl FnMut(u64,&[u8])->Result<bool>)->Result<()>{
        self.db.scan(lo,hi,visitor)
    }
    pub fn verify_each(&mut self,visitor:impl FnMut(u64,&[u8])->Result<()>)->Result<u64>{
        let mut visitor=visitor;
        let mut previous:Option<(u64,usize)>=None;
        self.db.verify_each(|k,v|{
            if previous.is_some_and(|(p,w)|p.checked_add(1)!=Some(k)||w!=v.len()){return Err(crate::Error::Corrupt("dense snapshot discontinuity"));}
            previous=Some((k,v.len()));visitor(k,v)
        })
    }
    pub fn check(&mut self)->Result<u64>{self.verify_each(|_,_|Ok(()))}
    pub fn stats(&self)->Result<crate::Stats>{self.db.stats()}
    /// Atomically overwrite only existing IDs using exactly the original
    /// record width. Missing keys, invalid values or iterator errors abort
    /// the entire batch; repeated keys have last-value-wins semantics.
    pub fn overwrite_many<V:AsRef<[u8]>>(&mut self,rows:impl IntoIterator<Item=Result<(u64,V)>>)->Result<u64>{
        let mut tx=self.db.transaction()?;let mut n=0u64;
        for row in rows{let(k,v)=row?;tx.overwrite_dense(k,v.as_ref())?;
            n=n.checked_add(1).ok_or(crate::Error::Invalid("dense overwrite count overflow"))?;}
        tx.commit()?;Ok(n)
    }
    pub fn configure_buffers(&mut self,read:usize,dirty:usize)->Result<()>{self.db.configure_buffers(read,dirty)}
    pub fn configure_cache(&mut self,bytes:usize)->Result<()>{
        self.db.configure_buffers(bytes,self.db.m.ps as usize)
    }
}

/// Actual fixed-width file import. Reads each input record, builds a private
/// staged native encrypted file, then closes/reopens and compares each value
/// against the same source. Publication is a same-filesystem no-clobber hard
/// link only after exact validation. Source must be stable while importing.
pub fn import_fixed_file(
    source:impl AsRef<Path>,dest:impl AsRef<Path>,page_size:u32,width:u32,start_id:u64,
    password:&[u8],key:Option<&[u8;32]>
)->Result<crate::Stats>{
    use std::{fs::{self,File},io::{BufReader,Read,Seek,SeekFrom}};
    use zeroize::Zeroizing;
    let bad=crate::Error::Invalid;
    if !(1..=512).contains(&width){return Err(bad("fixed record width must be 1..512"));}
    let source=source.as_ref();let dest=dest.as_ref();
    match fs::symlink_metadata(dest){Ok(_)=>return Err(crate::Error::Exists),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>(),Err(e)=>return Err(e.into())}
    let file=File::open(source)?;let meta=file.metadata()?;
    if !meta.is_file()||meta.len()%width as u64!=0{return Err(bad("input must be a regular file with exact fixed-width records"));}
    let count=meta.len()/width as u64;
    if count>0&&start_id.checked_add(count-1).is_none(){return Err(bad("fixed record key overflow"));}
    let mut reader=BufReader::with_capacity(256*1024,file);
    let parent=crate::backup::parent_of(dest);let stage=tempfile::tempdir_in(parent)?;let out=stage.path().join("dense.atomdb");
    struct Fixed{bytes:Zeroizing<[u8;512]>,len:usize}
    impl AsRef<[u8]> for Fixed{fn as_ref(&self)->&[u8]{&self.bytes[..self.len]}}
    let width=width as usize;
    let rows=(0..count).map(|i|->Result<(u64,Fixed)>{
        let mut value=Fixed{bytes:Zeroizing::new([0;512]),len:width};reader.read_exact(&mut value.bytes[..width])?;
        Ok((start_id+i,value))
    });
    let db=DenseDb::build_encrypted(&out,page_size,width as u32,password,key,rows)?;
    let mut extra=Zeroizing::new([0;1]);if reader.read(&mut *extra)?!=0{return Err(bad("fixed input grew while reading"));}
    drop(db);reader.seek(SeekFrom::Start(0))?;
    let mut db=DenseDb::open_encrypted(&out,password,key)?;
    let mut n=0;let mut expected=Zeroizing::new([0;512]);
    let actual=db.verify_each(|k,v|{
        if n>=count||k!=start_id+n||v.len()!=width{return Err(crate::Error::Corrupt("fixed input native verification order/size"));}
        reader.read_exact(&mut expected[..width])?;
        if v!=&expected[..width]{return Err(crate::Error::Corrupt("fixed input native value differs"));}
        n+=1;Ok(())
    })?;
    if n!=count||actual!=count||reader.read(&mut *extra)?!=0{return Err(crate::Error::Corrupt("fixed input verification count"));}
    let stats=db.stats()?;drop(db);
    match fs::hard_link(&out,dest){
        Ok(())=>(),Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>return Err(crate::Error::Exists),Err(e)=>return Err(e.into())
    }
    #[cfg(unix)]File::open(parent)?.sync_all()?;
    stage.close()?;Ok(stats)
}
