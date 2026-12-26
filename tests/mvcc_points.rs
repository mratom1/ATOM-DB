use atomdb::{Db,Error,Result,relational::{RelDb,Row,Value},snapshot::{PointCommit,PointLimits,SharedDb,SharedRelDb}};
use std::{sync::{Arc,Barrier},thread};
fn done(x:PointCommit)->u64{match x{PointCommit::Committed{generation}=>generation,PointCommit::Conflict=>panic!("unexpected conflict")}}
fn row(id:u64,value:&str)->Row{Row{id,values:vec![Value::Text(value.into())]}}
fn limits()->PointLimits{PointLimits::default()}

#[test]
fn raw_disjoint_writers_same_snapshot_and_exact_reopen(){
    let d=tempfile::tempdir().unwrap();let path=d.path().join("raw.atomdb");
    let db=SharedDb::new(Db::create_encrypted(&path,4096,b"fixture",None).unwrap()).unwrap();
    let start=Arc::new(Barrier::new(9));let mut threads=vec![];
    for w in 0..8u64{
        let s=db.clone();let ready=start.clone();
        threads.push(thread::spawn(move||{
            let mut tx=s.begin_points(limits()).unwrap();let base=tx.base_generation();
            for i in 0..100u64{let k=w*100+i;assert!(tx.get(k).unwrap().is_none());tx.put(k,&(k*7).to_le_bytes()).unwrap();assert_eq!(tx.get(k).unwrap().unwrap(),(k*7).to_le_bytes());}
            ready.wait();let g=done(tx.commit().unwrap());(base,g)
        }));
    }
    start.wait();let gs:Vec<_>=threads.into_iter().map(|t|t.join().unwrap()).collect();
    assert!(gs.iter().all(|x|x.0==gs[0].0));let mut committed:Vec<_>=gs.iter().map(|x|x.1).collect();committed.sort_unstable();committed.dedup();assert_eq!(committed.len(),8);
    assert_eq!(db.check().unwrap(),800);
    drop(db);let mut reopened=Db::open_encrypted(&path,b"fixture",None).unwrap();
    for k in 0..800u64{assert_eq!(reopened.get(k).unwrap().unwrap(),(k*7).to_le_bytes());}
}
#[test]
fn raw_conflicting_reads_writes_absence_and_budget_fail_closed(){
    let d=tempfile::tempdir().unwrap();let db=SharedDb::new(Db::create(d.path().join("raw.atomdb"),4096).unwrap()).unwrap();
    db.put(1,b"on").unwrap();db.put(2,b"on").unwrap();
    let mut a=db.begin_points(limits()).unwrap();let mut b=db.begin_points(limits()).unwrap();
    assert_eq!(a.get(1).unwrap().unwrap(),b"on");assert_eq!(a.get(2).unwrap().unwrap(),b"on");
    assert_eq!(b.get(1).unwrap().unwrap(),b"on");assert_eq!(b.get(2).unwrap().unwrap(),b"on");
    a.put(1,b"off").unwrap();b.put(2,b"off").unwrap();done(a.commit().unwrap());assert_eq!(b.commit().unwrap(),PointCommit::Conflict);
    assert_eq!(db.get(2).unwrap().unwrap(),b"on");
    let mut absent=db.begin_points(limits()).unwrap();assert!(absent.get(9).unwrap().is_none());absent.put(3,b"would write").unwrap();
    db.put(9,b"new").unwrap();assert_eq!(absent.commit().unwrap(),PointCommit::Conflict);assert!(db.get(3).unwrap().is_none());
    let mut blind=db.begin_points(limits()).unwrap();blind.put(1,b"stale").unwrap();db.put(1,b"later").unwrap();
    assert_eq!(blind.commit().unwrap(),PointCommit::Conflict);assert_eq!(db.get(1).unwrap().unwrap(),b"later");
    let mut tiny=db.begin_points(PointLimits{max_points:1,max_operations:2,max_write_bytes:4}).unwrap();
    tiny.put(4,b"1234").unwrap();assert!(tiny.put(4,b"12345").is_err());assert!(tiny.commit().is_err());assert!(db.get(4).unwrap().is_none());
    let mut tiny=db.begin_points(PointLimits{max_points:1,max_operations:2,max_write_bytes:4}).unwrap();
    tiny.put(4,b"1234").unwrap();assert!(tiny.get(5).is_err());assert!(tiny.commit().is_err());assert!(db.get(4).unwrap().is_none());
    let mut r=db.begin_points(limits()).unwrap();r.put(u64::MAX,b"temporary").unwrap();assert!(r.delete(u64::MAX).unwrap());r.rollback();assert!(db.get(u64::MAX).unwrap().is_none());
}
#[test]
fn raw_concurrent_increment_retry_without_lost_updates(){
    let d=tempfile::tempdir().unwrap();let db=SharedDb::new(Db::create(d.path().join("raw.atomdb"),4096).unwrap()).unwrap();
    db.put(0,&0u64.to_le_bytes()).unwrap();
    let ready=Arc::new(Barrier::new(5));let mut ts=vec![];
    for _ in 0..4{
        let s=db.clone();let b=ready.clone();ts.push(thread::spawn(move||{
            let mut conflicts=0u64;
            for i in 0..50{let mut first=true;loop{
                let mut t=s.begin_points(limits()).unwrap();let bytes=t.get(0).unwrap().unwrap();
                let n=u64::from_le_bytes(bytes.try_into().unwrap());t.put(0,&(n+1).to_le_bytes()).unwrap();
                if i==0&&first{b.wait();first=false;}
                match t.commit().unwrap(){PointCommit::Conflict=>{conflicts+=1;assert!(conflicts<5000)},PointCommit::Committed{..}=>break}
            }}
            conflicts
        }));
    }
    ready.wait();let c:u64=ts.into_iter().map(|x|x.join().unwrap()).sum();assert!(c>=3);
    assert_eq!(db.get(0).unwrap().unwrap(),200u64.to_le_bytes());println!("observed conflicts={c}, exact increments=200");
}
#[test]
fn relational_independent_points_schema_conflict_unique_and_atomic_failure(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("rel.atomdb");
    let db=SharedRelDb::new(RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap()).unwrap();
    db.sql("CREATE TABLE items(id UNSIGNED PRIMARY KEY,v TEXT); CREATE UNIQUE INDEX ux ON items(v); INSERT INTO items VALUES(1,'one'),(2,'two');",|_|Ok(())).unwrap();
    let mut a=db.begin_points(limits()).unwrap();let mut b=db.begin_points(limits()).unwrap();assert_eq!(a.base_generation(),b.base_generation());
    a.update("ITEMS",row(1,"မြန်မာ")).unwrap();b.update("items",row(2,"second")).unwrap();
    assert_eq!(a.get("items",1).unwrap(),Some(row(1,"မြန်မာ")));done(a.commit().unwrap());done(b.commit().unwrap());
    assert_eq!(db.get("items",1).unwrap(),Some(row(1,"မြန်မာ")));assert_eq!(db.get("items",2).unwrap(),Some(row(2,"second")));
    let mut first=db.begin_points(limits()).unwrap();let mut stale=db.begin_points(limits()).unwrap();
    first.update("items",row(1,"later")).unwrap();stale.update("items",row(1,"stale")).unwrap();
    done(first.commit().unwrap());assert_eq!(stale.commit().unwrap(),PointCommit::Conflict);
    let mut a=db.begin_points(limits()).unwrap();a.insert("items",row(3,"new")).unwrap();a.insert("items",row(4,"duplicate")).unwrap();
    db.sql("INSERT INTO items VALUES(5,'duplicate')",|_|Ok(())).unwrap();
    assert!(a.commit().is_err());assert!(db.get("items",3).unwrap().is_none());assert!(db.get("items",4).unwrap().is_none());
    let mut schema_stale=db.begin_points(limits()).unwrap();schema_stale.insert("items",row(8,"new")).unwrap();
    db.sql("ALTER TABLE items ADD COLUMN extra TEXT DEFAULT 'x'",|_|Ok(())).unwrap();
    assert_eq!(schema_stale.commit().unwrap(),PointCommit::Conflict);assert!(db.get("items",8).unwrap().is_none());
    let mut t=db.begin_points(limits()).unwrap();let r=Row{id:u64::MAX,values:vec![Value::Text("max".into()),Value::Text("x".into())]};
    t.insert("items",r.clone()).unwrap();assert_eq!(t.get("items",u64::MAX).unwrap(),Some(r.clone()));assert!(t.delete("items",u64::MAX).unwrap());assert!(t.get("items",u64::MAX).unwrap().is_none());t.insert("items",r.clone()).unwrap();done(t.commit().unwrap());
    assert_eq!(db.get("items",u64::MAX).unwrap(),Some(r.clone()));assert_eq!(db.check().unwrap(),(1,4));drop(db);
    let mut db=RelDb::open_encrypted(&p,b"fixture",None).unwrap();assert_eq!(db.get("items",u64::MAX).unwrap(),Some(r));assert_eq!(db.check().unwrap(),(1,4));
}
#[cfg(unix)]
#[test]
fn journaled_relational_fk_operations_replay_atomically_and_disjoint_table_commit(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("rel.atomdb");
    let db=SharedRelDb::new(RelDb::create_encrypted_journaled(&p,4096,b"fixture",None).unwrap()).unwrap();
    db.sql("CREATE TABLE parent(id UNSIGNED PRIMARY KEY,v TEXT); CREATE TABLE child(id UNSIGNED PRIMARY KEY,pid UNSIGNED REFERENCES parent(id)); CREATE TABLE other(id UNSIGNED PRIMARY KEY,v TEXT);",|_|Ok(())).unwrap();
    let mut a=db.begin_points(limits()).unwrap();let mut b=db.begin_points(limits()).unwrap();
    a.insert("parent",row(1,"parent")).unwrap();a.insert("child",Row{id:2,values:vec![Value::Unsigned(1)]}).unwrap();b.insert("other",row(3,"independent")).unwrap();
    done(b.commit().unwrap());done(a.commit().unwrap());
    let mut failed=db.begin_points(limits()).unwrap();failed.insert("other",row(4,"rollback")).unwrap();failed.delete("parent",1).unwrap();
    assert!(failed.commit().is_err());assert!(db.get("other",4).unwrap().is_none());
    let mut t=db.begin_points(limits()).unwrap();assert!(t.delete("child",2).unwrap());assert!(t.delete("parent",1).unwrap());done(t.commit().unwrap());
    assert!(db.get("child",2).unwrap().is_none());assert!(db.get("parent",1).unwrap().is_none());assert_eq!(db.check().unwrap(),(3,1));drop(db);
    let mut reopened=RelDb::open_encrypted_journaled(&p,b"fixture",None).unwrap();assert_eq!(reopened.get("other",3).unwrap(),Some(row(3,"independent")));assert_eq!(reopened.check().unwrap(),(3,1));
}
#[test]
fn relational_missing_point_and_failed_stage_cannot_publish(){
    let d=tempfile::tempdir().unwrap();let db=SharedRelDb::new(RelDb::create(d.path().join("rel.atomdb"),4096).unwrap()).unwrap();
    db.sql("CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT NOT NULL);",|_|Ok(())).unwrap();
    let mut stale=db.begin_points(limits()).unwrap();assert!(stale.get("t",10).unwrap().is_none());stale.insert("t",row(20,"x")).unwrap();
    db.sql("INSERT INTO t VALUES(10,'new')",|_|Ok(())).unwrap();assert_eq!(stale.commit().unwrap(),PointCommit::Conflict);
    assert!(db.get("t",20).unwrap().is_none());
    let mut tx=db.begin_points(limits()).unwrap();tx.insert("t",row(20,"rollback")).unwrap();let err:Result<()>=tx.insert("t",Row{id:21,values:vec![Value::Null]});assert!(matches!(err,Err(Error::Invalid(_))));
    assert!(tx.commit().is_err());assert!(db.get("t",20).unwrap().is_none());
}

