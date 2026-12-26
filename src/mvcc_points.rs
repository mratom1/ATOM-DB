//! Bounded point-key optimistic transactions over retained immutable COW snapshots.
//! The commit lock validates every exposed point read, including absent and blind
//! write keys, then applies the staged mutations atomically on the current root.
//! Range/predicate/DDL transactions must use whole-generation validation instead.
use super::{locked,valid_snapshot,RawSnapshot,RelSnapshot,SharedDb,SharedRelDb};
use crate::{Db,Error,Result,MAX_VALUE,relational::{self,Row,TableInfo}};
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
/// Aggregate reservation profile shared by every clone of one database owner.
/// Reserve the requested per-transaction write budget on begin, not after
/// allocation. It does not include regular snapshots or engine page/cache RAM.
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
}
impl SharedDb {
    pub fn begin_points(&self,limits:PointLimits)->Result<RawPointTransaction>{
        let limits=limits.validate()?;
        let permit=self.points.reserve(limits.max_write_bytes)?;
        Ok(RawPointTransaction{base:self.snapshot()?,_lease:permit,limits,observed:BTreeSet::new(),writes:BTreeMap::new(),used:0,ops:0,failed:false})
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
/// No predicate reads, generated IDs, DDL or unconstrained raw SQL are exposed.
pub struct RelPointTransaction{
    base:RelSnapshot,_lease:PointPermit,limits:PointLimits,observed:BTreeSet<Point>,
    latest:BTreeMap<Point,usize>,ops:Vec<Op>,used:usize,failed:bool,
}
impl SharedRelDb {
    pub fn begin_points(&self,limits:PointLimits)->Result<RelPointTransaction>{
        let limits=limits.validate()?;
        let permit=self.points.reserve(limits.max_write_bytes)?;
        Ok(RelPointTransaction{base:self.snapshot()?,_lease:permit,limits,observed:BTreeSet::new(),latest:BTreeMap::new(),ops:Vec::new(),used:0,failed:false})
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
    fn stage(&mut self,table:TableInfo,id:u64,kind:Kind,row:Option<Row>)->Result<()>{
        check_ops(self.ops.len(),self.limits.max_operations)?;
        let bytes=match row{Some(r)=>relational::encode_checked_row(&table,&r.values)?,None=>Vec::new()};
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
