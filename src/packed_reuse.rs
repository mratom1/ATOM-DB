//! Optional generation-aware reuse for exclusive packed/compressed raw handles.
//! No on-disk format change. Two authenticated/validated roots are protected.
//! This does not support shared snapshot or journal/PITR/distributed formats.
use std::{collections::BTreeSet,io::SeekFrom};
use crate::{Db,Error,Meta,Page,Result,Value,HEADER_SLOT,MAX_DEPTH,
    COMPACT_RAW_VERSION,COMPRESSED_RAW_VERSION,decode_header};

#[derive(Clone,Copy,Debug)]
pub struct ReusePolicy {
    /// Combined memory budget for the two temporary reachability bitmaps.
    pub bitmap_bytes:usize,
    /// Maximum reusable page IDs retained in the ordered in-memory pool.
    pub free_page_limit:usize,
    /// Minimum growth before rebuilding; larger files use at least five percent.
    pub refresh_growth_pages:u64,
}
impl Default for ReusePolicy{
    fn default()->Self{Self{bitmap_bytes:8*1024*1024,free_page_limit:32768,refresh_growth_pages:1024}}
}
impl ReusePolicy{
    fn validate(self)->Result<Self>{
        if self.bitmap_bytes<2||self.bitmap_bytes>64*1024*1024||
            self.free_page_limit==0||self.free_page_limit>262144||self.refresh_growth_pages==0{
            return Err(Error::Invalid("packed reuse policy bounds"));
        }
        Ok(self)
    }
}
#[derive(Clone,Copy,Debug,Default)]
pub struct ReuseStats{
    /// Currently eligible free page IDs retained in the pool.
    pub available:u64,
    /// Physical reuse allocations attempted, including a later rolled-back transaction.
    pub reused_allocations:u64,
    pub refreshes:u64,
    /// Retired pages made eligible after a subsequent durable superblock commit.
    pub promoted_after_commit:u64,
    /// Reclamation scan was skipped because the full bitmap exceeds its budget.
    pub bitmap_limited:bool,
}
pub(crate) struct ReusePool{
    policy:ReusePolicy,
    free:BTreeSet<u64>,
    quarantine:BTreeSet<u64>,
    next_refresh:u64,
    stats:ReuseStats,
}
impl ReusePool{
    fn new(policy:ReusePolicy)->Self{Self{policy,free:BTreeSet::new(),quarantine:BTreeSet::new(),next_refresh:0,stats:ReuseStats::default()}}
    pub(crate) fn stats(&self)->ReuseStats{ReuseStats{available:self.free.len() as u64,..self.stats}}
    pub(crate) fn take_after(&mut self,minimum:u64)->Option<u64>{
        let from=minimum.checked_add(1)?;
        let id=*self.free.range(from..).next()?;
        self.free.remove(&id);
        self.stats.reused_allocations=self.stats.reused_allocations.saturating_add(1);
        Some(id)
    }
    pub(crate) fn retirement_limit(&self)->usize{self.policy.free_page_limit}
    /// Called only after the alternate header is durably synced. The pages
    /// retired by the previous successful commit can no longer be referenced
    /// by either superblock. Never release pages from a failed transaction.
    pub(crate) fn committed(&mut self,retired:BTreeSet<u64>){
        for id in std::mem::take(&mut self.quarantine){
            if !retired.contains(&id)&&self.free.len()<self.policy.free_page_limit{
                if self.free.insert(id){self.stats.promoted_after_commit=self.stats.promoted_after_commit.saturating_add(1);}
            }
        }
        // A refresh must never have put quarantined pages in the pool even if
        // they were already unreachable intermediate writes.
        for id in &retired{self.free.remove(id);}
        self.quarantine=retired;
    }
    fn refresh(&mut self,db:&mut Db)->Result<()>{
        self.free.clear();
        self.stats.refreshes=self.stats.refreshes.saturating_add(1);
        self.next_refresh=db.m.pages.saturating_add(self.policy.refresh_growth_pages.max(db.m.pages/20));
        self.stats.bitmap_limited=false;
        let n=db.m.pages.checked_div(8).and_then(|x|x.checked_add(1))
            .and_then(|x|usize::try_from(x).ok());
        let Some(n)=n.filter(|n|n.checked_mul(2).is_some_and(|b|b<=self.policy.bitmap_bytes)) else {
            self.stats.bitmap_limited=true;return Ok(())
        };
        let headers=read_two_headers(db)?;
        let mut a=vec![0u8;n];let mut b=vec![0u8;n];
        mark_generation(db,headers[0],&mut a)?;
        mark_generation(db,headers[1],&mut b)?;
        for id in 1..=db.m.pages{
            let (i,mask)=bit(id)?;
            if (a[i]|b[i])&mask==0&&!self.quarantine.contains(&id){
                self.free.insert(id);
                if self.free.len()>=self.policy.free_page_limit{break;}
            }
        }
        Ok(())
    }
}
fn read_two_headers(db:&mut Db)->Result<[Meta;2]>{
    if db.header_degraded{return Err(Error::Corrupt("reuse requires both headers"));}
    let mut b=vec![0u8;HEADER_SLOT as usize];let mut h=[db.m;2];
    for slot in 0..2u64{
        db.file.seek(SeekFrom::Start(slot*HEADER_SLOT))?;db.file.read_exact(&mut b)?;
        let meta=decode_header(&b)?;
        if (meta.generation!=0&&meta.generation%2!=slot)||meta.version!=db.m.version||
          meta.ps!=db.m.ps||meta.pages>db.m.pages{return Err(Error::Corrupt("reuse header disagreement"));}
        h[slot as usize]=meta;
    }
    if h[0].generation>h[1].generation{h.swap(0,1);}
    if h[1]!=db.m||
      !(h[0].generation==0&&h[1].generation==0)&&h[0].generation.checked_add(1)!=Some(h[1].generation){
        return Err(Error::Corrupt("reuse generation disagreement"));
    }
    Ok(h)
}
fn bit(id:u64)->Result<(usize,u8)>{
    Ok((usize::try_from(id/8).map_err(|_|Error::Corrupt("reuse bitmap index"))?,1u8<<(id%8)))
}
fn mark(id:u64,limit:u64,bits:&mut[u8])->Result<()>{
    if id==0||id>limit{return Err(Error::Corrupt("reuse reachable page bounds"));}
    let (i,m)=bit(id)?;let n=bits.get_mut(i).ok_or(Error::Corrupt("reuse bitmap bounds"))?;
    if *n&m!=0{return Err(Error::Corrupt("reuse duplicate/shared page within generation"));}
    *n|=m;Ok(())
}
fn mark_generation(db:&mut Db,meta:Meta,bits:&mut[u8])->Result<()>{
    let count=if meta.root==0{0}else{mark_tree(db,meta,meta.root,0,None,None,bits)?.0};
    if count!=meta.count{return Err(Error::Corrupt("reuse snapshot count mismatch"));}
    Ok(())
}
fn mark_tree(db:&mut Db,meta:Meta,id:u64,depth:usize,lo:Option<u64>,hi:Option<u64>,bits:&mut[u8])->Result<(u64,usize)>{
    if depth>=MAX_DEPTH{return Err(Error::Corrupt("reuse tree depth"));}
    mark(id,meta.pages,bits)?;
    let in_range=|k:u64|lo.is_none_or(|l|k>=l)&&hi.is_none_or(|h|k<h);
    match db.read_page(id,meta.pages)?{
        Page::Leaf(entries)=>{
            for e in &entries{
                if !in_range(e.key){return Err(Error::Corrupt("reuse leaf fence"));}
                match &e.value{
                    Value::Inline(_)=>{},
                    Value::Compressed{codec,raw_len,data}=>{crate::packed_raw::decompress(*codec,*raw_len,data)?;},
                    Value::Overflow{first,len}=>{
                        let mut next=*first;let mut remaining=*len as usize;
                        while next!=0{
                            mark(next,meta.pages,bits)?;
                            match db.read_page(next,meta.pages)?{
                                Page::Blob{next:n,data}=>{
                                    remaining=remaining.checked_sub(data.len()).ok_or(Error::Corrupt("reuse blob length"))?;
                                    next=n;
                                },
                                _=>return Err(Error::Corrupt("reuse non-blob overflow")),
                            }
                        }
                        if remaining!=0{return Err(Error::Corrupt("reuse blob truncation"));}
                    }
                }
            }
            Ok((entries.len() as u64,depth))
        },
        Page::Inner{first,slots}=>{
            for (k,_) in &slots{if !in_range(*k)||lo==Some(*k){return Err(Error::Corrupt("reuse separator fence"));}}
            let (mut count,leaf_depth)=mark_tree(db,meta,first,depth+1,lo,slots.first().map(|x|x.0).or(hi),bits)?;
            for (i,(k,child)) in slots.iter().enumerate(){
                let (n,d)=mark_tree(db,meta,*child,depth+1,Some(*k),slots.get(i+1).map(|x|x.0).or(hi),bits)?;
                if d!=leaf_depth{return Err(Error::Corrupt("reuse unbalanced tree"));}
                count=count.checked_add(n).ok_or(Error::Corrupt("reuse row count overflow"))?;
            }
            Ok((count,leaf_depth))
        },
        _=>Err(Error::Corrupt("reuse unexpected index page")),
    }
}
/// Preserve the native physical-ID direction invariant (all references lower).
pub(crate) fn max_reference(page:&Page)->u64{
    match page{
        Page::Inner{first,slots}=>slots.iter().fold(*first,|m,(_,id)|m.max(*id)),
        Page::Leaf(entries)=>entries.iter().fold(0,|m,e|match &e.value{Value::Overflow{first,..}=>m.max(*first),_=>m}),
        Page::Blob{next,..}=>*next,
        Page::DenseLeaf{..}=>0,
    }
}
impl Db{
    pub(crate) fn configure_packed_reuse(&mut self,policy:ReusePolicy)->Result<()>{
        self.usable()?;
        if !matches!(self.m.version,COMPACT_RAW_VERSION|COMPRESSED_RAW_VERSION){
            return Err(Error::Invalid("reuse requires an exclusive packed raw handle"));
        }
        if self.header_degraded{return Err(Error::Corrupt("reuse requires both headers"));}
        #[cfg(unix)]
        if self.pitr.is_some(){return Err(Error::Invalid("reuse cannot coexist with PITR"));}
        let mut pool=ReusePool::new(policy.validate()?);
        if let Err(e)=pool.refresh(self){self.reuse=None;self.poisoned=true;return Err(e);}
        self.cache.clear();self.reuse=Some(pool);Ok(())
    }
    pub(crate) fn maybe_refresh_packed_reuse(&mut self)->Result<()>{
        if let Some(mut pool)=self.reuse.take(){
            if self.m.pages>=pool.next_refresh{
                if let Err(e)=pool.refresh(self){self.poisoned=true;return Err(e);}
            }
            // Committed readers may have cached now-obsolete physical IDs.
            // Transaction point reads bypass the cache whenever reuse is enabled.
            self.cache.clear();self.reuse=Some(pool);
        }
        Ok(())
    }
}
