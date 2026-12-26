use atomdb::{Db,Error,relational::{RelDb,Value},snapshot::{SharedDb,SharedRelDb}};
use std::{sync::{mpsc,Barrier,Arc},thread,time::Duration};

#[test]
fn old_encrypted_snapshot_streams_between_committed_writes(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("raw.atomdb");
    let mut db=Db::create_encrypted(&p,4096,b"fixture",None).unwrap();
    let mut tx=db.transaction().unwrap();
    tx.bulk_load_sorted((0..2000u64).map(|k|Ok((k,k.to_le_bytes())))).unwrap();tx.commit().unwrap();
    db.put(u64::MAX,b"old max").unwrap();
    let shared=SharedDb::new(db).unwrap();
    let old=shared.snapshot().unwrap();let generation=old.generation();
    let (ready_tx,ready_rx)=mpsc::channel();
    let (done_tx,done_rx)=mpsc::channel();
    let writer=shared.clone();
    let t=thread::spawn(move||{
        ready_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        writer.write(|tx|{
            for k in 0..1000u64{tx.put(k,b"new")?;}
            for k in 1000..1500u64{tx.delete(k)?;}
            tx.put(2000,b"new key")?;
            tx.put(u64::MAX,b"new max")?;
            Ok(())
        }).unwrap();
        done_tx.send(()).unwrap();
    });
    let mut seen=0;
    old.scan(0,u64::MAX,|k,v|{
        if seen==0{
            ready_tx.send(()).unwrap();
            // Callback must execute without holding the owner lock.
            done_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        if k==u64::MAX{assert_eq!(v,b"old max");}
        else{assert_eq!(k,seen);assert_eq!(v,k.to_le_bytes());}
        seen+=1;Ok(true)
    }).unwrap();
    t.join().unwrap();assert_eq!(seen,2001);assert_eq!(old.record_count(),2001);
    assert_eq!(old.generation(),generation);assert_eq!(old.get(0).unwrap().unwrap(),0u64.to_le_bytes());
    let current=shared.snapshot().unwrap();assert!(current.generation()>generation);
    assert_eq!(current.record_count(),1502);
    assert_eq!(current.get(0).unwrap().unwrap(),b"new");
    assert!(current.get(1100).unwrap().is_none());
    assert_eq!(current.get(u64::MAX).unwrap().unwrap(),b"new max");
    assert_eq!(shared.check().unwrap(),1502);
    // Old snapshot owns lock even if all explicit writer owners are dropped.
    drop(shared);drop(current);assert!(Db::open_encrypted(&p,b"fixture",None).is_err());
    assert_eq!(old.get(u64::MAX).unwrap().unwrap(),b"old max");drop(old);
    assert_eq!(Db::open_encrypted(&p,b"fixture",None).unwrap().check().unwrap(),1502);
}

#[test]
fn multiple_reader_and_writer_threads_serializable_updates_rollback_and_reentry(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("counter.atomdb");
    let shared=SharedDb::new(Db::create(&p,4096).unwrap()).unwrap();
    shared.put(0,&0u64.to_le_bytes()).unwrap();let old=shared.snapshot().unwrap();
    let start=Arc::new(Barrier::new(9));let mut workers=Vec::new();
    for _ in 0..4{
        let s=shared.clone();let barrier=Arc::clone(&start);
        workers.push(thread::spawn(move||{
            barrier.wait();
            for _ in 0..50{
                s.write(|tx|{let b=tx.get(0)?.unwrap();let n=u64::from_le_bytes(b.try_into().unwrap());tx.put(0,&(n+1).to_le_bytes())}).unwrap();
            }
        }));
    }
    for _ in 0..4{
        let snap=old.clone();let barrier=Arc::clone(&start);
        workers.push(thread::spawn(move||{
            barrier.wait();
            for _ in 0..200{assert_eq!(snap.get(0).unwrap().unwrap(),0u64.to_le_bytes());}
        }));
    }
    start.wait();for t in workers{t.join().unwrap();}
    assert_eq!(shared.get(0).unwrap().unwrap(),200u64.to_le_bytes());
    let result:atomdb::Result<()>=shared.write(|tx|{
        tx.put(0,&999u64.to_le_bytes())?;
        assert!(shared.snapshot().is_err()); // no nested owner lock
        Err(Error::Invalid("fixture rollback"))
    });
    assert!(result.is_err());assert_eq!(shared.get(0).unwrap().unwrap(),200u64.to_le_bytes());
    assert_eq!(old.get(0).unwrap().unwrap(),0u64.to_le_bytes());assert_eq!(shared.check().unwrap(),1);
}

#[test]
fn relational_snapshot_preserves_schema_rows_numeric_and_text_indexes(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("rel.atomdb");
    let db=SharedRelDb::new(RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap()).unwrap();
    db.sql("CREATE TABLE words (id UNSIGNED PRIMARY KEY, number INTEGER, group_id INTEGER, word TEXT); INSERT INTO words VALUES (1,10,5,'မြန်မာ'), (2,20,5,'မြန်မာ'), (3,30,6,'other'); CREATE UNIQUE INDEX ix_number ON words(number); CREATE INDEX ix_group ON words(group_id); CREATE INDEX ix_word ON words(word);",|_|Ok(())).unwrap();
    let old=db.snapshot().unwrap();let t=old.table("words").unwrap();assert_eq!(t.indexes.len(),3);
    let old_row=old.get("words",1).unwrap().unwrap();
    let writer=db.clone();
    old.scan("words",0,u64::MAX,|r|{
        if r.id==1{
            // Raw table scan callback runs outside owner lock.
            writer.sql("UPDATE words SET number=100, group_id=8, word='new' WHERE id=1; DELETE FROM words WHERE id=2; DROP INDEX ix_number; DROP INDEX ix_group; DROP INDEX ix_word; CREATE TABLE later (id UNSIGNED PRIMARY KEY, word TEXT);",|_|Ok(()))?;
        }
        Ok(true)
    }).unwrap();
    assert_eq!(old.table_count(),1);assert_eq!(old.table("words").unwrap(),t);
    assert_eq!(old.get("words",1).unwrap().unwrap(),old_row);
    assert!(old.get("words",2).unwrap().is_some());assert!(old.table("later").is_err());
    assert_eq!(old.lookup_unique("words","number",&Value::Integer(10)).unwrap().unwrap().id,1);
    let mut posting=vec![];
    old.scan_posting_range("words","group_id",&Value::Integer(5),&Value::Integer(5),|r|{posting.push(r.id);Ok(true)}).unwrap();
    assert_eq!(posting,vec![1,2]);
    let mut text=vec![];
    old.scan_text_eq("words","word",&Value::Text("မြန်မာ".into()),|r|{
        assert!(writer.snapshot().is_err()); // indexed callback holds lock
        text.push(r.id);Ok(true)
    }).unwrap();assert_eq!(text,vec![1,2]);
    let new=db.snapshot().unwrap();assert_eq!(new.table_count(),2);assert!(new.table("words").unwrap().indexes.is_empty());
    assert!(new.get("words",2).unwrap().is_none());assert_eq!(new.get("words",1).unwrap().unwrap().values[0],Value::Integer(100));
    assert!(new.lookup_unique("words","number",&Value::Integer(10)).is_err());
    assert_eq!(db.check().unwrap(),(2,2));
    // Final notification is already resolved; cannot report a cancelled
    // mutation from a final callback error.
    db.prepared("UPDATE words SET number=? WHERE id=?", &[Value::Integer(101),Value::Unsigned(1)], |event|{
        if matches!(event,atomdb::sql::Event::Transaction(_)){Err(Error::Invalid("fixture final callback"))}else{Ok(())}
    }).unwrap();
    assert_eq!(db.get("words",1).unwrap().unwrap().values[0],Value::Integer(101));
}

#[test]
fn large_values_bounded_scan_progress_and_cancel_u64_end(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("big.atomdb");
    let s=SharedDb::new(Db::create(&p,4096).unwrap()).unwrap();
    let value=vec![7u8;10*1024*1024];
    s.write(|tx|{tx.put(0,&value)?;tx.put(1,&value)?;tx.put(u64::MAX,b"end")}).unwrap();
    let snapshot=s.snapshot().unwrap();
    let mut rows=0;
    snapshot.scan(0,u64::MAX,|_,v|{rows+=1;if rows<=2{assert_eq!(v,&value);}else{assert_eq!(v,b"end");}Ok(true)}).unwrap();
    assert_eq!(rows,3);let mut n=0;
    snapshot.scan(0,u64::MAX,|_,_|{n+=1;Ok(false)}).unwrap();assert_eq!(n,1);
    let mut count=0;snapshot.scan(u64::MAX,0,|_,_|{count+=1;Ok(true)}).unwrap();assert_eq!(count,0);
}


#[test]
fn panic_poisoned_owner_requires_drop_and_reopen_last_commit(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("panic.atomdb");
    let shared=SharedDb::new(Db::create_encrypted(&p,4096,b"fixture",None).unwrap()).unwrap();
    shared.put(1,b"committed").unwrap();let snap=shared.snapshot().unwrap();
    let writer=shared.clone();
    let t=thread::spawn(move||{
        let _:atomdb::Result<()>=writer.write(|tx|{tx.put(1,b"uncommitted")?;panic!("fixture panic")});
    });
    assert!(t.join().is_err());
    assert!(matches!(shared.get(1),Err(Error::Poisoned)));
    assert!(matches!(snap.get(1),Err(Error::Poisoned)));
    drop(shared);drop(snap);
    let mut reopened=Db::open_encrypted(&p,b"fixture",None).unwrap();
    assert_eq!(reopened.get(1).unwrap().unwrap(),b"committed");
    assert_eq!(reopened.check().unwrap(),1);
}

#[test]
fn optimistic_raw_conflict_prevents_lost_updates_and_cross_snapshot_reuse(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("optimistic.atomdb");
    let shared=SharedDb::new(Db::create_encrypted(&p,4096,b"fixture",None).unwrap()).unwrap();
    shared.put(1,&0u64.to_le_bytes()).unwrap();let old=shared.snapshot().unwrap();
    let barrier=Arc::new(Barrier::new(5));let mut threads=Vec::new();
    for _ in 0..4{
        let db=shared.clone();let start=barrier.clone();
        threads.push(thread::spawn(move||{
            let mut conflicts=0u64;
            start.wait();
            for _ in 0..50{loop{
                let s=db.snapshot().unwrap();
                let n=u64::from_le_bytes(s.get(1).unwrap().unwrap().try_into().unwrap());
                if s.commit_if_current(|tx|tx.put(1,&(n+1).to_le_bytes())).unwrap().is_some(){break;}
                conflicts+=1;
            }}
            conflicts
        }));
    }
    barrier.wait();
    let conflicts: u64=threads.into_iter().map(|t|t.join().unwrap()).sum();
    assert_eq!(old.get(1).unwrap().unwrap(),0u64.to_le_bytes());
    assert!(old.commit_if_current::<()>(|_|panic!("stale callback must not run")).unwrap().is_none());
    assert_eq!(shared.get(1).unwrap().unwrap(),200u64.to_le_bytes());
    assert_eq!(shared.check().unwrap(),1);
    println!("optimistic 4 threads 200 committed increments, conflicts={conflicts}");
    drop(old);drop(shared);
    assert_eq!(Db::open_encrypted(&p,b"fixture",None).unwrap().get(1).unwrap().unwrap(),200u64.to_le_bytes());
}

#[test]
#[cfg(unix)]
fn optimistic_relational_journal_rejects_write_skew_and_commits_atomically(){
    use atomdb::relational::Row;
    let d=tempfile::tempdir().unwrap();let p=d.path().join("skew.atomdb");
    let mut db=RelDb::create_encrypted_journaled(&p,4096,b"fixture",None).unwrap();
    atomdb::sql::execute_script(&mut db,"CREATE TABLE roster(id UNSIGNED PRIMARY KEY, active BOOLEAN NOT NULL); INSERT INTO roster VALUES(1,true),(2,true);",|_|Ok(())).unwrap();
    let shared=SharedRelDb::new(db).unwrap();
    let a=shared.snapshot().unwrap();let b=shared.snapshot().unwrap();
    for snap in [&a,&b]{assert_eq!(snap.get("roster",1).unwrap().unwrap().values[0],Value::Boolean(true));assert_eq!(snap.get("roster",2).unwrap().unwrap().values[0],Value::Boolean(true));}
    a.commit_if_current(|tx|tx.update("roster",Row{id:1,values:vec![Value::Boolean(false)]})).unwrap().unwrap();
    let stale=b.commit_if_current(|tx|tx.update("roster",Row{id:2,values:vec![Value::Boolean(false)]})).unwrap();
    assert!(stale.is_none());
    assert_eq!(b.get("roster",1).unwrap().unwrap().values[0],Value::Boolean(true));
    assert_eq!(shared.get("roster",2).unwrap().unwrap().values[0],Value::Boolean(true));
    let latest=shared.snapshot().unwrap();
    assert!(latest.commit_if_current::<()>(|tx|{tx.update("roster",Row{id:2,values:vec![Value::Boolean(false)]})?;Err(Error::Invalid("abort fixture"))}).is_err());
    drop(a);drop(b);drop(latest);drop(shared);
    let mut db=RelDb::open_encrypted_journaled(&p,b"fixture",None).unwrap();
    assert_eq!(db.get("roster",1).unwrap().unwrap().values[0],Value::Boolean(false));
    assert_eq!(db.get("roster",2).unwrap().unwrap().values[0],Value::Boolean(true));
    assert_eq!(db.check().unwrap(),(1,2));
}
