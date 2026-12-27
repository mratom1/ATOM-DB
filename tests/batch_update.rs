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

#[test]
fn indexed_runs_preserve_sequential_keys_callback_savepoint_and_fk(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("batch-index");let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
 script(&mut db,"CREATE TABLE p(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO p VALUES(1,'p'),(2,'q'); CREATE TABLE t(id UNSIGNED PRIMARY KEY,n UNSIGNED,word TEXT,pid UNSIGNED REFERENCES p(id),active BOOLEAN); INSERT INTO t VALUES(1,1,'old',1,true),(2,2,'two',2,true); CREATE UNIQUE INDEX iu ON t(n); CREATE INDEX it ON t(word); CREATE INDEX ic ON t(word,n); CREATE FULLTEXT INDEX ift ON t(word); CREATE INDEX ip ON t(pid) WHERE active=true;");
 let mut affected=0;let mut actual=Vec::new();
 sql::execute_script(&mut db,"BEGIN; UPDATE t SET n=3,word='new' WHERE id=1; UPDATE t SET n=1,word='other' WHERE id=2; UPDATE t SET word='final',pid=2 WHERE id=1; SELECT id,n,word FROM t WHERE word='final'; SAVEPOINT s; UPDATE t SET word='rollback' WHERE id=1; UPDATE t SET active=false WHERE id=2; ROLLBACK TO s; SELECT id,n,word FROM t WHERE word='final'; COMMIT;",|e|{
  if let Event::Affected(1)=e{affected+=1;}else if let Event::Row(v)=e{actual.push(v);}
  Ok(())
 }).unwrap();
 assert_eq!(affected,5);assert_eq!(actual,vec![vec![Value::Unsigned(1),Value::Unsigned(3),Value::Text("final".into())];2]);assert_eq!(db.check().unwrap(),(2,4));
 let generation=db.stats().unwrap().generation;let old=db.get("t",1).unwrap();
 for invalid in ["UPDATE t SET n=9 WHERE id=1; UPDATE t SET n=9 WHERE id=2","UPDATE t SET word='changed' WHERE id=1; UPDATE t SET pid=99 WHERE id=2","UPDATE t SET word='changed' WHERE id=1; UPDATE t SET n=5 WHERE id=99"]{
  assert!(sql::execute_script(&mut db,invalid,|_|Ok(())).is_err());
  assert_eq!(db.stats().unwrap().generation,generation);assert_eq!(db.get("t",1).unwrap(),old);
 }
 let mut work=QueryControl::new(None,Some(1),None).unwrap();let mut calls=0;
 assert!(sql::execute_script_controlled(&mut db,"UPDATE t SET n=4 WHERE id=1; UPDATE t SET n=5 WHERE id=2",&mut work,|e|{if matches!(e,Event::Affected(1)){calls+=1;}Ok(())}).is_err());assert_eq!(calls,1);
 assert!(sql::execute_script(&mut db,"UPDATE t SET n=4 WHERE id=1; UPDATE t SET n=5 WHERE id=2",|_|Err(Error::Invalid("callback refused"))).is_err());
 assert_eq!(db.stats().unwrap().generation,generation);assert_eq!(db.get("t",1).unwrap(),old);assert_eq!(db.check().unwrap(),(2,4));
 drop(db);let mut db=RelDb::open_encrypted(&p,b"fixture",None).unwrap();assert_eq!(db.get("t",1).unwrap(),old);assert_eq!(db.check().unwrap(),(2,4));
}

