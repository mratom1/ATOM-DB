use atomdb::{Error,relational::{RelDb,Row,Value},sql::{self,Event,PreparedStatement,QueryControl}};
use std::{sync::{Arc,atomic::{AtomicBool,Ordering}},time::Duration};
fn script(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
#[test]
fn bounded_examined_rows_before_output_offset_and_keyset(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("budget.atomdb"),4096).unwrap();
 script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v UNSIGNED);");
 let mut tx=db.transaction().unwrap();tx.bulk_insert_sorted("t",(0..10000u64).map(|id|Ok(Row{id,values:vec![Value::Unsigned(id)]}))).unwrap();tx.commit().unwrap();
 let q=PreparedStatement::prepare("SELECT id FROM t WHERE v=9999").unwrap();
 let mut control=QueryControl::new(None,Some(100),None).unwrap();let mut rows=0;let g=db.stats().unwrap().generation;
 let e=q.execute_controlled(&mut db,&[],&mut control,|e|{if matches!(e,Event::Row(_)){rows+=1;}Ok(())}).unwrap_err();
 assert!(matches!(e,Error::Invalid("query work budget exceeded")));assert_eq!(rows,0);assert_eq!(control.work(),100);assert_eq!(db.stats().unwrap().generation,g);
 let q=PreparedStatement::prepare("SELECT id FROM t ORDER BY id LIMIT 1 OFFSET 9999").unwrap();
 let mut control=QueryControl::new(None,Some(100),None).unwrap();assert!(matches!(q.execute_controlled(&mut db,&[],&mut control,|_|Ok(())),Err(Error::Invalid("query work budget exceeded"))));
 let q=PreparedStatement::prepare("SELECT id FROM t WHERE id>=9999 ORDER BY id LIMIT 1").unwrap();let mut control=QueryControl::new(None,Some(100),None).unwrap();let mut rows=vec![];
 q.execute_controlled(&mut db,&[],&mut control,|e|{if let Event::Row(r)=e{rows.push(r);}Ok(())}).unwrap();
 assert_eq!(rows,vec![vec![Value::Unsigned(9999)]]);assert_eq!(control.work(),1);
 // COUNT metadata path is O(1), so does not consume scan units.
 let mut control=QueryControl::new(None,Some(0),None).unwrap();let mut rows=vec![];
 PreparedStatement::prepare("SELECT COUNT(*) FROM t").unwrap().execute_controlled(&mut db,&[],&mut control,|e|{if let Event::Row(r)=e{rows.push(r);}Ok(())}).unwrap();assert_eq!(rows,vec![vec![Value::Unsigned(10000)]]);assert_eq!(control.work(),0);
}
#[test]
fn cancellation_timeout_and_dml_rollback_are_cooperative(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("budget.atomdb"),4096).unwrap();
 script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY AUTOINCREMENT,v UNSIGNED NOT NULL); INSERT INTO t(v) VALUES(1),(2);");
 let g=db.stats().unwrap().generation;
 let cancel=Arc::new(AtomicBool::new(false));let mut c=QueryControl::new(None,None,Some(cancel.clone())).unwrap();
 let q=PreparedStatement::prepare("SELECT id FROM t").unwrap();
 let err=q.execute_controlled(&mut db,&[],&mut c,|e|{if matches!(e,Event::Columns(_)){cancel.store(true,Ordering::Release);}Ok(())}).unwrap_err();
 assert!(matches!(err,Error::Invalid("query cancelled")));assert_eq!(c.work(),0);assert_eq!(db.stats().unwrap().generation,g);
 let mut c=QueryControl::new(Some(Duration::ZERO),None,None).unwrap();assert!(matches!(q.execute_controlled(&mut db,&[],&mut c,|_|Ok(())),Err(Error::Invalid("query deadline exceeded"))));
 let mut c=QueryControl::new(None,Some(2),None).unwrap();
 let q=PreparedStatement::prepare("INSERT INTO t(v) VALUES(3),(4),(5)").unwrap();
 assert!(matches!(q.execute_controlled(&mut db,&[],&mut c,|_|Ok(())),Err(Error::Invalid("query work budget exceeded"))));assert_eq!(db.check().unwrap(),(1,2));assert_eq!(db.stats().unwrap().generation,g);assert_eq!(db.table("t").unwrap().auto_high_water,Some(2));
 let mut c=QueryControl::new(None,Some(1),None).unwrap();
 assert!(matches!(sql::execute_script_controlled(&mut db,"INSERT INTO t(v) VALUES(9); DELETE FROM t WHERE id=1",&mut c,|_|Ok(())),Err(Error::Invalid("query work budget exceeded"))));
 assert_eq!(db.stats().unwrap().generation,g);assert_eq!(db.check().unwrap(),(1,2));assert_eq!(db.table("t").unwrap().auto_high_water,Some(2));
}
#[test]
fn budget_in_aggregation_join_and_sort_including_skipped_rows(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create_encrypted(d.path().join("budget.atomdb"),4096,b"fixture",None).unwrap();
 script(&mut db,"CREATE TABLE p(id UNSIGNED PRIMARY KEY,v TEXT); CREATE TABLE t(id UNSIGNED PRIMARY KEY,pid UNSIGNED,v UNSIGNED); INSERT INTO p VALUES(1,'one'); INSERT INTO t VALUES(1,1,1),(2,1,2),(3,1,3),(4,1,4);");
 for query in ["SELECT SUM(v) FROM t","SELECT v FROM t ORDER BY v DESC LIMIT 1 OFFSET 1","SELECT t.id,p.v FROM t JOIN p ON t.pid=p.id LIMIT 1 OFFSET 2"]{
  let q=PreparedStatement::prepare(query).unwrap();let mut c=QueryControl::new(None,Some(2),None).unwrap();let mut rows=0;
  let e=q.execute_controlled(&mut db,&[],&mut c,|e|{if matches!(e,Event::Row(_)){rows+=1;}Ok(())}).unwrap_err();
  assert!(matches!(e,Error::Invalid("query work budget exceeded")),"{query} {e}");assert_eq!(rows,0);assert_eq!(c.work(),2);
 }
}
