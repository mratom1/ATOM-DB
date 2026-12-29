//! In-process shared database owner and immutable COW read snapshots.
//! Writer transactions are serialized; physical backing I/O still uses the
//! existing exclusive handle and mutex. Read snapshots survive later commits
//! and keep that handle alive. This is not multi-process or parallel disk I/O.
use crate::{Db,Error,Meta,Result,Stats,Tx,MAX_VALUE,VERSION};
use crate::relational::{self,RelDb,RelTx,Row,TableInfo,Value};
use crate::rollback_anchor::RollbackAnchor;
use std::{cell::Cell,collections::BTreeSet,sync::{Arc,Mutex}};

const BATCH_ROWS:usize=256;
const BATCH_BYTES:usize=MAX_VALUE;
thread_local!{static ACTIVE:Cell<bool>=const{Cell::new(false)};}
struct Active;
impl Active{
    fn enter()->Result<Self>{
        ACTIVE.with(|active|{
            if active.get(){Err(Error::Invalid("shared database callback reentry while lock held"))}
            else{active.set(true);Ok(Self)}
        })
    }
}
impl Drop for Active{fn drop(&mut self){ACTIVE.with(|active|active.set(false));}}
fn locked<T,R>(owner:&Arc<Mutex<T>>,f:impl FnOnce(&mut T)->Result<R>)->Result<R>{
    // No nested shared-store locks in callbacks (including other owners);
    // prevents callback reentry and cross-database lock-order deadlocks.
    let _active=Active::enter()?;
    let mut db=owner.lock().map_err(|_|Error::Poisoned)?;
    f(&mut db)
}
fn healthy(db:&Db)->Result<()>{
    db.usable()?;
    if db.header_degraded{return Err(Error::Corrupt("shared snapshot requires healthy committed headers"));}
    Ok(())
}
fn valid_snapshot(db:&Db,m:Meta)->Result<()>{
    healthy(db)?;
    if m.version!=db.m.version||m.ps!=db.m.ps||m.generation>db.m.generation||m.pages>db.m.pages{
        return Err(Error::Corrupt("snapshot outside retained committed state"));
    }
    Ok(())
}
/// Bounded materialization releases the owner lock before user callbacks.
/// Value bytes at most 16 MiB plus at most 256 small row headers; the core
/// still allocates one temporary value and bounded page traversal/cache.
fn batch(db:&mut Db,m:Meta,low:u64,high:u64)->Result<Vec<(u64,Vec<u8>)>>{
    valid_snapshot(db,m)?;
    let mut data=Vec::with_capacity(BATCH_ROWS);
    let mut bytes=0usize;
    if low<=high&&m.root!=0{
        db.walk(m.root,m.pages,0,low,high,&mut|key,v|{
            if data.len()>=BATCH_ROWS||v.len()>BATCH_BYTES.saturating_sub(bytes){return Ok(false);}
            bytes+=v.len();data.push((key,v.to_vec()));
            Ok(data.len()<BATCH_ROWS&&bytes<BATCH_BYTES)
        })?;
    }
    Ok(data)
}

