use atomdb::{Db,relational::{RelDb,Row,Value},snapshot::{PointCommit,PointLimits,RangeLimits,PointOwnerLimits,SharedDb,SharedRelDb}};
use std::{collections::BTreeMap,sync::{Arc,Barrier},thread};
fn committed(c:PointCommit){assert!(matches!(c,PointCommit::Committed{..}));}
fn row(id:u64,s:&str)->Row{Row{id,values:vec![Value::Text(s.into())]}}
fn limits()->(PointLimits,RangeLimits){(PointLimits::default(),RangeLimits::default())}
#[test]
fn empty_range_phantom_and_outside_range_nonconflict(){
    let d=tempfile::tempdir().unwrap();let db=SharedDb::new(Db::create(d.path().join("raw"),4096).unwrap()).unwrap();let (p,r)=limits();
    let mut a=db.begin_ranges(p,r).unwrap();assert!(a.read_range(10,20).unwrap().is_empty());
    a.put(1,b"must not publish").unwrap();db.put(15,b"phantom").unwrap();
    assert_eq!(a.commit().unwrap(),PointCommit::Conflict);assert!(db.get(1).unwrap().is_none());
    let mut b=db.begin_ranges(p,r).unwrap();assert_eq!(b.read_range(10,20).unwrap(),vec![(15,b"phantom".to_vec())]);
    b.put(1,b"commit").unwrap();db.put(21,b"unrelated").unwrap();
    committed(b.commit().unwrap());assert_eq!(db.get(1).unwrap().unwrap(),b"commit");
    let mut c=db.begin_ranges(p,r).unwrap();c.read_range(42,42).unwrap();db.put(42,b"").unwrap();assert_eq!(c.commit().unwrap(),PointCommit::Conflict);
}
#[test]
fn raw_read_your_writes_boundaries_and_exact_update_delete_conflict(){
    let d=tempfile::tempdir().unwrap();let db=SharedDb::new(Db::create(d.path().join("raw"),4096).unwrap()).unwrap();let (p,r)=limits();
    db.put(0,b"zero").unwrap();db.put(2,b"two").unwrap();db.put(u64::MAX,b"max").unwrap();
    let mut t=db.begin_ranges(p,r).unwrap();t.delete(0).unwrap();t.put(1,b"staged").unwrap();t.put(2,b"").unwrap();
    assert_eq!(t.read_range(0,2).unwrap(),vec![(1,b"staged".to_vec()),(2,vec![])]);
    assert_eq!(t.read_range(u64::MAX,u64::MAX).unwrap(),vec![(u64::MAX,b"max".to_vec())]);committed(t.commit().unwrap());
    let mut a=db.begin_ranges(p,r).unwrap();a.read_range(0,2).unwrap();a.put(3,b"no").unwrap();db.put(2,b"new").unwrap();
    assert_eq!(a.commit().unwrap(),PointCommit::Conflict);assert!(db.get(3).unwrap().is_none());
    let mut b=db.begin_ranges(p,r).unwrap();b.read_range(u64::MAX,u64::MAX).unwrap();db.delete(u64::MAX).unwrap();
    assert_eq!(b.commit().unwrap(),PointCommit::Conflict);
}
#[test]
fn raw_range_write_skew_rejected_with_concurrent_disjoint_write_keys(){
    let d=tempfile::tempdir().unwrap();let db=SharedDb::new(Db::create_encrypted(d.path().join("raw"),4096,b"fixture",None).unwrap()).unwrap();
    let b=Arc::new(Barrier::new(3));let mut ts=vec![];
    for k in [100,101]{let db=db.clone();let b=b.clone();ts.push(thread::spawn(move||{
        let (p,r)=limits();let mut t=db.begin_ranges(p,r).unwrap();assert!(t.read_range(100,101).unwrap().is_empty());
        t.put(k,b"only one reservation").unwrap();b.wait();t.commit().unwrap()
    }));}
    b.wait();let c:Vec<_>=ts.into_iter().map(|t|t.join().unwrap()).collect();
    assert_eq!(c.iter().filter(|v|matches!(v,PointCommit::Committed{..})).count(),1);
    assert_eq!(c.iter().filter(|v|**v==PointCommit::Conflict).count(),1);assert_eq!(db.check().unwrap(),1);
}
#[test]
fn raw_multi_page_and_large_batch_exact_comparison(){
    let d=tempfile::tempdir().unwrap();let db=SharedDb::new(Db::create_encrypted(d.path().join("raw"),4096,b"fixture",None).unwrap()).unwrap();
    db.write(|t|{for k in 0..800u64{t.put(k,&k.to_le_bytes())?;}Ok(())}).unwrap();
    let (p,r)=limits();let mut t=db.begin_ranges(p,r).unwrap();let rows=t.read_range(10,789).unwrap();assert_eq!(rows.len(),780);
    for (i,(k,v)) in rows.into_iter().enumerate(){assert_eq!(k,10+i as u64);assert_eq!(v,k.to_le_bytes());}
    t.put(900,b"outside").unwrap();db.put(799,b"unrelated").unwrap();committed(t.commit().unwrap());
    let mut t=db.begin_ranges(p,r).unwrap();assert_eq!(t.read_range(10,789).unwrap().len(),780);db.put(780,b"late next page").unwrap();
    assert_eq!(t.commit().unwrap(),PointCommit::Conflict);
    // Native snapshot batch cap is 16 MiB; two 9 MiB values require two batches.
    let data=vec![0x52;9*1024*1024];db.put(1000,&data).unwrap();db.put(1001,&data).unwrap();
    let r=RangeLimits{max_ranges:2,max_rows:4,max_read_bytes:32*1024*1024};
    let mut t=db.begin_ranges(p,r).unwrap();let rows=t.read_range(1000,1001).unwrap();assert_eq!(rows.len(),2);assert!(rows.iter().all(|(_,v)|v==&data));drop(rows);
    db.put(999,b"outside large interval").unwrap();committed(t.commit().unwrap());
    let mut t=db.begin_ranges(p,r).unwrap();assert_eq!(t.read_range(1000,1001).unwrap().len(),2);db.delete(1001).unwrap();
    assert_eq!(t.commit().unwrap(),PointCommit::Conflict);
}
#[test]
fn range_resource_budget_and_owner_reservation_release(){
    let d=tempfile::tempdir().unwrap();let db=SharedDb::new_with_point_budget(Db::create(d.path().join("raw"),4096).unwrap(),PointOwnerLimits{max_transactions:2,max_reserved_write_bytes:32}).unwrap();
    let p=PointLimits{max_points:2,max_operations:2,max_write_bytes:8};let r=RangeLimits{max_ranges:2,max_rows:2,max_read_bytes:8};
    db.put(1,b"abcd").unwrap();db.put(2,b"efgh").unwrap();db.put(3,b"i").unwrap();
    let a=db.begin_ranges(p,r).unwrap();let mut b=db.begin_ranges(p,r).unwrap();assert!(db.begin_points(p).is_err());
    assert_eq!(b.read_range(1,2).unwrap().len(),2);b.put(5,b"staged").unwrap();
    assert!(b.read_range(3,3).is_err());assert!(b.commit().is_err());assert!(db.get(5).unwrap().is_none());drop(a);
    let mut t=db.begin_ranges(p,r).unwrap();assert!(t.read_range(9,9).unwrap().is_empty());assert!(t.read_range(10,10).unwrap().is_empty());assert!(t.read_range(11,11).is_err());t.rollback();
    let mut t=db.begin_points(p).unwrap();assert!(t.read_range(1,2).is_err());assert!(t.commit().is_err());
    let mut t=db.begin_ranges(p,r).unwrap();assert!(t.read_range(2,1).is_err());assert!(t.commit().is_err());
    let mut t=db.begin_ranges(p,r).unwrap();assert!(t.read_range(1,3).is_err());assert!(t.commit().is_err());
    assert!(db.begin_ranges(p,RangeLimits{max_ranges:0,..r}).is_err());
    let mut a=db.begin_ranges(p,r).unwrap();let b=db.begin_ranges(p,r).unwrap();assert!(db.begin_ranges(p,r).is_err());
    a.read_range(10,11).unwrap();db.put(10,b"phantom").unwrap();assert_eq!(a.commit().unwrap(),PointCommit::Conflict);
    let c=db.begin_ranges(p,r).unwrap();drop(c);drop(b);assert!(db.begin_ranges(p,r).is_ok());
}
#[test]
fn relational_range_schema_stability_and_overlay(){
    let d=tempfile::tempdir().unwrap();let db=SharedRelDb::new(RelDb::create_encrypted(d.path().join("rel"),4096,b"fixture",None).unwrap()).unwrap();
    db.sql("CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT); CREATE UNIQUE INDEX ux ON t(v); CREATE TABLE other(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO t VALUES(1,'old'),(3,'three');",|_|Ok(())).unwrap();
    let (p,r)=limits();let mut a=db.begin_ranges(p,r).unwrap();
    a.update("t",row(1,"မြန်မာ")).unwrap();a.delete("t",3).unwrap();a.insert("t",row(2,"two")).unwrap();
    assert_eq!(a.read_range("T",1,3).unwrap(),vec![row(1,"မြန်မာ"),row(2,"two")]);
    db.sql("INSERT INTO other VALUES(1,'outside')",|_|Ok(())).unwrap();committed(a.commit().unwrap());
    let mut a=db.begin_ranges(p,r).unwrap();assert!(a.read_range("t",20,30).unwrap().is_empty());a.insert("other",row(2,"no")).unwrap();
    db.sql("INSERT INTO t VALUES(25,'phantom')",|_|Ok(())).unwrap();assert_eq!(a.commit().unwrap(),PointCommit::Conflict);assert!(db.get("other",2).unwrap().is_none());
    let mut a=db.begin_ranges(p,r).unwrap();assert!(a.read_range("t",100,200).unwrap().is_empty());
    db.sql("ALTER TABLE t ADD COLUMN extra TEXT DEFAULT 'x'",|_|Ok(())).unwrap();assert_eq!(a.commit().unwrap(),PointCommit::Conflict);
    let mut a=db.begin_ranges(p,r).unwrap();assert!(a.read_range("t",100,200).unwrap().is_empty());
    db.sql("ALTER TABLE t RENAME TO newt",|_|Ok(())).unwrap();assert_eq!(a.commit().unwrap(),PointCommit::Conflict);
}
#[test]
fn relational_range_disjoint_writes_and_index_reopen(){
    let d=tempfile::tempdir().unwrap();let pth=d.path().join("rel");
    let db=SharedRelDb::new(RelDb::create_encrypted(&pth,4096,b"fixture",None).unwrap()).unwrap();
    db.sql("CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT); CREATE UNIQUE INDEX ux ON t(v);",|_|Ok(())).unwrap();
    let barrier=Arc::new(Barrier::new(5));let mut ts=vec![];
    for w in 0..4u64{
        let db=db.clone();let barrier=barrier.clone();
        ts.push(thread::spawn(move||{let(p,r)=limits();let mut t=db.begin_ranges(p,r).unwrap();
            let lo=w*100;assert!(t.read_range("t",lo,lo+99).unwrap().is_empty());
            for i in lo..lo+50{t.insert("t",row(i,&format!("မြန်မာ-{i}"))).unwrap();}
            assert_eq!(t.read_range("t",lo,lo+99).unwrap().len(),50);barrier.wait();t.commit().unwrap()
        }));
    }
    barrier.wait();for t in ts{committed(t.join().unwrap());}assert_eq!(db.check().unwrap(),(1,200));drop(db);
    let mut db=RelDb::open_encrypted(&pth,b"fixture",None).unwrap();assert_eq!(db.check().unwrap(),(1,200));
    for w in 0..4{for i in w*100..w*100+50{assert_eq!(db.get("t",i).unwrap(),Some(row(i,&format!("မြန်မာ-{i}"))));}}
    let db=SharedRelDb::new(db).unwrap();let s=db.snapshot().unwrap();
    assert_eq!(s.lookup_unique("t","v",&Value::Text("မြန်မာ-349".into())).unwrap().unwrap().id,349);
}
#[cfg(unix)]
#[test]
fn relational_range_journal_archive_and_atomic_conflict(){
    let d=tempfile::tempdir().unwrap();let pth=d.path().join("rel");let arc=d.path().join("archive");
    let key=&[0x19;32];let mut db=RelDb::create_encrypted_journaled(&pth,4096,b"fixture",None).unwrap();
    atomdb::sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT); CREATE UNIQUE INDEX ux ON t(v);",|_|Ok(())).unwrap();
    let base=atomdb::pitr::create_relational_archive(&mut db,&arc,key).unwrap();
    let owner=SharedRelDb::new(db).unwrap();let(p,r)=limits();
    let mut a=owner.begin_ranges(p,r).unwrap();let mut b=owner.begin_ranges(p,r).unwrap();
    assert!(a.read_range("t",1,9).unwrap().is_empty());assert!(b.read_range("t",1,9).unwrap().is_empty());
    a.insert("t",row(1,"one")).unwrap();b.insert("t",row(2,"two")).unwrap();
    committed(a.commit().unwrap());assert_eq!(b.commit().unwrap(),PointCommit::Conflict);
    let mut c=owner.begin_ranges(p,r).unwrap();assert!(c.read_range("t",u64::MAX,u64::MAX).unwrap().is_empty());
    c.insert("t",row(u64::MAX,"max")).unwrap();committed(c.commit().unwrap());
    let head=owner.pitr_checkpoint().unwrap();assert_eq!(head.generation,base.generation+2);drop(owner);
    let dest=d.path().join("restored");let report=atomdb::pitr::recover(&arc,&dest,head.generation,key,Some(head),b"new fixture",None).unwrap();assert_eq!(report.records,2);
    let mut reopened=RelDb::open_encrypted(&dest,b"new fixture",None).unwrap();
    assert_eq!(reopened.get("t",1).unwrap(),Some(row(1,"one")));assert_eq!(reopened.get("t",2).unwrap(),None);assert_eq!(reopened.get("t",u64::MAX).unwrap(),Some(row(u64::MAX,"max")));
    assert_eq!(reopened.check().unwrap(),(1,2));
}
#[test]
fn deterministic_range_reference_serial_model(){
    let d=tempfile::tempdir().unwrap();let db=SharedDb::new(Db::create(d.path().join("model"),4096).unwrap()).unwrap();
    let mut actual=BTreeMap::<u64,Vec<u8>>::new();let mut seed=0x123456789abcu64;let mut random=||{seed^=seed<<13;seed^=seed>>7;seed^=seed<<17;seed};
    for _ in 0..64{
        let base=actual.clone();let mut pending=Vec::new();
        for _ in 0..4{
            let(p,r)=limits();let mut t=db.begin_ranges(p,r).unwrap();let mut writes=BTreeMap::<u64,Option<Vec<u8>>>::new();let mut ranges=vec![];
            for _ in 0..4{
                let lo=random()%32;let hi=lo+(random()%6);ranges.push((lo,hi));
                let mut view=base.clone();for(k,v)in &writes{match v{Some(v)=>{view.insert(*k,v.clone());},None=>{view.remove(k);}}}
                assert_eq!(t.read_range(lo,hi).unwrap(),view.range(lo..=hi).map(|(k,v)|(*k,v.clone())).collect::<Vec<_>>());
                let k=random()%38;if random()%3==0{let _=t.delete(k).unwrap();writes.insert(k,None);}
                else{let v=vec![(random()%9)as u8;(random()%5)as usize];t.put(k,&v).unwrap();writes.insert(k,Some(v));}
            }
            pending.push((t,ranges,writes));
        }
        for (t,ranges,writes) in pending{
            let changed=ranges.iter().any(|(lo,hi)|base.range(*lo..=*hi).ne(actual.range(*lo..=*hi)))||writes.keys().any(|k|base.get(k)!=actual.get(k));
            assert_eq!(matches!(t.commit().unwrap(),PointCommit::Conflict),changed);
            if !changed{for(k,v)in writes{match v{Some(v)=>{actual.insert(k,v);},None=>{actual.remove(&k);}}}}
        }
        for k in 0..38{assert_eq!(db.get(k).unwrap(),actual.get(&k).cloned());}
    }
    assert_eq!(db.check().unwrap(),actual.len() as u64);
}
#[test]
fn relational_range_auto_high_water_preserves_staged_explicit_ids(){
    let d=tempfile::tempdir().unwrap();let db=SharedRelDb::new(RelDb::create(d.path().join("rel"),4096).unwrap()).unwrap();
    db.sql("CREATE TABLE t(id UNSIGNED PRIMARY KEY AUTOINCREMENT,v TEXT NOT NULL); INSERT INTO t(v) VALUES('first');",|_|Ok(())).unwrap();
    let(p,r)=limits();let mut t=db.begin_ranges(p,r).unwrap();
    t.insert("t",row(100,"explicit")).unwrap();
    assert_eq!(t.read_range("t",1,100).unwrap(),vec![row(1,"first"),row(100,"explicit")]);
    committed(t.commit().unwrap());
    db.sql("INSERT INTO t(v) VALUES('next')",|_|Ok(())).unwrap();
    let mut t=db.begin_ranges(p,r).unwrap();
    assert_eq!(t.read_range("t",99,101).unwrap(),vec![row(100,"explicit"),row(101,"next")]);
    committed(t.commit().unwrap());
}