#[cfg(unix)]
#[test]
fn journaled_relational_four_simultaneous_disjoint_writers_and_exact_index_reopen(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("rel-concurrent.atomdb");
    let db=SharedRelDb::new(RelDb::create_encrypted_journaled(&p,4096,b"fixture",None).unwrap()).unwrap();
    db.sql("CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT); CREATE UNIQUE INDEX ux ON t(v);",|_|Ok(())).unwrap();
    let barrier=Arc::new(Barrier::new(5));let mut threads=vec![];
    for w in 0..4u64{let shared=db.clone();let barrier=barrier.clone();threads.push(thread::spawn(move||{
        let mut tx=shared.begin_points(limits()).unwrap();let base=tx.base_generation();
        for i in 0..50u64{let k=w*50+i;tx.insert("t",row(k,&format!("မြန်မာ-{k}"))).unwrap();}
        barrier.wait();(base,done(tx.commit().unwrap()))
    }));}
    barrier.wait();let result:Vec<_>=threads.into_iter().map(|t|t.join().unwrap()).collect();
    assert!(result.iter().all(|x|x.0==result[0].0));
    assert_eq!(db.check().unwrap(),(1,200));drop(db);
    let mut db=RelDb::open_encrypted_journaled(&p,b"fixture",None).unwrap();
    for k in 0..200u64{let value=format!("မြန်မာ-{k}");assert_eq!(db.get("t",k).unwrap(),Some(row(k,&value)));}
    assert_eq!(db.check().unwrap(),(1,200));let s=SharedRelDb::new(db).unwrap();
    let snap=s.snapshot().unwrap();for k in 0..200u64{assert_eq!(snap.lookup_unique("t","v",&Value::Text(format!("မြန်မာ-{k}"))).unwrap().unwrap().id,k);}
}