#[test]
fn indexed_native_and_sql_runs_save_one_catalog_descriptor_and_reduce_growth(){
 let d=tempfile::tempdir().unwrap();let n=5000u64;let updates=200u64;let base=d.path().join("base");
 let mut db=RelDb::create(&base,4096).unwrap();
 script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n UNSIGNED,word TEXT)");
 let row=|id:u64,updated:bool|Row{id,values:vec![Value::Unsigned(if updated{id+20000}else{id}),Value::Text(if updated{"changed".into()}else{format!("word{}",id%20)})]};
 let mut tx=db.transaction().unwrap();tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(row(id,false)))).unwrap();tx.commit().unwrap();
 script(&mut db,"CREATE UNIQUE INDEX iu ON t(n); CREATE INDEX iw ON t(word); CREATE INDEX ic ON t(word,n); CREATE FULLTEXT INDEX ift ON t(word);");assert_eq!(db.check().unwrap(),(1,n));drop(db);
 let mut results=vec![];
 for name in ["row","native","sql"]{
  let p=d.path().join(name);std::fs::copy(&base,&p).unwrap();let mut db=RelDb::open(&p).unwrap();let before=db.stats().unwrap().physical_file_bytes;
  if name=="sql"{
   let commands=(0..updates).map(|id|format!("UPDATE t SET n={},word='changed' WHERE id={id};",id+20000)).collect::<String>();
   let mut affected=0;sql::execute_script(&mut db,&commands,|e|{if matches!(e,Event::Affected(1)){affected+=1;}Ok(())}).unwrap();assert_eq!(affected,updates);
  }else{
   let mut tx=db.transaction().unwrap();
   if name=="row"{for id in 0..updates{tx.update("t",row(id,true)).unwrap();}}
   else{assert_eq!(tx.update_many("t",(0..updates).map(|id|Ok(row(id,true)))).unwrap(),updates);}
   tx.commit().unwrap();
  }
  results.push(db.stats().unwrap().physical_file_bytes-before);assert_eq!(db.check().unwrap(),(1,n));
  let mut seen=0;db.scan("t",0,u64::MAX,|r|{assert_eq!(r,row(seen,seen<updates));seen+=1;Ok(true)}).unwrap();assert_eq!(seen,n);drop(db);
 }
 assert!(results[1]<results[0]&&results[2]<results[0],"row/native/sql={results:?}");
 println!("indexed catalog growth: per-row={} native-run={} SQL-run={}",results[0],results[1],results[2]);
}
#[cfg(unix)]
#[test]
fn indexed_update_run_pitr_recovery_and_failed_conflict_preserves_archive(){
 use atomdb::pitr;
 let dir=tempfile::tempdir().unwrap();let p=dir.path().join("source");let arc=dir.path().join("archive");let key=[0x73;32];let pw=b"journal fixture";
 let mut d=RelDb::create_encrypted_journaled(&p,4096,pw,None).unwrap();
 script(&mut d,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n UNSIGNED,word TEXT); INSERT INTO t VALUES (1,1,'old'),(2,2,'other'),(3,3,'old'); CREATE UNIQUE INDEX iu ON t(n); CREATE INDEX iw ON t(word); CREATE INDEX ic ON t(word,n); CREATE FULLTEXT INDEX ift ON t(word);");
 let old=pitr::create_relational_archive(&mut d,&arc,&key).unwrap();
 script(&mut d,"BEGIN; UPDATE t SET n=4,word='new' WHERE id=1; UPDATE t SET n=1,word='new' WHERE id=2; UPDATE t SET word='final' WHERE id=1; COMMIT;");
 let head=pitr::relational_checkpoint(&d).unwrap();assert!(head.generation>old.generation);
 assert!(sql::execute_script(&mut d,"UPDATE t SET n=8 WHERE id=1; UPDATE t SET n=8 WHERE id=3",|_|Ok(())).is_err());
 assert_eq!(pitr::relational_checkpoint(&d).unwrap(),head);assert_eq!(d.check().unwrap(),(1,3));drop(d);
 for (point,expected) in [(old,vec![Value::Unsigned(1),Value::Text("old".into())]),(head,vec![Value::Unsigned(4),Value::Text("final".into())])]{
  let out=dir.path().join(format!("out-{}",point.generation));pitr::recover(&arc,&out,point.generation,&key,Some(head),b"recovered",None).unwrap();
  let mut d=RelDb::open_encrypted(&out,b"recovered",None).unwrap();assert_eq!(d.check().unwrap(),(1,3));assert_eq!(d.get("t",1).unwrap().unwrap().values,expected);
  let mut found=Vec::new();sql::execute_script(&mut d,if point.generation==old.generation{"SELECT id FROM t WHERE word='old'"}else{"SELECT id FROM t WHERE word='final'"},|e|{if let Event::Row(v)=e{found.push(v);}Ok(())}).unwrap();
  assert_eq!(found,if point.generation==old.generation{vec![vec![Value::Unsigned(1)],vec![Value::Unsigned(3)]]}else{vec![vec![Value::Unsigned(1)]]});
 }
}
#[test]
fn indexed_update_run_shared_snapshot_keeps_previous_indexed_rows(){
 let dir=tempfile::tempdir().unwrap();let mut d=RelDb::create_encrypted(dir.path().join("s"),4096,b"fixture",None).unwrap();
 script(&mut d,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n UNSIGNED,word TEXT); INSERT INTO t VALUES(1,1,'old'),(2,2,'two'); CREATE UNIQUE INDEX iu ON t(n);CREATE INDEX iw ON t(word);");
 let shared=SharedRelDb::new(d).unwrap();let old=shared.snapshot().unwrap();
 shared.write(|tx|{tx.update_many("t",[Ok(Row{id:1,values:vec![Value::Unsigned(3),Value::Text("new".into())]}),Ok(Row{id:2,values:vec![Value::Unsigned(1),Value::Text("new".into())]})])?;Ok(())}).unwrap();
 assert_eq!(old.get("t",1).unwrap().unwrap().values,vec![Value::Unsigned(1),Value::Text("old".into())]);
 assert_eq!(shared.get("t",1).unwrap().unwrap().values,vec![Value::Unsigned(3),Value::Text("new".into())]);assert_eq!(shared.check().unwrap(),(1,2));
}

