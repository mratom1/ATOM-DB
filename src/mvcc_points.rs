//! Bounded point-key optimistic transactions over retained immutable COW snapshots.
//! The commit lock validates every exposed point read, including absent and blind
//! write keys, then applies the staged mutations atomically on the current root.
//! Opt-in bounded inclusive primary-key range reads validate exact old/current rows.
//! Arbitrary SQL predicates and DDL still use whole-generation validation.
use super::{batch,locked,valid_snapshot,RawSnapshot,RelSnapshot,SharedDb,SharedRelDb};
use crate::{Db,Error,Meta,Result,MAX_VALUE,relational::{self,Row,TableInfo}};
use std::{collections::{BTreeMap,BTreeSet},sync::{Arc,Mutex}};
use zeroize::Zeroizing;

const MAX_POINTS:usize=4096;
const MAX_OPS:usize=8192;
const MAX_BYTES:usize=64*1024*1024;

/// Bounds retained logical write buffers and read/write key counts. A commit
/// temporarily reads at most two native record values plus decoded operation;
/// regular page/cache and allocator overhead are separately bounded by engine.
#[derive(Clone,Copy,Debug)]
pub struct PointLimits { pub max_points:usize, pub max_operations:usize, pub max_write_bytes:usize }
impl Default for PointLimits {
    fn default()->Self{Self{max_points:1024,max_operations:2048,max_write_bytes:32*1024*1024}}
}
impl PointLimits {
    fn validate(self)->Result<Self>{
        if self.max_points==0||self.max_points>MAX_POINTS||self.max_operations==0||self.max_operations>MAX_OPS||
            self.max_write_bytes==0||self.max_write_bytes>MAX_BYTES{
            return Err(Error::Invalid("point transaction resource limits"));
        }
        Ok(self)
    }
}
/// Independent cumulative budget for complete inclusive primary-key reads.
#[derive(Clone,Copy,Debug)]
pub struct RangeLimits {pub max_ranges:usize,pub max_rows:usize,pub max_read_bytes:usize}
impl Default for RangeLimits{
    fn default()->Self{Self{max_ranges:16,max_rows:16_384,max_read_bytes:16*1024*1024}}
}
impl RangeLimits{
    fn validate(self)->Result<Self>{
        if self.max_ranges==0||self.max_ranges>64||self.max_rows==0||self.max_rows>65_536||
            self.max_read_bytes==0||self.max_read_bytes>MAX_BYTES{
            return Err(Error::Invalid("range transaction resource limits"));
        }
        Ok(self)
    }
}
struct RangeBudget{limits:RangeLimits,rows:usize,bytes:usize}
impl RangeBudget{
    fn new(limits:RangeLimits)->Self{Self{limits,rows:0,bytes:0}}
    fn start(&self,n:usize,low:u64,high:u64)->Result<()>{
        if low>high||n>=self.limits.max_ranges{return Err(Error::Invalid("range transaction bounds or descriptor budget"));}
        Ok(())
    }
    fn row(&mut self,size:usize)->Result<()>{
        let rows=self.rows.checked_add(1).filter(|r|*r<=self.limits.max_rows).ok_or(Error::Invalid("range transaction cumulative row budget"))?;
        let bytes=self.bytes.checked_add(size).filter(|b|*b<=self.limits.max_read_bytes).ok_or(Error::Invalid("range transaction cumulative read byte budget"))?;
        self.rows=rows;self.bytes=bytes;Ok(())
    }
}
type RawRows=BTreeMap<u64,Zeroizing<Vec<u8>>>;
// Materialize a complete bounded read. The storage batch is independently
// bounded by 256 rows/16 MiB; no callback runs under owner lock.
fn materialize_range(low:u64,high:u64,budget:&mut RangeBudget,mut read:impl FnMut(u64,u64)->Result<Vec<(u64,Vec<u8>)>>)->Result<RawRows>{
    let mut result=BTreeMap::new();let mut next=Some(low);
    while let Some(start)=next{
        if start>high{break;}
        let rows=read(start,high)?;
        if rows.is_empty(){break;}
        next=rows.last().and_then(|(k,_)|k.checked_add(1));
        for (key,value) in rows{
            let value=Zeroizing::new(value);budget.row(value.len())?;
            if result.insert(key,value).is_some(){return Err(Error::Corrupt("range duplicate key"));}
        }
    }
    Ok(result)
}
/// Exact comparison under the commit lock. If equal, the next page begins at
/// the same key; if unequal, reject before writing (including gaps/phantoms).
/// At most the already-bounded snapshot interval plus one native batch.
fn same_range(db:&mut Db,before:Meta,after:Meta,low:u64,high:u64)->Result<bool>{
    let mut next=Some(low);
    while let Some(start)=next{
        if start>high{break;}
        let a=batch(db,before,start,high)?;
        let b=batch(db,after,start,high)?;
        if a!=b{return Ok(false);}
        if a.is_empty(){break;}
        next=a.last().and_then(|(k,_)|k.checked_add(1));
    }
    Ok(true)
}