#[test]
fn deterministic_readset_serial_order_model_and_zero_byte_distinction(){
    let d=tempfile::tempdir().unwrap();let db=SharedDb::new(Db::create(d.path().join("model.atomdb"),4096).unwrap()).unwrap();
    let mut actual=std::collections::BTreeMap::<u64,Vec<u8>>::new();let mut seed=0xc001bac0deu64;
    let mut rand=||{seed^=seed<<13;seed^=seed>>7;seed^=seed<<17;seed};
    for _ in 0..64{
        let initial=actual.clone();let mut pending=vec![];
        for _ in 0..4{
            let mut t=db.begin_points(limits()).unwrap();let mut observed=std::collections::BTreeSet::new();
            let mut writes=std::collections::BTreeMap::<u64,Option<Vec<u8>>>::new();
            for _ in 0..6{let key=rand()%32;observed.insert(key);match rand()%3{
                0=>{let expected=writes.get(&key).cloned().unwrap_or_else(||initial.get(&key).cloned());assert_eq!(t.get(key).unwrap(),expected);},
                1=>{let value=vec![(rand()%5)as u8; (rand()%5)as usize];t.put(key,&value).unwrap();writes.insert(key,Some(value));},
                _=>{let expected=writes.get(&key).cloned().unwrap_or_else(||initial.get(&key).cloned());assert_eq!(t.delete(key).unwrap(),expected.is_some());writes.insert(key,None);}
            }}
            pending.push((t,observed,writes));
        }
        for (t,observed,writes) in pending{
            let conflict=observed.iter().any(|k|initial.get(k)!=actual.get(k));
            let res=t.commit().unwrap();assert_eq!(matches!(res,PointCommit::Conflict),conflict);
            if !conflict{for (k,v) in writes{match v{Some(b)=>{actual.insert(k,b);},None=>{actual.remove(&k);}}}}
        }
        for k in 0..32{assert_eq!(db.get(k).unwrap(),actual.get(&k).cloned());}
    }
    assert_eq!(db.check().unwrap(),actual.len() as u64);
    assert!(db.begin_points(PointLimits{max_points:0,..limits()}).is_err());
}

