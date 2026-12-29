//! Optional generation-aware reuse for ordinary raw and relational handles.
//! No on-disk format change. Both durable roots and registered shared
//! relational snapshot roots are protected. Journal/PITR/distributed and
//! managed key-rotation handles are excluded.
use std::{collections::{BTreeMap,BTreeSet},io::SeekFrom,sync::{Arc,Mutex}};
use crate::{Db,Error,Meta,Page,Result,Value,HEADER_SLOT,MAX_DEPTH,
    COMPACT_RAW_VERSION,COMPRESSED_RAW_VERSION,is_rel_version,decode_header};
use crate::relational::{self,IndexInfo};

#[derive(Clone,Copy,Debug)]
pub struct ReusePolicy {
    /// Combined memory budget for the temporary reachability bitmaps and optional cached pin union.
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
/// Shared relational snapshots register the exact captured Meta while the
/// owner lock is held. Clones share one lease; dropping the last clone only
/// takes this registry lock (never the database owner lock).
const MAX_MARKED_SNAPSHOT_GENERATIONS:usize=64;
#[derive(Default)]
struct PinsInner{generations:BTreeMap<u64,(Meta,usize)>,release_revision:u64,invalid:bool}
#[derive(Default)]
pub(crate) struct SnapshotPins{inner:Mutex<PinsInner>}
pub(crate) struct SnapshotPin{pins:Arc<SnapshotPins>,generation:u64}
impl SnapshotPins{
    pub(crate) fn pin(self:&Arc<Self>,m:Meta)->Result<Arc<SnapshotPin>>{
        let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;
        if inner.invalid{return Err(Error::Corrupt("snapshot pin registry invalid"));}
        let entry=inner.generations.entry(m.generation).or_insert((m,0));
        if entry.0!=m{return Err(Error::Corrupt("shared pinned generation differs"));}
        entry.1=entry.1.checked_add(1).ok_or(Error::Invalid("snapshot lease count overflow"))?;
        Ok(Arc::new(SnapshotPin{pins:self.clone(),generation:m.generation}))
    }
    fn capture(&self)->Result<(Option<Vec<Meta>>,u64)>{
        let inner=self.inner.lock().map_err(|_|Error::Poisoned)?;
        if inner.invalid{return Err(Error::Corrupt("snapshot pin registry invalid"));}
        // Never allocate a bitmap for every pinned generation. Excessive
        // active roots conservatively disable a new free-list census.
        let roots=if inner.generations.len()>MAX_MARKED_SNAPSHOT_GENERATIONS{None}
            else{Some(inner.generations.values().map(|(m,_)|*m).collect())};
        Ok((roots,inner.release_revision))
    }
    fn revision(&self)->Result<u64>{let inner=self.inner.lock().map_err(|_|Error::Poisoned)?;if inner.invalid{return Err(Error::Corrupt("snapshot pin registry invalid"));}Ok(inner.release_revision)}
    pub(crate) fn count(&self)->Result<usize>{Ok(self.inner.lock().map_err(|_|Error::Poisoned)?.generations.len())}
}
impl Drop for SnapshotPin{
    fn drop(&mut self){
        let Ok(mut inner)=self.pins.inner.lock()else{return;};
        let Some(entry)=inner.generations.get_mut(&self.generation)else{inner.invalid=true;return;};
        if entry.1==0{inner.invalid=true;return;}
        if entry.1==1{inner.generations.remove(&self.generation);inner.release_revision=inner.release_revision.saturating_add(1);}
        else{entry.1-=1;}
    }
}
pub(crate) struct ReusePool{
    policy:ReusePolicy,
    relational:bool,
    free:BTreeSet<u64>,
    quarantine:BTreeSet<u64>,
    next_refresh:u64,
    stats:ReuseStats,
    pins:Option<Arc<SnapshotPins>>,
    last_release:u64,
    cached_pin_roots:Vec<Meta>,
    cached_pin_bits:Vec<u8>,
    last_scan_pages:u64,
    last_scan_reused:u64,
    refresh_backoff:u64,
}
impl ReusePool{
    fn new(policy:ReusePolicy,relational:bool)->Self{Self{policy,relational,free:BTreeSet::new(),quarantine:BTreeSet::new(),next_refresh:0,stats:ReuseStats::default(),pins:None,last_release:0,cached_pin_roots:Vec::new(),cached_pin_bits:Vec::new(),last_scan_pages:0,last_scan_reused:0,refresh_backoff:1}}
    pub(crate) fn stats(&self)->ReuseStats{ReuseStats{available:self.free.len() as u64,..self.stats}}
    pub(crate) fn has_after(&self,minimum:u64)->bool{
        minimum.checked_add(1).is_some_and(|from|self.free.range(from..).next().is_some())
    }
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
        if self.relational{return;}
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
        // Shared relational mixed runs can recycle their own private pages,
        // making frequent full-root censuses almost useless. Adapt the next
        // scan interval to actual reclaimed vs newly allocated frames. This
        // only delays discovery of free pages, never expands eligibility.
        if self.pins.is_some()&&self.stats.refreshes>0{
            let growth=db.m.pages.saturating_sub(self.last_scan_pages);
            let reused=self.stats.reused_allocations.saturating_sub(self.last_scan_reused);
            if growth>0&&reused.saturating_mul(4)<growth{
                self.refresh_backoff=self.refresh_backoff.saturating_mul(2).min(16);
            }else{self.refresh_backoff=1;}
        }
        self.last_scan_pages=db.m.pages;
        self.last_scan_reused=self.stats.reused_allocations;
        self.stats.refreshes=self.stats.refreshes.saturating_add(1);
        self.next_refresh=db.m.pages.saturating_add(self.policy.refresh_growth_pages.max(db.m.pages/20).saturating_mul(self.refresh_backoff));
        self.stats.bitmap_limited=false;
        let pinned=if let Some(pins)=&self.pins{
            let (roots,revision)=pins.capture()?;
            if revision!=self.last_release{
                self.refresh_backoff=1;
                self.next_refresh=db.m.pages.saturating_add(self.policy.refresh_growth_pages.max(db.m.pages/20));
            }
            self.last_release=revision;
            let Some(roots)=roots else{
                self.cached_pin_roots.clear();self.cached_pin_bits=Vec::new();
                self.stats.bitmap_limited=true;return Ok(());
            };roots
        }else{Vec::new()};
        let bitmap_count=if pinned.is_empty(){2}else{3};
        let n=db.m.pages.checked_div(8).and_then(|x|x.checked_add(1))
            .and_then(|x|usize::try_from(x).ok());
        let Some(n)=n.filter(|n|n.checked_mul(bitmap_count).is_some_and(|b|b<=self.policy.bitmap_bytes)) else {
            self.cached_pin_roots.clear();self.cached_pin_bits=Vec::new();
            self.stats.bitmap_limited=true;return Ok(());
        };
        let headers=read_two_headers(db)?;
        let mut a=vec![0u8;n];let mut b=vec![0u8;n];
        mark_generation(db,headers[0],&mut a)?;
        mark_generation(db,headers[1],&mut b)?;
        if pinned.is_empty(){
            self.cached_pin_roots.clear();self.cached_pin_bits=Vec::new();
        }else{
            // Once a root is pinned, its reachable frames are immutable until
            // the final lease drops. Cache exactly that union across census
            // scans while the root set is identical. New high-water frames
            // cannot be reachable from the older immutable roots.
            for (x,y) in a.iter_mut().zip(&b){*x|=*y;}
            if pinned==self.cached_pin_roots&&self.cached_pin_bits.len()<=n{
                self.cached_pin_bits.resize(n,0);
            }else{
                self.cached_pin_roots.clear();self.cached_pin_bits=vec![0u8;n];
                for m in &pinned{
                    if m.version!=db.m.version||m.ps!=db.m.ps||m.generation>db.m.generation||m.pages>db.m.pages{
                        return Err(Error::Corrupt("pinned snapshot outside committed history"));
                    }
                    b.fill(0);mark_generation(db,*m,&mut b)?;
                    for (x,y) in self.cached_pin_bits.iter_mut().zip(&b){*x|=*y;}
                }
                self.cached_pin_roots=pinned;
            }
            for (x,y) in a.iter_mut().zip(&self.cached_pin_bits){*x|=*y;}
            // a now contains both durable headers and the exact pin union.
            b.fill(0);
        }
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
// Scope is explicit: only catalog/index descriptors can refer to additional
// physical trees. Never interpret arbitrary application row bytes as roots.
#[derive(Clone,Copy)]
enum MarkScope<'a>{Plain,Catalog,Index(&'a IndexInfo)}
fn mark_generation(db:&mut Db,meta:Meta,bits:&mut[u8])->Result<()>{
    let scope=if is_rel_version(meta.version){MarkScope::Catalog}else{MarkScope::Plain};
    let count=if meta.root==0{0}else{mark_tree(db,meta,meta.root,0,None,None,bits,scope)?.0};
    if count!=meta.count{return Err(Error::Corrupt("reuse snapshot count mismatch"));}
    Ok(())
}
fn mark_rel_root(db:&mut Db,meta:Meta,root:u64,count:u64,bits:&mut[u8],scope:MarkScope<'_>)->Result<()>{
    let found=if root==0{0}else{mark_tree(db,meta,root,0,None,None,bits,scope)?.0};
    if found!=count{return Err(Error::Corrupt("relational reachability row/root count mismatch"));}
    Ok(())
}
fn mark_tree(db:&mut Db,meta:Meta,id:u64,depth:usize,lo:Option<u64>,hi:Option<u64>,bits:&mut[u8],scope:MarkScope<'_>)->Result<(u64,usize)>{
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
                match scope{
                    MarkScope::Plain=>{},
                    MarkScope::Catalog=>{
                        let raw=db.read_value(&e.value,meta.pages)?;
                        if let Some((root,rows,indexes))=relational::space_catalog(e.key,&raw,meta)?{
                            mark_rel_root(db,meta,root,rows,bits,MarkScope::Plain)?;
                            for (root,i) in indexes{
                                mark_rel_root(db,meta,root,i.distinct_values,bits,MarkScope::Index(&i))?;
                            }
                        }
                    },
                    MarkScope::Index(i)=>{
                        let raw=db.read_value(&e.value,meta.pages)?;
                        if let Some((root,count))=relational::space_posting(&raw,meta,i)?{
                            mark_rel_root(db,meta,root,count,bits,MarkScope::Plain)?;
                        }
                    },
                }
            }
            Ok((entries.len() as u64,depth))
        },
        Page::Inner{first,slots}=>{
            for (k,_) in &slots{if !in_range(*k)||lo==Some(*k){return Err(Error::Corrupt("reuse separator fence"));}}
            let (mut count,leaf_depth)=mark_tree(db,meta,first,depth+1,lo,slots.first().map(|x|x.0).or(hi),bits,scope)?;
            for (i,(k,child)) in slots.iter().enumerate(){
                let (n,d)=mark_tree(db,meta,*child,depth+1,Some(*k),slots.get(i+1).map(|x|x.0).or(hi),bits,scope)?;
                if d!=leaf_depth{return Err(Error::Corrupt("reuse unbalanced tree"));}
                count=count.checked_add(n).ok_or(Error::Corrupt("reuse row count overflow"))?;
            }
            Ok((count,leaf_depth))
        },
        _=>Err(Error::Corrupt("reuse unexpected index page")),
    }
}
/// Read-only census of physical pages protected by either header, including
/// relational catalog, table/index, postings and overflow trees.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct RelationalSpaceReport{
    pub page_size:u32,pub allocated_pages:u64,pub current_reachable_pages:u64,
    pub fallback_only_pages:u64,pub unreachable_both_pages:u64,
    pub unreachable_logical_bytes:u64,pub bitmap_bytes:usize,
}
impl Db{
    pub(crate) fn relational_space_report(&mut self,budget:usize)->Result<RelationalSpaceReport>{
        self.usable()?;
        if !is_rel_version(self.m.version){return Err(Error::Invalid("relational space report requires relational mode"));}
        if !(2..=64*1024*1024).contains(&budget){return Err(Error::Invalid("relational space bitmap budget"));}
        #[cfg(unix)]
        if self.pitr.is_some(){return Err(Error::Invalid("space census does not cover retained PITR generations"));}
        let n=self.m.pages.checked_div(8).and_then(|x|x.checked_add(1)).and_then(|x|usize::try_from(x).ok())
            .filter(|n|n.checked_mul(2).is_some_and(|b|b<=budget)).ok_or(Error::Invalid("relational space census exceeds bitmap budget"))?;
        let headers=read_two_headers(self)?;let mut a=vec![0;n];let mut b=vec![0;n];
        mark_generation(self,headers[0],&mut a)?;mark_generation(self,headers[1],&mut b)?;
        let (mut current,mut fallback,mut dead)=(0u64,0u64,0u64);
        for id in 1..=self.m.pages{let(i,mask)=bit(id)?;
            if b[i]&mask!=0{current+=1;}else if a[i]&mask!=0{fallback+=1;}else{dead+=1;}
        }
        Ok(RelationalSpaceReport{page_size:self.m.ps,allocated_pages:self.m.pages,current_reachable_pages:current,
            fallback_only_pages:fallback,unreachable_both_pages:dead,
            unreachable_logical_bytes:dead.checked_mul(u64::from(self.m.ps)).ok_or(Error::Corrupt("relational census byte overflow"))?,bitmap_bytes:2*n})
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
        let mut pool=ReusePool::new(policy.validate()?,false);
        if let Err(e)=pool.refresh(self){self.reuse=None;self.poisoned=true;return Err(e);}
        self.cache.clear();self.reuse=Some(pool);Ok(())
    }
    pub(crate) fn configure_relational_reuse(&mut self,policy:ReusePolicy)->Result<()>{
        self.configure_relational_reuse_pinned(policy,None)
    }
    pub(crate) fn configure_relational_reuse_pinned(&mut self,policy:ReusePolicy,pins:Option<Arc<SnapshotPins>>)->Result<()>{
        self.usable()?;
        if !is_rel_version(self.m.version)||self.header_degraded{return Err(Error::Invalid("relational reuse requires ordinary healthy exclusive database"));}
        #[cfg(unix)]
        if self.pitr.is_some(){return Err(Error::Invalid("reuse cannot coexist with PITR"));}
        let mut pool=ReusePool::new(policy.validate()?,true);pool.pins=pins;
        if let Err(e)=pool.refresh(self){self.reuse=None;self.poisoned=true;return Err(e);}
        self.cache.clear();self.reuse=Some(pool);Ok(())
    }
    pub(crate) fn maybe_refresh_packed_reuse(&mut self)->Result<()>{
        if let Some(mut pool)=self.reuse.take(){
            let released=if let Some(pins)=&pool.pins{
                match pins.revision(){Ok(r)=>r!=pool.last_release,Err(e)=>{self.poisoned=true;return Err(e);}}
            }else{false};
            if self.m.pages>=pool.next_refresh||
                (released&&(pool.free.len()<pool.policy.free_page_limit/8||pool.stats.bitmap_limited)){
                if let Err(e)=pool.refresh(self){self.poisoned=true;return Err(e);}
            }
            // Legacy raw reuse keeps its original conservative invalidation.
            // Relational reads retain a warm cache; an actual reused frame is
            // removed immediately before its first physical overwrite.
            if !is_rel_version(self.m.version){self.cache.clear();}
            self.reuse=Some(pool);
        }
        Ok(())
    }
}