#[test]
fn indexed_insert_delete_runs_auto_defaults_fk_and_boundaries(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("dml");let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
 script(&mut db,"CREATE TABLE p(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO p VALUES(1,'one'),(2,'two'); CREATE TABLE t(id UNSIGNED PRIMARY KEY AUTOINCREMENT,v TEXT NOT NULL,n INTEGER DEFAULT 7,pid UNSIGNED REFERENCES p(id)); CREATE UNIQUE INDEX iu ON t(v); CREATE INDEX inum ON t(n); CREATE FULLTEXT INDEX ft ON t(v); CREATE TABLE c(id UNSIGNED PRIMARY KEY,child UNSIGNED REFERENCES t(id));");
 let mut affected=Vec::new();
 sql::execute_script(&mut db,"INSERT INTO t(v,pid) VALUES('a',1),('b',2); INSERT INTO t(id,v,n,pid) VALUES(100,'c',8,1),(DEFAULT,'d',DEFAULT,2); INSERT INTO t(v,pid) VALUES('e',1);",|e|{if let Event::Affected(n)=e{affected.push(n);}Ok(())}).unwrap();
 assert_eq!(affected,vec![2,2,1]);assert_eq!(db.get("t",101).unwrap().unwrap().values[1],Value::Integer(7));
 assert!(db.get("t",102).unwrap().is_some());
 script(&mut db,"INSERT INTO c VALUES(1,100)");
 let generation=db.stats().unwrap().generation;
 for bad in ["INSERT INTO t(v,pid) VALUES('f',1); INSERT INTO t(v,pid) VALUES('a',1)", "INSERT INTO t(v,pid) VALUES('f',1); INSERT INTO t(v,pid) VALUES('g',99)", "DELETE FROM t WHERE id=1; DELETE FROM t WHERE id=100"] {
  assert!(sql::execute_script(&mut db,bad,|_|Ok(())).is_err());assert_eq!(db.stats().unwrap().generation,generation);
 }
 let mut tx=db.transaction().unwrap();
 assert!(tx.insert_many("t",[Ok(Row{id:103,values:vec![Value::Text("f".into()),Value::Integer(7),Value::Unsigned(1)]}),Err(Error::Invalid("iterator failed"))]).is_err());assert!(tx.commit().is_err());
 assert!(db.get("t",103).unwrap().is_none());
 let mut events=Vec::new();
 sql::execute_script(&mut db,"BEGIN; SAVEPOINT s; DELETE FROM t WHERE id=1; DELETE FROM t WHERE id=1; DELETE FROM t WHERE id=999; ROLLBACK TO s; DELETE FROM t WHERE id=2; DELETE FROM t WHERE id=102; INSERT INTO t(v,pid) VALUES('f',1); INSERT INTO t(v,pid) VALUES('g',1); COMMIT",|e|{if let Event::Affected(n)=e{events.push(n);}Ok(())}).unwrap();
 assert_eq!(events,vec![1,0,0,1,1,1,1]);assert!(db.get("t",1).unwrap().is_some());assert!(db.get("t",2).unwrap().is_none());assert!(db.get("t",102).unwrap().is_none());assert!(db.get("t",103).unwrap().is_some());assert!(db.get("t",104).unwrap().is_some());assert_eq!(db.check().unwrap(),(3,8));
 drop(db);let mut db=RelDb::open_encrypted(p,b"fixture",None).unwrap();assert_eq!(db.check().unwrap(),(3,8));
}