/// Cloneable owner for one raw embedded file. It consumes the existing Db
/// so no outside caller can replace the underlying file while snapshots live.
#[derive(Clone)]
pub struct SharedDb{owner:Arc<Mutex<Db>>,points:Arc<mvcc_points::PointAdmission>}
#[derive(Clone)]
pub struct RawSnapshot{owner:Arc<Mutex<Db>>,m:Meta}
impl SharedDb{
    pub fn new(db:Db)->Result<Self>{Self::new_with_point_budget(db,PointOwnerLimits::default())}
    pub fn new_with_point_budget(db:Db,limits:PointOwnerLimits)->Result<Self>{
        healthy(&db)?;
        if db.m.version!=VERSION{return Err(Error::Invalid("raw shared database required"));}
        Ok(Self{owner:Arc::new(Mutex::new(db)),points:Arc::new(mvcc_points::PointAdmission::new(limits)?)})
    }
    pub fn snapshot(&self)->Result<RawSnapshot>{
        let m=locked(&self.owner,|db|{healthy(db)?;Ok(db.m)})?;
        Ok(RawSnapshot{owner:Arc::clone(&self.owner),m})
    }
    /// Closure runs under serialized writer lock. Success commits durably;
    /// error rolls back. Do not enter another SharedDb/SharedRelDb inside it.
    pub fn write<T>(&self,op:impl FnOnce(&mut Tx<'_>)->Result<T>)->Result<T>{
        locked(&self.owner,|db|{
            let mut tx=db.transaction()?;
            let result=op(&mut tx)?;
            tx.commit()?;
            Ok(result)
        })
    }
    pub fn put(&self,key:u64,value:&[u8])->Result<()>{self.write(|tx|tx.put(key,value))}
    pub fn delete(&self,key:u64)->Result<bool>{self.write(|tx|tx.delete(key))}
    pub fn get(&self,key:u64)->Result<Option<Vec<u8>>>{self.snapshot()?.get(key)}
    pub fn get_bounded(&self,key:u64,max:usize)->Result<Option<Vec<u8>>>{self.snapshot()?.get_bounded(key,max)}
    pub fn stats(&self)->Result<Stats>{locked(&self.owner,|db|db.stats())}
    pub fn check(&self)->Result<u64>{locked(&self.owner,|db|db.check())}
    pub fn rotate_credentials(&self,password:&[u8],key:Option<&[u8;32]>)->Result<crate::rotation::CredentialStatus>{locked(&self.owner,|db|db.rotate_credentials(password,key))}
    pub fn capture_rollback_anchor(&self)->Result<RollbackAnchor>{locked(&self.owner,|db|db.capture_rollback_anchor())}
    pub fn verify_rollback_anchor(&self,a:&RollbackAnchor)->Result<()>{locked(&self.owner,|db|db.verify_rollback_anchor(a))}
}
impl RawSnapshot{
    /// Optimistic read/compute/write against this exact captured database
    /// generation. Returns Ok(None) on conflict, without invoking the
    /// callback. Database-wide generation validation conservatively prevents
    /// write skew, phantoms and lost updates; no independent parallel writes.
    pub fn commit_if_current<T>(&self,op:impl FnOnce(&mut Tx<'_>)->Result<T>)->Result<Option<T>>{
        locked(&self.owner,|db|{
            valid_snapshot(db,self.m)?;
            if db.m.generation!=self.m.generation{return Ok(None);}
            let mut tx=db.transaction()?;
            let value=op(&mut tx)?;
            tx.commit()?;
            Ok(Some(value))
        })
    }
    pub fn generation(&self)->u64{self.m.generation}
    pub fn record_count(&self)->u64{self.m.count}
    pub fn get(&self,key:u64)->Result<Option<Vec<u8>>>{
        locked(&self.owner,|db|{valid_snapshot(db,self.m)?;db.get_at(self.m,key)})
    }
    pub fn get_bounded(&self,key:u64,max:usize)->Result<Option<Vec<u8>>>{
        if max>MAX_VALUE{return Err(Error::Invalid("record byte limit exceeds maximum"));}
        locked(&self.owner,|db|{valid_snapshot(db,self.m)?;db.get_at_bounded(self.m,key,max)})
    }
    /// Ordered inclusive snapshot scan, writer may commit during callbacks.
    /// No user callback executes under the owner lock.
    pub fn scan(&self,low:u64,high:u64,mut visit:impl FnMut(u64,&[u8])->Result<bool>)->Result<()>{
        let mut next=Some(low);
        while let Some(start)=next{
            if start>high{break;}
            let rows=locked(&self.owner,|db|batch(db,self.m,start,high))?;
            if rows.is_empty(){break;}
            next=rows.last().and_then(|(k,_)|k.checked_add(1));
            for (k,v) in rows{if !visit(k,&v)?{return Ok(());}}
        }
        Ok(())
    }
}

/// Cloneable owner for one relational database; keeps captured catalog roots,
/// schemas, table/index pages and row versions alive using existing COW.
#[derive(Clone)]
pub struct SharedRelDb{owner:Arc<Mutex<RelDb>>,points:Arc<mvcc_points::PointAdmission>,pins:Arc<crate::packed_reuse::SnapshotPins>}
#[derive(Clone)]
pub struct RelSnapshot{owner:Arc<Mutex<RelDb>>,m:Meta,logical_count:u64,_pin:Arc<crate::packed_reuse::SnapshotPin>}
/// Conservative table-granularity optimistic SQL transaction. SELECTs and
/// supported EXPLAIN/analytics/joins/sort read the same immutable committed
/// snapshot. Every parsed table and FK dependency is automatically tracked.
pub struct SqlSnapshotTx{snapshot:RelSnapshot,observed:BTreeSet<String>,failed:bool}
const SQL_SNAPSHOT_TABLES:usize=256;
fn track_sql_table(names:&mut BTreeSet<String>,name:&str)->Result<()>{
    if !names.contains(name)&&names.len()>=SQL_SNAPSHOT_TABLES{return Err(Error::Invalid("SQL snapshot dependency table bound"));}
    names.insert(name.to_owned());Ok(())
}
impl SqlSnapshotTx{
    pub fn generation(&self)->u64{self.snapshot.generation()}
    /// No DDL or DML allowed in a snapshot read. Forward-only callback;
    /// result is complete only if this call succeeds.
    pub fn query(&mut self,sql:&str,params:&[Value],control:&mut crate::sql::QueryControl,
        visit:impl FnMut(crate::sql::Event)->Result<()>
    )->Result<()>{
        self.query_authorized(sql,params,control,|_,_,_|Ok(()),visit)
    }
    pub(crate) fn query_authorized(&mut self,sql:&str,params:&[Value],control:&mut crate::sql::QueryControl,
        mut authorize:impl FnMut(&str,u64,bool)->Result<()>,visit:impl FnMut(crate::sql::Event)->Result<()>
    )->Result<()>{
        if self.failed{return Err(Error::Invalid("failed SQL snapshot transaction"));}
        let snapshot=&self.snapshot;let names=&mut self.observed;
        let result=locked(&snapshot.owner,|db|{
            valid_snapshot(&db.db,snapshot.m)?;
            let mut tx=db.snapshot_read_transaction(snapshot.m)?;
            let result=crate::sql::snapshot_query(&mut tx,sql,params,control,|name,id,write|{authorize(name,id,write)?;track_sql_table(names,name)},visit);
            tx.rollback();result
        });
        if result.is_err(){self.failed=true;}result
    }
    /// Commit one explicit prepared DML/read batch only if every observed
    /// table's exact catalog descriptor (including row/index roots, IDs,
    /// schema and constraints) still matches the captured snapshot.
    /// Unrelated table writes can commit independently. False means conflict
    /// with no events/changes; do not automatically replay application logic.
    pub fn commit_batch(self,sql:&str,params:&[Value],control:&mut crate::sql::QueryControl,
        visit:impl FnMut(crate::sql::Event)->Result<()>
    )->Result<bool>{self.commit_batch_authorized(sql,params,control,|_,_,_|Ok(()),visit)}
    pub(crate) fn commit_batch_authorized(mut self,sql:&str,params:&[Value],control:&mut crate::sql::QueryControl,
        mut authorize:impl FnMut(&str,u64,bool)->Result<()>,visit:impl FnMut(crate::sql::Event)->Result<()>
    )->Result<bool>{
        if self.failed{return Err(Error::Invalid("failed SQL snapshot transaction"));}
        let snapshot=&self.snapshot;let names=&mut self.observed;
        locked(&snapshot.owner,|db|{
            valid_snapshot(&db.db,snapshot.m)?;
            {
                let mut tx=db.snapshot_read_transaction(snapshot.m)?;
                let result=crate::sql::snapshot_batch_dependencies(&mut tx,sql,params,control,|name,id,write|{authorize(name,id,write)?;track_sql_table(names,name)});
                tx.rollback();result?;
            }
            // Descriptor comparisons happen before any event/write; actual
            // COW roots are included, so predicates/phantoms cannot bypass it.
            let current=db.db.m;
            for name in names.iter(){
                control.check()?;
                let old=relational::lookup(&mut db.db,snapshot.m,name)?;
                match relational::lookup(&mut db.db,current,name){
                    Ok(now) if now==old=>(),
                    Ok(_)|Err(Error::NotFound)=>return Ok(false),
                    Err(e)=>return Err(e)
                }
            }
            crate::sql::execute_remote_batch(db,sql,params,control,|name,id,write|{
                if names.contains(name){authorize(name,id,write)}else{Err(Error::Corrupt("SQL snapshot untracked dependency"))}
            },visit)?;
            Ok(true)
        })
    }
    pub fn rollback(self){}
}
impl SharedRelDb{
    pub fn begin_sql_snapshot(&self)->Result<SqlSnapshotTx>{Ok(SqlSnapshotTx{snapshot:self.snapshot()?,observed:BTreeSet::new(),failed:false})}
    pub fn new(db:RelDb)->Result<Self>{Self::new_with_point_budget(db,PointOwnerLimits::default())}
    pub fn new_with_point_budget(db:RelDb,limits:PointOwnerLimits)->Result<Self>{healthy(&db.db)?;if db.db.reuse.is_some(){return Err(Error::Invalid("reuse-enabled relational database cannot enter shared snapshot mode"));}Ok(Self{owner:Arc::new(Mutex::new(db)),points:Arc::new(mvcc_points::PointAdmission::new(limits)?),pins:Arc::new(crate::packed_reuse::SnapshotPins::default())})}
    /// Internal managed cutover is serialized with all readers/writers.
    #[cfg(unix)]
    pub(crate) fn managed_access<T>(&self,op:impl FnOnce(&mut RelDb)->Result<T>)->Result<T>{
        locked(&self.owner,op)
    }
    #[cfg(unix)]
    pub(crate) fn managed_access_fallible<T,E:From<Error>>(&self,op:impl FnOnce(&mut RelDb)->std::result::Result<T,E>)->std::result::Result<T,E>{
        let _active=Active::enter().map_err(E::from)?;
        let mut db=self.owner.lock().map_err(|_|E::from(Error::Poisoned))?;
        op(&mut db)
    }
    #[cfg(unix)]
    pub fn pitr_checkpoint(&self)->Result<crate::pitr::PitrCheckpoint>{locked(&self.owner,|db|crate::pitr::relational_checkpoint(db))}
    #[cfg(unix)]
    pub fn pitr_checkpoint_at(&self,generation:u64)->Result<crate::pitr::PitrCheckpoint>{
        locked(&self.owner,|db|crate::pitr::relational_archive_checkpoint_at(db,generation))
    }
    #[cfg(unix)]
    pub fn export_pitr_bundle(&self,output:impl AsRef<std::path::Path>,after:Option<crate::pitr::PitrCheckpoint>,
        target:crate::pitr::PitrCheckpoint,max_bytes:u64)->Result<crate::pitr::ReplicaBundleReport>{
        locked(&self.owner,|db|crate::pitr::export_relational_archive_bundle(db,output,after,target,max_bytes))
    }
    pub fn snapshot(&self)->Result<RelSnapshot>{
        let (m,logical_count,pin)=locked(&self.owner,|db|{
            healthy(&db.db)?;let m=db.db.m;
            // Newly captured current root cannot reference pages already
            // in the free pool: those pages were not reachable at the last
            // census and any subsequent allocation removed its ID. Future
            // census visits this live lease before reusing retired pages.
            Ok((m,db.stats()?.record_count,self.pins.pin(m)?))
        })?;
        Ok(RelSnapshot{owner:Arc::clone(&self.owner),m,logical_count,_pin:pin})
    }
    pub fn write<T>(&self,op:impl FnOnce(&mut RelTx<'_>)->Result<T>)->Result<T>{
        locked(&self.owner,|db|{
            let mut tx=db.transaction()?;
            let result=op(&mut tx)?;
            tx.commit()?;
            Ok(result)
        })
    }
    /// Atomic existing SQL script, serialized for its full transaction. SQL
    /// event callback executes under lock, cannot re-enter shared stores.
    pub fn sql(&self,text:&str,mut visit:impl FnMut(crate::sql::Event)->Result<()>)->Result<()>{
        locked(&self.owner,|db|crate::sql::execute_script(db,text,|event|{
            let final_event=matches!(event,crate::sql::Event::Transaction(_));
            let result=visit(event);
            if final_event{Ok(())}else{result}
        }))
    }
    /// Embedded owner's typed atomic batch under the existing shared lock.
    /// Does not expose remote ACL bypass or claim parallel physical writers.
    pub fn local_atomic_batch(&self,text:&str,params:&[Value],mut visit:impl FnMut(crate::sql::Event)->Result<()>)->Result<()>{
        locked(&self.owner,|db|crate::sql::execute_local_atomic_batch(db,text,params,|event|{
            let final_event=matches!(event,crate::sql::Event::Transaction(_));
            let result=visit(event);
            if final_event{Ok(())}else{result}
        }))
    }
    pub fn prepared(&self,text:&str,params:&[Value],mut visit:impl FnMut(crate::sql::Event)->Result<()>)->Result<()>{
        locked(&self.owner,|db|crate::sql::execute_prepared(db,text,params,|event|{
            let final_event=matches!(event,crate::sql::Event::Transaction(_));
            let result=visit(event);
            if final_event{Ok(())}else{result}
        }))
    }
    #[cfg(feature="server")]
    pub(crate) fn prepared_authorized(&self,text:&str,params:&[Value],control:&mut crate::sql::QueryControl,
        authorize:impl FnMut(&str,u64,bool)->Result<()>,
        visit:impl FnMut(crate::sql::Event)->Result<()>,
    )->Result<()>{
        let statement=crate::sql::PreparedStatement::prepare(text)?;
        locked(&self.owner,|db|statement.execute_authorized(db,params,control,authorize,visit))
    }
    #[cfg(feature="server")]
    pub(crate) fn batch_authorized(&self,text:&str,params:&[Value],control:&mut crate::sql::QueryControl,
        authorize:impl FnMut(&str,u64,bool)->Result<()>,visit:impl FnMut(crate::sql::Event)->Result<()>,
    )->Result<()>{
        locked(&self.owner,|db|crate::sql::execute_remote_batch(db,text,params,control,authorize,visit))
    }
    /// Current point lookup under the owner lock. No retained read snapshot
    /// escapes this call, so ordinary gets do not churn the pin registry.
    pub fn get(&self,table:&str,key:u64)->Result<Option<Row>>{locked(&self.owner,|db|{healthy(&db.db)?;db.get(table,key)})}
    /// Opt-in shared relational free-page reuse protecting both durable
    /// headers and all in-process captured snapshot roots. Managed/
    /// journaled/rotatable/PITR paths remain explicitly excluded.
    pub fn enable_snapshot_page_reuse(&self,policy:crate::packed_reuse::ReusePolicy)->Result<()>{
        locked(&self.owner,|db|db.enable_pinned_page_reuse(policy,self.pins.clone()))
    }
    pub fn snapshot_reuse_stats(&self)->Result<(crate::packed_reuse::ReuseStats,usize)>{
        locked(&self.owner,|db|Ok((db.reuse_stats(),self.pins.count()?)))
    }
    pub fn stats(&self)->Result<Stats>{locked(&self.owner,|db|db.stats())}
    pub fn check(&self)->Result<(u64,u64)>{locked(&self.owner,|db|db.check())}
    pub fn rotate_credentials(&self,password:&[u8],key:Option<&[u8;32]>)->Result<crate::rotation::CredentialStatus>{locked(&self.owner,|db|db.rotate_credentials(password,key))}
    pub fn capture_rollback_anchor(&self)->Result<RollbackAnchor>{locked(&self.owner,|db|db.capture_rollback_anchor())}
    pub fn verify_rollback_anchor(&self,a:&RollbackAnchor)->Result<()>{locked(&self.owner,|db|db.verify_rollback_anchor(a))}
}
impl RelSnapshot{
    /// Commit only if this snapshot is still current. All predicate/table
    /// reads from the snapshot are protected by whole-generation validation.
    /// A conflicting commit means caller must obtain a fresh snapshot and
    /// recompute; never invoke callback on a stale generation.
    pub fn commit_if_current<T>(&self,op:impl FnOnce(&mut RelTx<'_>)->Result<T>)->Result<Option<T>>{
        locked(&self.owner,|db|{
            valid_snapshot(&db.db,self.m)?;
            if db.db.m.generation!=self.m.generation{return Ok(None);}
            let mut tx=db.transaction()?;
            let value=op(&mut tx)?;
            tx.commit()?;
            Ok(Some(value))
        })
    }
    pub fn generation(&self)->u64{self.m.generation}
    pub fn table_count(&self)->u64{self.logical_count}
    pub fn table(&self,name:&str)->Result<TableInfo>{
        locked(&self.owner,|db|{valid_snapshot(&db.db,self.m)?;relational::lookup(&mut db.db,self.m,name)})
    }
    pub fn get(&self,table:&str,key:u64)->Result<Option<Row>>{
        locked(&self.owner,|db|{
            valid_snapshot(&db.db,self.m)?;
            let t=relational::lookup(&mut db.db,self.m,table)?;
            db.db.get_at(relational::table_meta(self.m,&t),key)?
                .map(|v|relational::decode_checked_row(&t,key,&v)).transpose()
        })
    }
    /// Old schema/table rows remain readable after later catalog changes or
    /// index rebuilds. User callbacks outside lock for bounded batches.
    pub fn scan(&self,table:&str,low:u64,high:u64,mut visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        let t=self.table(table)?;let m=relational::table_meta(self.m,&t);
        let mut next=Some(low);
        while let Some(start)=next{
            if start>high{break;}
            let rows=locked(&self.owner,|db|batch(&mut db.db,m,start,high))?;
            if rows.is_empty(){break;}
            next=rows.last().and_then(|(key,_)|key.checked_add(1));
            for (key,v) in rows{if !visit(relational::decode_checked_row(&t,key,&v)?)?{return Ok(());}}
        }
        Ok(())
    }
    pub fn lookup_unique(&self,table:&str,column:&str,value:&Value)->Result<Option<Row>>{
        locked(&self.owner,|db|{
            valid_snapshot(&db.db,self.m)?;
            let t=relational::lookup(&mut db.db,self.m,table)?;
            relational::unique_lookup(&mut db.db,self.m,&t,column,value)
        })
    }
    /// Indexed numeric posting scan uses old catalog and postings. Bounded
    /// by existing index traversal, but callback holds owner lock; unlike
    /// table scan, cannot interleave writer while this operation is running.
    pub fn scan_posting_range(&self,table:&str,column:&str,low:&Value,high:&Value,visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        locked(&self.owner,|db|{
            valid_snapshot(&db.db,self.m)?;
            let t=relational::lookup(&mut db.db,self.m,table)?;
            let ty=t.schema.columns[t.schema.column_index(column)?].data_type;
            let lo=relational::encode_index_bound(low,ty)?;let hi=relational::encode_index_bound(high,ty)?;
            relational::scan_postings(&mut db.db,self.m,&t,column,lo,hi,visit)
        })
    }
    /// Exact text index equality over retained committed snapshot. Callback
    /// under owner lock; reentry rejected, no unbounded row collection.
    pub fn scan_text_eq(&self,table:&str,column:&str,value:&Value,visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        locked(&self.owner,|db|{
            valid_snapshot(&db.db,self.m)?;
            let t=relational::lookup(&mut db.db,self.m,table)?;
            relational::scan_text(&mut db.db,self.m,&t,column,value,visit)
        })
    }
}

#[path="mvcc_points.rs"]
mod mvcc_points;
pub use mvcc_points::{PointLimits,RangeLimits,PointOwnerLimits,PointCommit,RawPointTransaction,RelPointTransaction};
