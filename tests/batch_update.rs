//! Native and SQL point-update batching regressions. No database format changes.
use atomdb::{Error,relational::{RelDb,Row,Value},sql::{self,QueryControl,Event},snapshot::SharedRelDb};
use std::sync::{Arc,atomic::{AtomicBool,Ordering}};
fn script(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
fn row(id:u64,v:i64)->Row{Row{id,values:vec![Value::Integer(v)]}}
fn blob(id:u64,v:Vec<u8>)->Row{Row{id,values:vec![Value::Blob(v)]}}
#[test]
fn exact_bounded_batch_duplicates_empty_and_snapshot(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("db");
    let mut db=RelDb::create_encrypted(&p,4096,b"test storage",None).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v INTEGER NOT NULL CHECK(v>=0));");
    {let mut tx=db.transaction().unwrap();tx.bulk_insert_sorted("t",(0..5000).map(|id|Ok(row(id,id as i64)))).unwrap();tx.commit().unwrap();}
    let initial=db.stats().unwrap();
    {let mut tx=db.transaction().unwrap();assert_eq!(tx.update_many("t",std::iter::empty()).unwrap(),0);tx.commit().unwrap();}
    assert_eq!(db.stats().unwrap().generation,initial.generation);
    // Small dirty-page budget forces physical materialization within a batch.
    db.configure_buffers(64*1024,16*1024).unwrap();
    let shared=SharedRelDb::new(db).unwrap();
    let old=shared.snapshot().unwrap();
    shared.write(|tx|{
        assert_eq!(tx.update_many("t",(0..5000).rev().map(|id|Ok(row(id,10000+id as i64))))?,5000);
        assert_eq!(tx.update_many("t",[Ok(row(1,1)),Ok(row(1,999))])?,2);
        assert_eq!(tx.get("t",1)?,Some(row(1,999)));
        Ok(())
    }).unwrap();
    assert_eq!(old.get("t",1).unwrap(),Some(row(1,1)));
    assert_eq!(old.get("t",4999).unwrap(),Some(row(4999,4999)));
    assert_eq!(shared.get("t",1).unwrap(),Some(row(1,999)));
    assert_eq!(shared.check().unwrap(),(1,5000));drop(old);drop(shared);
    let mut db=RelDb::open_encrypted(&p,b"test storage",None).unwrap();
    let mut count=0u64;db.scan("t",0,u64::MAX,|r|{assert_eq!(r,row(count,if count==1{999}else{10000+count as i64}));count+=1;Ok(true)}).unwrap();assert_eq!(count,5000);
}
#[test]
fn atomic_failures_foreign_checks_index_fallback_and_iterator(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("db");
    let mut db=RelDb::create(&p,4096).unwrap();
    script(&mut db,"CREATE TABLE p(id UNSIGNED PRIMARY KEY,v TEXT); CREATE TABLE c(id UNSIGNED PRIMARY KEY,pid UNSIGNED REFERENCES p(id),n INTEGER NOT NULL CHECK(n>=0)); INSERT INTO p VALUES(1,'one'),(2,'two'); INSERT INTO c VALUES(1,1,5),(2,1,6); CREATE TABLE idx(id UNSIGNED PRIMARY KEY,n INTEGER NOT NULL); CREATE UNIQUE INDEX ix ON idx(n); INSERT INTO idx VALUES(1,1),(2,2);");
    let c=|id,pid,n|Row{id,values:vec![Value::Unsigned(pid),Value::Integer(n)]};
    let g=db.stats().unwrap().generation;
    // Each case changes row 1 provisionally, then fails; complete rollback.
    for bad in [Ok(c(99,1,7)),Ok(c(2,99,7)),Ok(c(2,1,-1)),
        Ok(Row{id:2,values:vec![Value::Text("bad".into()),Value::Integer(7)]}),Err(Error::Invalid("iterator error"))]{
        let mut tx=db.transaction().unwrap();
        assert!(tx.update_many("c",[Ok(c(1,2,11)),bad]).is_err());
        assert!(tx.commit().is_err());
        assert_eq!(db.stats().unwrap().generation,g);
        assert_eq!(db.get("c",1).unwrap(),Some(c(1,1,5)));
    }
    {let mut tx=db.transaction().unwrap();tx.update_many("c",[Ok(c(1,2,7)),Ok(c(2,2,8)),Ok(c(1,2,9))]).unwrap();tx.commit().unwrap();}
    assert_eq!(db.get("c",1).unwrap(),Some(c(1,2,9)));
    script(&mut db,"DELETE FROM p WHERE id=1");
    // A previous successful reference may never be reused after parent deletion.
    {let mut tx=db.transaction().unwrap();assert!(tx.update_many("c",[Ok(c(1,2,10)),Ok(c(2,1,11))]).is_err());assert!(tx.commit().is_err());}
    let g=db.stats().unwrap().generation;
    {let mut tx=db.transaction().unwrap();assert!(tx.update_many("idx",[Ok(row(1,5)),Ok(row(2,5))]).is_err());assert!(tx.commit().is_err());}
    assert_eq!(db.stats().unwrap().generation,g);
    assert_eq!(db.get("idx",1).unwrap(),Some(row(1,1)));
    {let mut tx=db.transaction().unwrap();tx.update_many("idx",[Ok(row(1,5)),Ok(row(2,6))]).unwrap();tx.commit().unwrap();}
    assert_eq!(db.get("idx",2).unwrap(),Some(row(2,6)));assert_eq!(db.check().unwrap(),(3,5));
    drop(db);assert_eq!(RelDb::open(&p).unwrap().check().unwrap(),(3,5));
}
#[test]
fn savepoint_overflow_and_native_batch_rollback(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("db");
    let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
    script(&mut db,"CREATE TABLE b(id UNSIGNED PRIMARY KEY,v BLOB)");
    let old=vec![0x11;512*1024];let big=vec![0xab;768*1024];let kept=vec![0x34;640*1024];
    let mut tx=db.transaction().unwrap();tx.insert_many("b",[Ok(blob(1,old.clone())),Ok(blob(2,old.clone()))]).unwrap();
    tx.savepoint("before").unwrap();tx.update_many("b",[Ok(blob(1,big.clone())),Ok(blob(2,big))]).unwrap();tx.rollback_to_savepoint("before").unwrap();
    assert_eq!(tx.get("b",1).unwrap(),Some(blob(1,old.clone())));
    tx.update_many("b",[Ok(blob(2,kept.clone()))]).unwrap();tx.commit().unwrap();drop(db);
    let mut db=RelDb::open_encrypted(&p,b"fixture",None).unwrap();
    assert_eq!(db.get("b",1).unwrap(),Some(blob(1,old)));assert_eq!(db.get("b",2).unwrap(),Some(blob(2,kept)));assert_eq!(db.check().unwrap(),(1,2));
}
#[test]
fn sql_group_boundaries_order_work_and_callback_failure(){
    let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("db"),4096).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v INTEGER NOT NULL CHECK(v>=0),w TEXT); CREATE TABLE other(id UNSIGNED PRIMARY KEY,v INTEGER); INSERT INTO t VALUES(1,1,'old'),(2,2,'old'); INSERT INTO other VALUES(1,0);");
    let mut events=vec![];
    sql::execute_script(&mut db,"BEGIN; UPDATE t SET v=5 WHERE id=1; UPDATE t SET w='မြန်မာ' WHERE id=1; SELECT v,w FROM t WHERE id=1; SAVEPOINT s; UPDATE t SET v=7 WHERE id=1; UPDATE t SET v=8 WHERE id=2; ROLLBACK TO s; UPDATE other SET v=3 WHERE id=1; UPDATE t SET v=9 WHERE id=2; UPDATE t SET w='kept' WHERE id=2; COMMIT;",
        |e|{events.push(e);Ok(())}).unwrap();
    let selected=events.iter().find_map(|e|if let Event::Row(r)=e{Some(r.clone())}else{None}).unwrap();
    assert_eq!(selected,vec![Value::Integer(5),Value::Text("မြန်မာ".into())]);
    assert_eq!(events.iter().filter(|e|matches!(e,Event::Affected(1))).count(),7);
    assert_eq!(db.get("t",1).unwrap().unwrap().values,vec![Value::Integer(5),Value::Text("မြန်မာ".into())]);
    assert_eq!(db.get("t",2).unwrap().unwrap().values,vec![Value::Integer(9),Value::Text("kept".into())]);
    assert_eq!(db.get("other",1).unwrap(),Some(row(1,3)));
    let generation=db.stats().unwrap().generation;
    let q="UPDATE t SET v=1 WHERE id=1; UPDATE t SET v=2 WHERE id=2";
    let mut control=QueryControl::new(None,Some(1),None).unwrap();let mut affected=0;
    assert!(matches!(sql::execute_script_controlled(&mut db,q,&mut control,|e|{if matches!(e,Event::Affected(1)){affected+=1;}Ok(())}),Err(Error::Invalid("query work budget exceeded"))));
    assert_eq!(affected,1);assert_eq!(control.work(),1);
    let cancel=Arc::new(AtomicBool::new(false));let mut control=QueryControl::new(None,None,Some(cancel.clone())).unwrap();
    assert!(matches!(sql::execute_script_controlled(&mut db,q,&mut control,|e|{if matches!(e,Event::Affected(1)){cancel.store(true,Ordering::Release);}Ok(())}),Err(Error::Invalid("query cancelled"))));
    assert!(sql::execute_script(&mut db,q,|_|Err(Error::Invalid("callback refused"))).is_err());
    assert!(sql::execute_script(&mut db,"UPDATE t SET v=10 WHERE id=1; UPDATE t SET v=-1 WHERE id=1",|_|Ok(())).is_err());
    assert!(sql::execute_script(&mut db,"UPDATE t SET v=10 WHERE id=1; UPDATE t SET v=1 WHERE id=99",|_|Ok(())).is_err());
    assert_eq!(db.stats().unwrap().generation,generation);
    assert_eq!(db.get("t",1).unwrap().unwrap().values[0],Value::Integer(5));
    // Indexed same-table run remains correct and atomic on sequential conflicts.
    script(&mut db,"CREATE UNIQUE INDEX ix ON other(v); INSERT INTO other VALUES(2,5)");
    assert!(sql::execute_script(&mut db,"UPDATE other SET v=9 WHERE id=1; UPDATE other SET v=9 WHERE id=2",|_|Ok(())).is_err());
    assert_eq!(db.get("other",1).unwrap(),Some(row(1,3)));
    assert_eq!(db.check().unwrap(),(2,4));
}
#[cfg(unix)]
#[test]
fn encrypted_archive_batch_recovery_and_failed_update_keeps_checkpoint(){
    use atomdb::pitr;
    let d=tempfile::tempdir().unwrap();let p=d.path().join("source");let archive=d.path().join("archive");
    let key=[0x9a;32];let pw=b"test storage";let outpw=b"test output";
    let mut db=RelDb::create_encrypted_journaled(&p,4096,pw,None).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v INTEGER NOT NULL);");
    {let mut tx=db.transaction().unwrap();tx.bulk_insert_sorted("t",(0..2000).map(|id|Ok(row(id,id as i64)))).unwrap();tx.commit().unwrap();}
    let base=pitr::create_relational_archive(&mut db,&archive,&key).unwrap();
    let mut tx=db.transaction().unwrap();assert_eq!(tx.update_many("t",(0..1000).map(|id|Ok(row(id,2000+id as i64)))).unwrap(),1000);tx.commit().unwrap();
    let head=pitr::relational_checkpoint(&db).unwrap();
    {let mut tx=db.transaction().unwrap();assert!(tx.update_many("t",[Ok(row(1,9999)),Ok(row(9999,0))]).is_err());assert!(tx.commit().is_err());}
    assert_eq!(pitr::relational_checkpoint(&db).unwrap(),head);
    let bundle=d.path().join("bundle");let replica=d.path().join("replica");let limit=64*1024*1024;
    pitr::export_relational_archive_bundle(&db,&bundle,None,head,limit).unwrap();pitr::import_archive_bundle(&replica,&bundle,&key,None,head,limit).unwrap();
    drop(db);
    for(point,updated)in [(base,false),(head,true)]{
        let out=d.path().join(format!("out-{}",point.generation));pitr::recover(&replica,&out,point.generation,&key,Some(head),outpw,None).unwrap();
        let mut out=RelDb::open_encrypted(out,outpw,None).unwrap();
        let mut count=0u64;out.scan("t",0,u64::MAX,|r|{assert_eq!(r,row(count,count as i64+if updated&&count<1000{2000}else{0}));count+=1;Ok(true)}).unwrap();assert_eq!(count,2000);assert_eq!(out.check().unwrap(),(1,2000));
    }
}