#[test]
fn insert_delete_runs_callback_budget_and_unindexed_noop(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("dml"),4096).unwrap();
 script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v INTEGER); INSERT INTO t VALUES(1,1),(2,2);");
 for indexed in [false,true]{
  if indexed{script(&mut db,"CREATE INDEX ix ON t(v)");}
  let generation=db.stats().unwrap().generation;
  let mut events=Vec::new();
  sql::execute_script(&mut db,"DELETE FROM t WHERE id=99; DELETE FROM t WHERE id=999",|e|{if let Event::Affected(n)=e{events.push(n);}Ok(())}).unwrap();
  assert_eq!(events,vec![0,0]);assert_eq!(db.stats().unwrap().generation,generation);
  for q in ["INSERT INTO t VALUES(3,3); INSERT INTO t VALUES(4,4)","DELETE FROM t WHERE id=1; DELETE FROM t WHERE id=2"]{
   let mut ctl=QueryControl::new(None,Some(1),None).unwrap();let mut events=0;
   assert!(sql::execute_script_controlled(&mut db,q,&mut ctl,|e|{if matches!(e,Event::Affected(1)){events+=1;}Ok(())}).is_err());assert_eq!(events,1);assert_eq!(ctl.work(),1);
   let cancel=Arc::new(AtomicBool::new(false));let mut ctl=QueryControl::new(None,None,Some(cancel.clone())).unwrap();
   assert!(sql::execute_script_controlled(&mut db,q,&mut ctl,|e|{if matches!(e,Event::Affected(1)){cancel.store(true,Ordering::Release);}Ok(())}).is_err());
   assert!(sql::execute_script(&mut db,q,|e|{if matches!(e,Event::Affected(1)){Err(Error::Invalid("callback refused"))}else{Ok(())}}).is_err());
   assert_eq!(db.stats().unwrap().generation,generation);assert_eq!(db.check().unwrap(),(1,2));
  }
 }
}

