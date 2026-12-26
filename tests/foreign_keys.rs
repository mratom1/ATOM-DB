use atomdb::{relational::{RelDb,Value,Row},sql::{self,Event},backup,compact,recovery};
fn run(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
fn bad(db:&mut RelDb,s:&str){let g=db.stats().unwrap().generation;assert!(sql::execute_script(db,s,|_|Ok(())).is_err(),"{s}");assert_eq!(db.stats().unwrap().generation,g);}
#[test]
fn immediate_references_null_defaults_and_restrict(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("db.atomdb");let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
 run(&mut db,"CREATE TABLE p(id UNSIGNED PRIMARY KEY, name TEXT); CREATE TABLE c(id UNSIGNED PRIMARY KEY, pid UNSIGNED DEFAULT 1 REFERENCES p(id) ON DELETE RESTRICT ON UPDATE RESTRICT); INSERT INTO p VALUES(1,'one'),(2,'two'); INSERT INTO c(id) VALUES(1); INSERT INTO c VALUES(2,NULL),(3,2);");
 let child=db.table("c").unwrap();assert_eq!(db.table("p").unwrap().referenced_by,vec![child.id]);
 for s in ["INSERT INTO c VALUES(4,99)","INSERT INTO c VALUES(4,1),(5,99)","UPDATE c SET pid=99 WHERE id=1","DELETE FROM p WHERE id=1","DELETE FROM p WHERE id=2",
 "CREATE TABLE bad(id UNSIGNED PRIMARY KEY,x INTEGER REFERENCES p(id))","CREATE TABLE bad(id UNSIGNED PRIMARY KEY,x UNSIGNED REFERENCES absent(id))","CREATE TABLE bad(id UNSIGNED PRIMARY KEY,x UNSIGNED REFERENCES bad(id))","CREATE TABLE bad(id UNSIGNED PRIMARY KEY,x UNSIGNED REFERENCES p(id) ON DELETE CASCADE)"]{bad(&mut db,s);}
 run(&mut db,"CREATE INDEX ix_fk ON c(pid);");bad(&mut db,"DELETE FROM p WHERE id=2");
 run(&mut db,"DELETE FROM c WHERE id=3; DELETE FROM p WHERE id=2;");
 assert_eq!(db.check().unwrap(),(2,3));drop(db);let mut db=RelDb::open_encrypted(&p,b"fixture",None).unwrap();bad(&mut db,"DELETE FROM p WHERE id=1");
 let mut r=vec![];sql::execute_prepared(&mut db,"SELECT pid FROM c WHERE id=?",&[Value::Unsigned(1)],|e|{if let Event::Row(v)=e{r.push(v);}Ok(())}).unwrap();assert_eq!(r,vec![vec![Value::Unsigned(1)]]);
 run(&mut db,"INSERT INTO p VALUES(7,'same transaction'); INSERT INTO c VALUES(7,7);");bad(&mut db,"INSERT INTO p VALUES(8,'rollback'); INSERT INTO c VALUES(8,99)");assert!(db.get("p",8).unwrap().is_none());
}
#[test]
fn rust_batch_bulk_and_encrypted_lifecycle(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("source.atomdb");let mut db=RelDb::create_encrypted(&p,4096,b"source",None).unwrap();
 run(&mut db,"CREATE TABLE p(id UNSIGNED PRIMARY KEY,name TEXT); CREATE TABLE c(id UNSIGNED PRIMARY KEY,pid UNSIGNED REFERENCES p(id)); INSERT INTO p VALUES(18446744073709551615,'max');");
 let row=|id,pid|Row{id,values:vec![Value::Unsigned(pid)]};
 let mut tx=db.transaction().unwrap();assert!(tx.bulk_insert_sorted("c",vec![Ok(row(1,u64::MAX)),Ok(row(2,99))]).is_err());assert!(tx.commit().is_err());
 let mut tx=db.transaction().unwrap();assert!(tx.insert_many("c",vec![Ok(row(1,u64::MAX)),Ok(row(2,99))]).is_err());assert!(tx.commit().is_err());
 let mut tx=db.transaction().unwrap();tx.bulk_insert_sorted("c",(0..1000).map(|id|Ok(row(id,u64::MAX)))).unwrap();tx.commit().unwrap();
 let g=db.stats().unwrap().generation;let c=d.path().join("packed.atomdb");let a=d.path().join("backup.enc");let r=d.path().join("restored.atomdb");
 compact::encrypted_relational(&mut db,&c,b"packed",None).unwrap();backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restore",None).unwrap();
 for (path,pw) in [(&c,b"packed".as_slice()),(&r,b"restore".as_slice())]{let mut out=RelDb::open_encrypted(path,pw,None).unwrap();assert_eq!(out.check().unwrap(),(2,1001));bad(&mut out,"DELETE FROM p WHERE id=18446744073709551615");}
 run(&mut db,"DELETE FROM c WHERE id=0");drop(db);let old=d.path().join("old.atomdb");recovery::relational(&p,&old,g,b"source",None,b"old",None).unwrap();let mut out=RelDb::open_encrypted(&old,b"old",None).unwrap();assert_eq!(out.check().unwrap(),(2,1001));bad(&mut out,"DELETE FROM p WHERE id=18446744073709551615");
}

#[test]
fn bounded_bulk_reference_memo_never_reuses_failed_or_stale_parents(){
 use atomdb::relational::{Schema,Column,Type};
 let dir=tempfile::tempdir().unwrap();
 let mut db=RelDb::create(dir.path().join("memo.atomdb"),4096).unwrap();
 let schema=Schema{columns:vec![Column{name:"pid".into(),data_type:Type::Unsigned,nullable:true}]};
 let row=|id,pid|Row{id,values:vec![Value::Unsigned(pid)]};
 let mut tx=db.transaction().unwrap();tx.create_table("p",schema.clone()).unwrap();
 tx.bulk_insert_sorted("p",(0..6000).map(|id|Ok(row(id,id)))).unwrap();
 tx.create_table_with_foreign_keys("c",schema.clone(),Default::default(),vec![(0,"p".into())]).unwrap();
 tx.bulk_insert_sorted("c",(0..12000).map(|id|Ok(row(id,id%6000)))).unwrap();tx.commit().unwrap();
 assert_eq!(db.check().unwrap(),(2,18000));
 let g=db.stats().unwrap().generation;
 let mut tx=db.transaction().unwrap();
 assert!(tx.insert_many("c",vec![Ok(row(12001,5999)),Ok(row(12002,6000))]).is_err());
 assert!(tx.commit().is_err());assert_eq!(db.stats().unwrap().generation,g);
 assert!(db.get("c",12001).unwrap().is_none());
 // A different operation must not carry over a previous successful reference.
 run(&mut db,"CREATE TABLE q(id UNSIGNED PRIMARY KEY,pid UNSIGNED REFERENCES p(id)); INSERT INTO p VALUES(7000,7000); INSERT INTO q VALUES(1,7000); DELETE FROM q WHERE id=1; DELETE FROM p WHERE id=7000;");
 bad(&mut db,"INSERT INTO q VALUES(2,7000)");
}