/// Aggregate reservation profile shared by every clone of one database owner.
/// Reserve the requested per-transaction write budget, plus the optional
/// range read-byte budget, on begin, not after allocation. It does not include regular snapshots or engine page/cache RAM.
#[derive(Clone,Copy,Debug)]
pub struct PointOwnerLimits { pub max_transactions:usize, pub max_reserved_write_bytes:usize }
impl Default for PointOwnerLimits {
    fn default()->Self{Self{max_transactions:32,max_reserved_write_bytes:256*1024*1024}}
}
pub(super) struct PointAdmission{limits:PointOwnerLimits,state:Mutex<(usize,usize)>}
struct PointPermit{owner:Arc<PointAdmission>,bytes:usize}
impl PointAdmission{
    pub(super) fn new(limits:PointOwnerLimits)->Result<Self>{
        if limits.max_transactions==0||limits.max_transactions>1024||limits.max_reserved_write_bytes==0||
            limits.max_reserved_write_bytes as u64>16u64*1024*1024*1024{
            return Err(Error::Invalid("point owner resource limits"));
        }Ok(Self{limits,state:Mutex::new((0,0))})
    }
    fn reserve(self:&Arc<Self>,bytes:usize)->Result<PointPermit>{
        let mut state=self.state.lock().map_err(|_|Error::Poisoned)?;
        let next=state.1.checked_add(bytes).ok_or(Error::Invalid("point owner reservation overflow"))?;
        if state.0>=self.limits.max_transactions||next>self.limits.max_reserved_write_bytes{
            return Err(Error::Invalid("point owner admission budget exhausted"));
        }
        *state=(state.0+1,next);
        Ok(PointPermit{owner:self.clone(),bytes})
    }
}
impl Drop for PointPermit{
    fn drop(&mut self){
        // No user code executes with this lock held. If state is poisoned,
        // future admission fails closed rather than using incorrect accounting.
        if let Ok(mut state)=self.owner.state.lock(){state.0-=1;state.1-=self.bytes;}
    }
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum PointCommit { Committed{generation:u64}, Conflict }

fn charge(used:usize,amount:usize,limit:usize)->Result<usize>{
    used.checked_add(amount).filter(|n|*n<=limit).ok_or(Error::Invalid("point transaction write byte budget"))
}
fn ensure(failed:bool)->Result<()>{
    if failed{Err(Error::Invalid("failed point transaction; rollback required"))}else{Ok(())}
}
fn check_points(n:usize,limit:usize)->Result<()>{
    if n>=limit{Err(Error::Invalid("point transaction read/write key budget"))}else{Ok(())}
}
fn check_ops(n:usize,limit:usize)->Result<()>{
    if n>=limit{Err(Error::Invalid("point transaction operation budget"))}else{Ok(())}
}

/// Raw read/compute/write transaction owns a snapshot, not a database mutex.
/// Different threads can independently stage disjoint changes. Consuming
/// commit validates exact bytes, serializes physical COW publication, and
/// returns Conflict (without writing) only if a tracked value changed.
pub struct RawPointTransaction{
    base:RawSnapshot, _lease:PointPermit, limits:PointLimits, observed:BTreeSet<u64>,
    writes:BTreeMap<u64,Option<Zeroizing<Vec<u8>>>>,used:usize,ops:usize,failed:bool,
    range_budget:Option<RangeBudget>,ranges:Vec<(u64,u64)>,
}
impl SharedDb {
    pub fn begin_points(&self,limits:PointLimits)->Result<RawPointTransaction>{
        self.begin_raw_with_ranges(limits,None)
    }
    pub fn begin_ranges(&self,points:PointLimits,ranges:RangeLimits)->Result<RawPointTransaction>{
        self.begin_raw_with_ranges(points,Some(ranges.validate()?))
    }
    fn begin_raw_with_ranges(&self,limits:PointLimits,ranges:Option<RangeLimits>)->Result<RawPointTransaction>{
        let limits=limits.validate()?;
        let bytes=limits.max_write_bytes.checked_add(ranges.map_or(0,|r|r.max_read_bytes)).ok_or(Error::Invalid("range reservation overflow"))?;
        let permit=self.points.reserve(bytes)?;
        Ok(RawPointTransaction{base:self.snapshot()?,_lease:permit,limits,observed:BTreeSet::new(),writes:BTreeMap::new(),used:0,ops:0,failed:false,range_budget:ranges.map(RangeBudget::new),ranges:Vec::new()})
    }
}
impl RawPointTransaction {
    pub fn base_generation(&self)->u64{self.base.generation()}
    fn observe(&mut self,key:u64)->Result<()>{
        ensure(self.failed)?;
        if !self.observed.contains(&key){
            check_points(self.observed.len(),self.limits.max_points)?;
            self.observed.insert(key);
        }
        Ok(())
    }
    fn get_inner(&mut self,key:u64)->Result<Option<Vec<u8>>>{
        self.observe(key)?;
        if let Some(value)=self.writes.get(&key){return Ok(value.as_ref().map(|v|v.to_vec()));}
        self.base.get(key)
    }
    pub fn get(&mut self,key:u64)->Result<Option<Vec<u8>>>{
        let result=self.get_inner(key);if result.is_err(){self.failed=true;}result
    }
    /// Complete ordered inclusive primary-key range with read-your-writes.
    /// No partial result is returned on error; the transaction then fails.
    pub fn read_range(&mut self,low:u64,high:u64)->Result<Vec<(u64,Vec<u8>)>>{
        let result=(||{
            ensure(self.failed)?;
            let budget=self.range_budget.as_mut().ok_or(Error::Invalid("begin_ranges required"))?;
            budget.start(self.ranges.len(),low,high)?;
            let mut rows=materialize_range(low,high,budget,|a,b|{
                locked(&self.base.owner,|db|batch(db,self.base.m,a,b))
            })?;
            for (key,value) in self.writes.range(low..=high){
                budget.row(value.as_ref().map_or(0,|v|v.len()))?;
                match value{Some(v)=>{rows.insert(*key,Zeroizing::new(v.to_vec()));},None=>{rows.remove(key);}}
            }
            self.ranges.push((low,high));
            Ok(rows.into_iter().map(|(k,mut v)|(k,std::mem::take(&mut *v))).collect())
        })();
        if result.is_err(){self.failed=true;}result
    }
    fn stage(&mut self,key:u64,value:Option<&[u8]>)->Result<()>{
        self.observe(key)?;
        check_ops(self.ops,self.limits.max_operations)?;
        let old=self.writes.get(&key).and_then(|v|v.as_ref()).map_or(0,|v|v.len());
        let n=value.map_or(0,|v|v.len());
        if n>MAX_VALUE{return Err(Error::Invalid("record too large"));}
        let next=charge(self.used.checked_sub(old).ok_or(Error::Corrupt("point budget accounting"))?,n,self.limits.max_write_bytes)?;
        self.writes.insert(key,value.map(|v|Zeroizing::new(v.to_vec())));self.used=next;self.ops+=1;Ok(())
    }
    pub fn put(&mut self,key:u64,value:&[u8])->Result<()>{
        let result=self.stage(key,Some(value));if result.is_err(){self.failed=true;}result
    }
    pub fn delete(&mut self,key:u64)->Result<bool>{
        let result=(||{let found=self.get_inner(key)?.is_some();self.stage(key,None)?;Ok(found)})();
        if result.is_err(){self.failed=true;}result
    }
    pub fn rollback(self){}
    pub fn commit(self)->Result<PointCommit>{
        ensure(self.failed)?;
        locked(&self.base.owner,|db:&mut Db|{
            valid_snapshot(db,self.base.m)?;
            let current=db.m;
            if current.generation!=self.base.m.generation{
                for key in self.observed{
                    if db.get_at(self.base.m,key)?!=db.get_at(current,key)?{return Ok(PointCommit::Conflict);}
                }
                for (low,high) in self.ranges{
                    if !same_range(db,self.base.m,current,low,high)?{return Ok(PointCommit::Conflict);}
                }
            }
            if !self.writes.is_empty(){
                let mut tx=db.transaction()?;
                for (key,value) in self.writes{
                    match value{Some(v)=>tx.put(key,&v)?,None=>{tx.delete(key)?;}}
                }
                tx.commit()?;
            }
            Ok(PointCommit::Committed{generation:db.m.generation})
        })
    }
}

/// Match stable descriptor semantics rather than mutable row/index roots,
/// counts, distinct-value statistics, and explicit-ID sequence watermarks.
/// Current commit rechecks every constraint, reference and uniqueness rule.
fn same_schema(a:&TableInfo,b:&TableInfo)->bool{
    a.id==b.id&&a.name==b.name&&a.schema==b.schema&&a.constraints==b.constraints&&
    a.foreign_keys==b.foreign_keys&&a.referenced_by==b.referenced_by&&a.retired_names==b.retired_names&&
    a.auto_high_water.is_some()==b.auto_high_water.is_some()&&a.indexes.len()==b.indexes.len()&&
    a.indexes.iter().zip(&b.indexes).all(|(x,y)|x.name==y.name&&x.column==y.column&&x.columns==y.columns&&
      x.predicate==y.predicate&&x.included==y.included&&x.unique==y.unique&&x.key_kind==y.key_kind)
}
#[derive(Clone,Copy)]
enum Kind{Insert,Update,Delete}
struct Op{kind:Kind,name:String,id:u64,bytes:Zeroizing<Vec<u8>>}
type Point=(String,u64);

/// Relational explicit-primary-ID point transactions. Stages a bounded ordered
/// log to preserve FK and uniqueness ordering rather than collapsing DML.
/// Only explicit primary-key intervals are supported; no arbitrary SQL
/// predicates, generated IDs or schema DDL are exposed.
pub struct RelPointTransaction{
    base:RelSnapshot,_lease:PointPermit,limits:PointLimits,observed:BTreeSet<Point>,
    latest:BTreeMap<Point,usize>,ops:Vec<Op>,used:usize,failed:bool,
    range_budget:Option<RangeBudget>,ranges:Vec<(String,u64,u64)>,
}
impl SharedRelDb {
    pub fn begin_points(&self,limits:PointLimits)->Result<RelPointTransaction>{
        self.begin_rel_with_ranges(limits,None)
    }
    pub fn begin_ranges(&self,points:PointLimits,ranges:RangeLimits)->Result<RelPointTransaction>{
        self.begin_rel_with_ranges(points,Some(ranges.validate()?))
    }
    fn begin_rel_with_ranges(&self,limits:PointLimits,ranges:Option<RangeLimits>)->Result<RelPointTransaction>{
        let limits=limits.validate()?;
        let bytes=limits.max_write_bytes.checked_add(ranges.map_or(0,|r|r.max_read_bytes)).ok_or(Error::Invalid("range reservation overflow"))?;
        let permit=self.points.reserve(bytes)?;
        Ok(RelPointTransaction{base:self.snapshot()?,_lease:permit,limits,observed:BTreeSet::new(),latest:BTreeMap::new(),ops:Vec::new(),used:0,failed:false,range_budget:ranges.map(RangeBudget::new),ranges:Vec::new()})
    }
}
impl RelPointTransaction{
    pub fn base_generation(&self)->u64{self.base.generation()}
    fn observe(&mut self,name:&str,id:u64)->Result<TableInfo>{
        ensure(self.failed)?;
        // Canonical table name from captured catalog; no aliases in the read set.
        let table=self.base.table(name)?;
        let key=(table.name.clone(),id);
        if !self.observed.contains(&key){
            check_points(self.observed.len(),self.limits.max_points)?;
            self.observed.insert(key);
        }
        Ok(table)
    }
    fn visible(&self,table:&TableInfo,id:u64)->Result<Option<Row>>{
        if let Some(&idx)=self.latest.get(&(table.name.clone(),id)){
            let op=&self.ops[idx];
            if matches!(op.kind,Kind::Delete){return Ok(None);}
            return relational::decode_row(&table.schema,id,&op.bytes).map(Some);
        }
        self.base.get(&table.name,id)
    }
    fn get_inner(&mut self,name:&str,id:u64)->Result<Option<Row>>{
        let table=self.observe(name,id)?;
        self.visible(&table,id)
    }
    pub fn get(&mut self,name:&str,id:u64)->Result<Option<Row>>{
        let result=self.get_inner(name,id);if result.is_err(){self.failed=true;}result
    }
    /// Complete ordered inclusive primary-key interval on the captured
    /// table, including all staged inserts/updates/deletes.
    pub fn read_range(&mut self,name:&str,low:u64,high:u64)->Result<Vec<Row>>{
        let result=(||{
            ensure(self.failed)?;
            let budget=self.range_budget.as_mut().ok_or(Error::Invalid("begin_ranges required"))?;
            budget.start(self.ranges.len(),low,high)?;
            let table=self.base.table(name)?;
            let meta=relational::table_meta(self.base.m,&table);
            let encoded=materialize_range(low,high,budget,|a,b|{
                locked(&self.base.owner,|db|batch(&mut db.db,meta,a,b))
            })?;
            // Base rows must retain the existing snapshot corruption checks
            // (CHECK constraints and the captured AUTOINCREMENT high-water).
            // Staged explicit IDs may legitimately advance that watermark.
            let mut rows=BTreeMap::new();
            for (id,v) in encoded{
                rows.insert(id,relational::decode_checked_row(&table,id,&v)?);
            }
            for ((_,id),idx) in self.latest.range((table.name.clone(),low)..=(table.name.clone(),high)){
                let op=&self.ops[*idx];
                budget.row(op.bytes.len())?;
                if matches!(op.kind,Kind::Delete){rows.remove(id);}
                else{rows.insert(*id,relational::decode_row(&table.schema,*id,&op.bytes)?);}
            }
            self.ranges.push((table.name,low,high));
            Ok(rows.into_values().collect())
        })();
        if result.is_err(){self.failed=true;}result
    }
    fn stage(&mut self,table:TableInfo,id:u64,kind:Kind,row:Option<Row>)->Result<()>{
        check_ops(self.ops.len(),self.limits.max_operations)?;
        let bytes=match row{Some(r)=>relational::encode_checked_row(&table,&r.values,false)?,None=>Vec::new()};
        let next=charge(self.used,bytes.len(),self.limits.max_write_bytes)?;
        let name=table.name;
        let idx=self.ops.len();self.latest.insert((name.clone(),id),idx);
        self.ops.push(Op{kind,name,id,bytes:Zeroizing::new(bytes)});self.used=next;Ok(())
    }
    pub fn insert(&mut self,name:&str,row:Row)->Result<()>{
        let result=(||{let table=self.observe(name,row.id)?;if self.visible(&table,row.id)?.is_some(){return Err(Error::Exists);}
            self.stage(table,row.id,Kind::Insert,Some(row))})();if result.is_err(){self.failed=true;}result
    }
    pub fn update(&mut self,name:&str,row:Row)->Result<()>{
        let result=(||{let table=self.observe(name,row.id)?;if self.visible(&table,row.id)?.is_none(){return Err(Error::NotFound);}
            self.stage(table,row.id,Kind::Update,Some(row))})();if result.is_err(){self.failed=true;}result
    }
    pub fn delete(&mut self,name:&str,id:u64)->Result<bool>{
        let result=(||{let table=self.observe(name,id)?;let found=self.visible(&table,id)?.is_some();
            if found{self.stage(table,id,Kind::Delete,None)?;}Ok(found)})();if result.is_err(){self.failed=true;}result
    }
    pub fn rollback(self){}
    pub fn commit(self)->Result<PointCommit>{
        ensure(self.failed)?;
        locked(&self.base.owner,|db|{
            valid_snapshot(&db.db,self.base.m)?;
            let current=db.db.m;
            if current.generation!=self.base.m.generation{
                // Sorted by name/key; retain only one pair of catalog descriptors.
                let mut last_name=String::new();
                let mut pair:Option<(TableInfo,TableInfo)>=None;
                for (name,id) in self.observed{
                    if pair.is_none()||name!=last_name{
                        let before=relational::lookup(&mut db.db,self.base.m,&name)?;
                        let after=match relational::lookup(&mut db.db,current,&name){
                            Ok(t)=>t,Err(Error::NotFound)=>return Ok(PointCommit::Conflict),Err(e)=>return Err(e),
                        };
                        if !same_schema(&before,&after){return Ok(PointCommit::Conflict);}
                        last_name=name;pair=Some((before,after));
                    }
                    let (before,after)=pair.as_ref().ok_or(Error::Corrupt("point table validation"))?;
                    let old=db.db.get_at(relational::table_meta(self.base.m,before),id)?;
                    let new=db.db.get_at(relational::table_meta(current,after),id)?;
                    if old!=new{return Ok(PointCommit::Conflict);}
                }
                for (name,low,high) in self.ranges{
                    let before=relational::lookup(&mut db.db,self.base.m,&name)?;
                    let after=match relational::lookup(&mut db.db,current,&name){
                        Ok(t)=>t,Err(Error::NotFound)=>return Ok(PointCommit::Conflict),Err(e)=>return Err(e),
                    };
                    if !same_schema(&before,&after){return Ok(PointCommit::Conflict);}
                    if !same_range(&mut db.db,relational::table_meta(self.base.m,&before),relational::table_meta(current,&after),low,high)?{
                        return Ok(PointCommit::Conflict);
                    }
                }
            }
            if !self.ops.is_empty(){
                let mut tx=db.transaction()?;
                for op in self.ops{
                    match op.kind{
                        Kind::Insert|Kind::Update=>{
                            let schema=tx.table(&op.name)?.schema;
                            let row=relational::decode_row(&schema,op.id,&op.bytes)?;
                            // Native RDBMS constraints, FK and unique indexes run again
                            // under the final committed transaction. Any error rolls back.
                            if matches!(op.kind,Kind::Insert){tx.insert(&op.name,row)?;}else{tx.update(&op.name,row)?;}
                        }
                        Kind::Delete=>{if !tx.delete(&op.name,op.id)?{return Err(Error::Corrupt("validated point delete missing"));}}
                    }
                }
                tx.commit()?;
            }
            Ok(PointCommit::Committed{generation:db.db.m.generation})
        })
    }
}
