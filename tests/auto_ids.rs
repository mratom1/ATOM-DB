use atomdb::{relational::{RelDb,Value,Schema,Type,Column,Row,TableConstraints},sql::{self,Event},backup,compact,recovery};
fn script(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
fn get_rows(db:&mut RelDb,s:&str)->Vec<Vec<Value>>{let mut r=vec![];sql::execute_prepared(db,s,&[],|e|{if let Event::Row(v)=e{r.push(v);}Ok(())}).unwrap();r}
fn ids(db:&mut RelDb)->Vec<u64>{get_rows(db,"SELECT id FROM t ORDER BY id").into_iter().map(|v|match v[0]{Value::Unsigned(i)=>i,_=>panic!("ID type")}).collect()}
fn bad(db:&mut RelDb,s:&str){let g=db.stats().unwrap().generation;assert!(sql::execute_script(db,s,|_|Ok(())).is_err(),"{s}");assert_eq!(db.stats().unwrap().generation,g);}
#[test]
fn auto_ids_omission_defaults_explicit_max_no_reuse_and_rollback(){
 let d=tempfile::tempdir().unwrap();let path=d.path().join("auto.atomdb");let mut db=RelDb::create_encrypted(&path,4096,b"fixture",None).unwrap();
 script(&mut db,"CREATE TABLE legacy(id UNSIGNED PRIMARY KEY,v TEXT); CREATE TABLE t(id UNSIGNED PRIMARY KEY AUTOINCREMENT,v TEXT NOT NULL);");
 bad(&mut db,"INSERT INTO legacy(v) VALUES('no')");bad(&mut db,"INSERT INTO legacy VALUES(DEFAULT,'no')");
 script(&mut db,"CREATE UNIQUE INDEX ix_v ON t(v); INSERT INTO t(v) VALUES('first'),('second'); INSERT INTO t VALUES(100,'explicit'),(DEFAULT,'next');");
 assert_eq!(ids(&mut db),vec![1,2,100,101]);assert_eq!(db.table("t").unwrap().auto_high_water,Some(101));
 script(&mut db,"DELETE FROM t WHERE id=101; INSERT INTO t(v) VALUES('after delete');");
 assert_eq!(ids(&mut db),vec![1,2,100,102]);assert_eq!(db.table("t").unwrap().auto_high_water,Some(102));
 bad(&mut db,"BEGIN; INSERT INTO t(v) VALUES('temp'); INSERT INTO t(v) VALUES('first'); COMMIT;");
 assert_eq!(db.table("t").unwrap().auto_high_water,Some(102));
 bad(&mut db,"INSERT INTO t VALUES(NULL,'null');");
 script(&mut db,"INSERT INTO t(v) VALUES('after failed txn');");
 assert_eq!(ids(&mut db),vec![1,2,100,102,103]);
 drop(db);let mut db=RelDb::open_encrypted(&path,b"fixture",None).unwrap();
 script(&mut db,"ALTER TABLE t ADD COLUMN extra INTEGER DEFAULT 7; ALTER TABLE t RENAME TO renamed; ALTER TABLE renamed RENAME TO t;");
 let mut tx=db.transaction().unwrap();assert_eq!(tx.insert_auto("t",vec![Some(Value::Text("native".into())),None]).unwrap(),104);tx.commit().unwrap();
 assert_eq!(db.table("t").unwrap().auto_high_water,Some(104));
 script(&mut db,"INSERT INTO t(id,v) VALUES(18446744073709551615,'last'); DELETE FROM t WHERE id=18446744073709551615;");
 bad(&mut db,"INSERT INTO t(v) VALUES('exhausted')");
 assert_eq!(db.table("t").unwrap().auto_high_water,Some(u64::MAX));assert_eq!(db.check().unwrap(),(2,6));
}
#[test]
fn bulk_auto_sequence_and_encrypted_copy_preserve_history(){
 let d=tempfile::tempdir().unwrap();let path=d.path().join("source.atomdb");let mut db=RelDb::create_encrypted(&path,4096,b"source",None).unwrap();
 let schema=Schema{columns:vec![Column{name:"v".into(),data_type:Type::Unsigned,nullable:false}]};
 let mut tx=db.transaction().unwrap();tx.create_table_with_options("t",schema,TableConstraints::default(),vec![],true).unwrap();
 let n=30_000u64;tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id:id+100,values:vec![Value::Unsigned(id)]}))).unwrap();tx.commit().unwrap();
 assert_eq!(db.table("t").unwrap().auto_high_water,Some(n+99));
 script(&mut db,&format!("DELETE FROM t WHERE id={}",n+99));
 let g=db.stats().unwrap().generation;
 script(&mut db,"INSERT INTO t(v) VALUES(9)");
 assert_eq!(db.table("t").unwrap().auto_high_water,Some(n+100));
 let c=d.path().join("compact.atomdb");let a=d.path().join("archive.enc");let r=d.path().join("restore.atomdb");let old=d.path().join("old.atomdb");
 compact::encrypted_relational(&mut db,&c,b"pack",None).unwrap();
 backup::relational(&mut db,&a,b"backup",None).unwrap();backup::restore_encrypted(&a,&r,b"backup",None,b"restore",None).unwrap();
 for(path,pw)in [(&c,b"pack".as_slice()),(&r,b"restore".as_slice())]{
  let mut copy=RelDb::open_encrypted(path,pw,None).unwrap();assert_eq!(copy.check().unwrap(),(1,n));assert_eq!(copy.table("t").unwrap().auto_high_water,Some(n+100));script(&mut copy,"INSERT INTO t(v) VALUES(9)");assert!(copy.get("t",n+101).unwrap().is_some());
 }
 drop(db);recovery::relational(&path,&old,g,b"source",None,b"recover",None).unwrap();
 let mut old=RelDb::open_encrypted(&old,b"recover",None).unwrap();assert_eq!(old.table("t").unwrap().auto_high_water,Some(n+99));script(&mut old,"INSERT INTO t(v) VALUES(9)");assert!(old.get("t",n+100).unwrap().is_some());
}