#[test]
fn owner_aggregate_admission_budget_released_on_all_exit_paths(){
    use atomdb::snapshot::PointOwnerLimits;
    let d=tempfile::tempdir().unwrap();let db=SharedDb::new_with_point_budget(Db::create(d.path().join("budget.atomdb"),4096).unwrap(),PointOwnerLimits{max_transactions:2,max_reserved_write_bytes:16}).unwrap();
    let cap=PointLimits{max_points:2,max_operations:2,max_write_bytes:8};
    let a=db.begin_points(cap).unwrap();let other=db.clone();let mut b=other.begin_points(cap).unwrap();
    assert!(db.begin_points(cap).is_err());
    assert!(b.put(1,b"more than eight bytes").is_err());assert!(b.commit().is_err()); // release failed commit
    let c=other.begin_points(cap).unwrap();assert!(db.begin_points(cap).is_err());
    a.rollback();let c2=db.begin_points(cap).unwrap();drop(c);done(c2.commit().unwrap());
    let large=PointLimits{max_points:1,max_operations:1,max_write_bytes:16};let t=db.begin_points(large).unwrap();
    assert!(db.begin_points(cap).is_err());drop(t);
    assert!(db.begin_points(large).is_ok());
    let rel=SharedRelDb::new_with_point_budget(RelDb::create(d.path().join("rel-budget.atomdb"),4096).unwrap(),PointOwnerLimits{max_transactions:1,max_reserved_write_bytes:8}).unwrap();
    let a=rel.begin_points(cap).unwrap();assert!(rel.clone().begin_points(cap).is_err());drop(a);assert!(rel.begin_points(cap).is_ok());
}
