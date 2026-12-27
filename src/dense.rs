//! Opt-in extremely compact immutable fixed-width contiguous raw snapshots.
//! Uses the independent native B+ tree and durable encrypted pages, with
//! direct arithmetic point lookup inside each packed leaf. Ordinary v1/v2
//! raw and relational modes are unchanged; arbitrary CRUD/SQL is not offered
//! by this specialized read-optimized mode.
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
    pub fn configure_cache(&mut self,bytes:usize)->Result<()>{
        self.db.configure_buffers(bytes,self.db.m.ps as usize)
    }
}