#[test]
fn sorted_generated_bulk_is_atomic_bounded_and_keeps_deleted_watermark(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("bulk.atomdb"),4096).unwrap();
 script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY AUTO_INCREMENT,v INTEGER NOT NULL); INSERT INTO t VALUES(100,1); DELETE FROM t WHERE id=100;");
 let mut tx=db.transaction().unwrap();
 assert!(tx.bulk_insert_auto_sorted("t",[Ok(vec![Value::Integer(0)]),Ok(vec![Value::Null])]).is_err());assert!(tx.commit().is_err());
 assert_eq!(db.table("t").unwrap().auto_high_water,Some(100));assert_eq!(db.check().unwrap(),(1,0));
 let mut tx=db.transaction().unwrap();let n=100_000u64;
 assert_eq!(tx.bulk_insert_auto_sorted("t",(0..n).map(|i|Ok(vec![Value::Integer(i as i64)]))).unwrap(),n);tx.commit().unwrap();
 assert_eq!(db.table("t").unwrap().auto_high_water,Some(100+n));
 let mut seen=0;db.scan("t",0,u64::MAX,|r|{assert_eq!(r.id,101+seen);assert_eq!(r.values,vec![Value::Integer(seen as i64)]);seen+=1;Ok(true)}).unwrap();assert_eq!(seen,n);
 let mut tx=db.transaction().unwrap();assert!(tx.bulk_insert_auto_sorted("t",[Ok(vec![Value::Integer(1)])]).is_err());assert!(tx.commit().is_err());
 assert_eq!(db.table("t").unwrap().auto_high_water,Some(100+n));assert_eq!(db.check().unwrap(),(1,n));
}

#[test]
fn generated_ids_with_foreign_keys_and_multirow_atomic_failure(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("fk-auto.atomdb"),4096).unwrap();
 script(&mut db,"CREATE TABLE parent(id UNSIGNED PRIMARY KEY AUTOINCREMENT, label TEXT); CREATE TABLE t(id UNSIGNED PRIMARY KEY AUTOINCREMENT,p UNSIGNED REFERENCES parent(id)); INSERT INTO parent(label) VALUES('one'),('two');");
 bad(&mut db,"INSERT INTO t(p) VALUES(1),(99);");assert_eq!(db.table("t").unwrap().auto_high_water,Some(0));assert_eq!(db.check().unwrap(),(2,2));
 let mut tx=db.transaction().unwrap();assert_eq!(tx.bulk_insert_auto_sorted("t",[Ok(vec![Value::Unsigned(1)]),Ok(vec![Value::Unsigned(2)])]).unwrap(),2);tx.commit().unwrap();
 assert_eq!(db.table("t").unwrap().auto_high_water,Some(2));bad(&mut db,"DELETE FROM parent WHERE id=1");
 script(&mut db,"DELETE FROM t WHERE id=1; INSERT INTO t(p) VALUES(1);");assert_eq!(ids(&mut db),vec![2,3]);assert_eq!(db.check().unwrap(),(2,4));
}