#[test]
fn native_and_sql_batches_reduce_real_file_growth_equivalent_to_row_updates(){
    let d=tempfile::tempdir().unwrap();
    let n=20000u64;let updates=2000u64;
    let make=|name:&str| {
        let mut db=RelDb::create(d.path().join(name),4096).unwrap();
        script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v INTEGER NOT NULL)");
        let mut tx=db.transaction().unwrap();tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(row(id,id as i64)))).unwrap();tx.commit().unwrap();db
    };
    let mut old=make("row");let mut native=make("native");let mut sql_db=make("sql");
    let initial=old.stats().unwrap().physical_file_bytes;
    assert_eq!(native.stats().unwrap().physical_file_bytes,initial);
    assert_eq!(sql_db.stats().unwrap().physical_file_bytes,initial);
    {let mut tx=old.transaction().unwrap();for id in 0..updates{tx.update("t",row(id,30000+id as i64)).unwrap();}tx.commit().unwrap();}
    {let mut tx=native.transaction().unwrap();tx.update_many("t",(0..updates).map(|id|Ok(row(id,30000+id as i64)))).unwrap();tx.commit().unwrap();}
    let sql=(0..updates).map(|id|format!("UPDATE t SET v={} WHERE id={id};",30000+id)).collect::<String>();
    let mut affected=0;sql::execute_script(&mut sql_db,&sql,|e|{if matches!(e,Event::Affected(1)){affected+=1;}Ok(())}).unwrap();
    assert_eq!(affected,updates);
    let row_delta=old.stats().unwrap().physical_file_bytes-initial;
    let native_delta=native.stats().unwrap().physical_file_bytes-initial;
    let sql_delta=sql_db.stats().unwrap().physical_file_bytes-initial;
    assert!(native_delta<row_delta/5 && sql_delta<row_delta/5,"row={row_delta} native={native_delta} sql={sql_delta}");
    for db in [&mut old,&mut native,&mut sql_db]{
        let mut count=0u64;db.scan("t",0,u64::MAX,|r|{assert_eq!(r,row(count,count as i64+if count<updates{30000}else{0}));count+=1;Ok(true)}).unwrap();
        assert_eq!(count,n);assert_eq!(db.check().unwrap(),(1,n));
    }
    println!("verified physical growth: row={row_delta}, native_batch={native_delta}, SQL_batch={sql_delta}");
}