const RUN_REUSE_PW:&[u8]=b"private run recycle fixture";
fn private_run_seed(path:&std::path::Path)->RelDb{
 let mut d=RelDb::create_encrypted(path,4096,RUN_REUSE_PW,None).unwrap();
 script(&mut d,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n UNSIGNED,word TEXT,active BOOLEAN)");
 let mut tx=d.transaction().unwrap();
 tx.bulk_insert_sorted("t",(1..=5000).map(|id|Ok(Row{id,values:vec![Value::Unsigned(id%11),Value::Text(format!("word{}",id%13)),Value::Boolean(id%3==0)]}))).unwrap();
 tx.commit().unwrap();
 script(&mut d,"CREATE INDEX inum ON t(n); CREATE INDEX iw ON t(word); CREATE INDEX ic ON t(word,n); CREATE FULLTEXT INDEX ft ON t(word); CREATE INDEX ip ON t(n) WHERE active=true");
 script(&mut d,"UPDATE t SET word='prior' WHERE id=1");
 assert_eq!(d.check().unwrap(),(1,5000));d
}
fn private_run_rows(d:&mut RelDb)->Vec<Row>{
 let mut v=Vec::new();d.scan("t",0,u64::MAX,|r|{v.push(r);Ok(true)}).unwrap();v
}
fn private_run_update_script()->String{
 (1u64..=600).map(|id|format!("UPDATE t SET n={},word='next',active=true WHERE id={id};",id%9)).collect::<String>()
}
#[test]
#[ignore="intentional child process abort"]
fn private_run_recycle_child_abort(){
 let Ok(path)=std::env::var("ATOM_PRIVATE_RUNCrash_DB")else{return;};
 let p=std::path::Path::new(&path);
 let original=std::fs::read(p).unwrap();let mut d=RelDb::open_encrypted(p,RUN_REUSE_PW,None).unwrap();
 let base=d.stats().unwrap().physical_file_bytes as usize;assert_eq!(original.len(),base);
 #[cfg(not(windows))] let mut half=None;
 #[cfg(windows)] let mut half=0usize;
 let mut n=0;
 let commit=std::env::var_os("ATOM_PRIVATE_RUNCrash_COMMIT").is_some();
 sql::execute_script(&mut d,&private_run_update_script(),|e|{
  if let Event::Affected(1)=e{
   n+=1;
   if n==300{
    #[cfg(not(windows))] {half=Some(std::fs::read(p).unwrap());}
    #[cfg(windows)] {half=std::fs::metadata(p).unwrap().len() as usize;}
   }
   if n==600{
    #[cfg(not(windows))] { let current=std::fs::read(p).unwrap();let h=half.as_ref().unwrap();
    assert!(h.len()>base&&current.len()>=h.len());
    // No committed bytes have been changed before publishing the header.
    assert_eq!(&current[..base],&original[..]);
    // Proof that a physical page from the private first half was rewritten.
    assert_ne!(&current[base..h.len()],&h[base..]); }
    // Windows mandatory locks forbid external byte reads until the child exits.
    #[cfg(windows)] {assert!(half>base&&std::fs::metadata(p).unwrap().len() as usize>=half);}
    std::fs::write(p.with_extension("private-recycle-marker"),b"600 mutations staged").unwrap();
    if !commit{std::process::abort();}
   }
  }
  Ok(())
 }).unwrap();
 assert!(commit&&n==600);std::process::abort();
}
#[test]
fn private_run_recycle_before_and_after_header_abort_keeps_valid_snapshots(){
 use std::process::Command;
 let dir=tempfile::tempdir().unwrap();
 for committed in [false,true]{
  let p=dir.path().join(format!("db-{committed}.atomdb"));let mut d=private_run_seed(&p);
  let prior=private_run_rows(&mut d);let g=d.stats().unwrap().generation;drop(d);
  let pre=dir.path().join(format!("prior-{committed}.atomdb"));
  atomdb::recovery::relational(&p,&pre,g-1,RUN_REUSE_PW,None,b"recover",None).unwrap();
  let mut prev=RelDb::open_encrypted(&pre,b"recover",None).unwrap();let fallback=private_run_rows(&mut prev);drop(prev);
  let before=std::fs::read(&p).unwrap();
  let mut cmd=Command::new(std::env::current_exe().unwrap());
  cmd.args(["--exact","private_run_recycle_child_abort","--ignored"]).env("ATOM_PRIVATE_RUNCrash_DB",&p).current_dir(dir.path());
  if committed{cmd.env("ATOM_PRIVATE_RUNCrash_COMMIT","1");}
  let status=cmd.status().unwrap();assert!(!status.success());assert!(p.with_extension("private-recycle-marker").exists(),"child failed before staged mutations");
  let after=std::fs::read(&p).unwrap();
  let start=if committed{4096+2*(4096+40)}else{0};
  assert_eq!(&after[start..before.len()],&before[start..]);
  let mut d=RelDb::open_encrypted(&p,RUN_REUSE_PW,None).unwrap();assert_eq!(d.stats().unwrap().generation,g+u64::from(committed));assert_eq!(d.check().unwrap(),(1,5000));
  let mut expected=prior.clone();
  if committed{for r in expected.iter_mut().take(600){r.values=vec![Value::Unsigned(r.id%9),Value::Text("next".into()),Value::Boolean(true)];}}
  assert_eq!(private_run_rows(&mut d),expected);drop(d);
  let out=dir.path().join(format!("fallback-{committed}.atomdb"));let previous=if committed{g}else{g-1};
  atomdb::recovery::relational(&p,&out,previous,RUN_REUSE_PW,None,b"recover",None).unwrap();
  let mut r=RelDb::open_encrypted(&out,b"recover",None).unwrap();assert_eq!(r.check().unwrap(),(1,5000));assert_eq!(private_run_rows(&mut r),if committed{prior}else{fallback});
 }
}
#[test]
fn private_run_recycle_savepoint_and_shared_snapshot(){
 let dir=tempfile::tempdir().unwrap();let p=dir.path().join("db");let mut d=private_run_seed(&p);
 let original=private_run_rows(&mut d);
 let mut tx=d.transaction().unwrap();tx.savepoint("prior").unwrap();
 let changed=(1u64..=400).map(|id|Ok(Row{id,values:vec![Value::Unsigned(4),Value::Text("rollback".into()),Value::Boolean(false)]}));
 assert_eq!(tx.update_many("t",changed).unwrap(),400);tx.rollback_to_savepoint("prior").unwrap();tx.commit().unwrap();assert_eq!(private_run_rows(&mut d),original);
 let shared=SharedRelDb::new(d).unwrap();let snap=shared.snapshot().unwrap();
 shared.write(|tx|{tx.update_many("t",(1u64..=400).map(|id|Ok(Row{id,values:vec![Value::Unsigned(9),Value::Text("shared".into()),Value::Boolean(true)]})))?;Ok(())}).unwrap();
 for r in original.iter().take(400){assert_eq!(snap.get("t",r.id).unwrap().as_ref(),Some(r));assert_eq!(shared.get("t",r.id).unwrap().unwrap().values[1],Value::Text("shared".into()));}
 assert_eq!(shared.check().unwrap(),(1,5000));
}

#[test]
fn private_run_cache_is_evicted_after_unwind_and_reused_addresses(){
 let dir=tempfile::tempdir().unwrap();let p=dir.path().join("db");let mut d=private_run_seed(&p);
 let original=private_run_rows(&mut d);let generation=d.stats().unwrap().generation;
 let mut observed=0;
 let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
  let _=sql::execute_script(&mut d,&private_run_update_script(),|event|{
   if let Event::Affected(1)=event{observed+=1;if observed==300{panic!("deliberate callback unwind before commit");}}
   Ok(())
  });
 }));
 assert!(result.is_err()&&observed==300);
 assert_eq!(d.stats().unwrap().generation,generation);
 assert_eq!(private_run_rows(&mut d),original);
 // The next run can reuse the same abandoned physical IDs. No stale
 // decrypted cache entry may affect membership, rows, or new writes.
 script(&mut d,&private_run_update_script());
 let mut expected=original;
 for row in expected.iter_mut().take(600){row.values=vec![Value::Unsigned(row.id%9),Value::Text("next".into()),Value::Boolean(true)];}
 assert_eq!(private_run_rows(&mut d),expected);assert_eq!(d.check().unwrap(),(1,5000));
 drop(d);let mut d=RelDb::open_encrypted(&p,RUN_REUSE_PW,None).unwrap();assert_eq!(private_run_rows(&mut d),expected);assert_eq!(d.check().unwrap(),(1,5000));
}
