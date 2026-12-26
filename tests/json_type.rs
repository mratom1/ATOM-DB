use atomdb::{relational::{RelDb,Json,Value,Type,Schema,Column,Row},sql::{self,Event},backup,compact};
fn j(s:&str)->Value{Value::Json(Json::parse(s).unwrap())}
fn exec(db:&mut RelDb,s:&str,p:&[Value])->Vec<Vec<Value>>{
 let mut rows=vec![];
 sql::execute_prepared(db,s,p,|e|{if let Event::Row(v)=e{rows.push(v);}Ok(())}).unwrap();rows
}
fn script(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
#[test]
fn exact_document_bytes_and_sql_null_are_distinct(){
 let d=tempfile::tempdir().unwrap();let path=d.path().join("json.atomdb");
 let mut db=RelDb::create_encrypted(&path,4096,b"fixture",None).unwrap();
 script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, doc JSON DEFAULT '{}', kind TEXT);");
 let raw=r#"{"မြန်မာ":"စာ","n":123456789012345678901234567890.0,"x":1,"x":2}"#;
 for(id,doc)in [(1,j(raw)),(2,j("null")),(3,Value::Null),(4,j("{}")),(5,j("{ }"))]{
  exec(&mut db,"INSERT INTO t VALUES(?,?,?)",&[Value::Unsigned(id),doc,Value::Text("a".into())]);
 }
 assert_eq!(exec(&mut db,"SELECT doc FROM t WHERE id=1",&[]),vec![vec![j(raw)]]);
 assert_eq!(exec(&mut db,"SELECT id FROM t WHERE doc IS NULL",&[]),vec![vec![Value::Unsigned(3)]]);
 assert_eq!(exec(&mut db,"SELECT id FROM t WHERE doc='null'",&[]),vec![vec![Value::Unsigned(2)]]);
 script(&mut db,"CREATE UNIQUE INDEX ix_doc ON t(doc); CREATE INDEX ix_pair ON t(kind,doc);");
 assert_eq!(exec(&mut db,"EXPLAIN SELECT id FROM t WHERE doc=?",&[j(raw)]),vec![vec![Value::Text("JSON EXACT BYTES HASH B+ EQUALITY LOOKUP ix_doc".into())]]);
 assert_eq!(exec(&mut db,"SELECT id FROM t WHERE doc=? AND kind=?",&[j("{ }"),Value::Text("a".into())]),vec![vec![Value::Unsigned(5)]]);
 for q in ["INSERT INTO t VALUES(6,'{invalid}','a')","INSERT INTO t VALUES(6,'{}','a')","UPDATE t SET doc='[1,]' WHERE id=1","SELECT id FROM t WHERE doc>'{}'","SELECT SUM(doc) FROM t"]{
  let g=db.stats().unwrap().generation;assert!(sql::execute_script(&mut db,q,|_|Ok(())).is_err(),"{q}");assert_eq!(db.stats().unwrap().generation,g);
 }
 assert!(sql::execute_prepared(&mut db,"SELECT id FROM t WHERE doc=?",&[Value::Text("{}".into())],|_|Ok(())).is_err());
 script(&mut db,"ALTER TABLE t ADD COLUMN more JSON DEFAULT '{\"x\":1}'");
 assert_eq!(exec(&mut db,"SELECT more FROM t WHERE id=1",&[]),vec![vec![j(r#"{"x":1}"#)]]);
 assert_eq!(db.check().unwrap(),(1,5));
 drop(db);let mut db=RelDb::open_encrypted(&path,b"fixture",None).unwrap();
 assert_eq!(db.check().unwrap(),(1,5));assert_eq!(exec(&mut db,"SELECT doc FROM t WHERE id=1",&[]),vec![vec![j(raw)]]);
}
#[test]
fn encrypted_sort_backup_compaction_preserve_json_and_reject_invalid_type(){
 let d=tempfile::tempdir().unwrap();
 let mut db=RelDb::create_encrypted(d.path().join("source.atomdb"),4096,b"fixture",None).unwrap();
 let n=30_000u64;
 let value=|id:u64| j(&format!(r#"{{"n":{:05},"text":"{}"}}"#,id+10_000,"မြန်မာ".repeat(2)));
 let mut tx=db.transaction().unwrap();
 tx.create_table("t",Schema{columns:vec![Column{name:"doc".into(),data_type:Type::Json,nullable:false}]}).unwrap();
 tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![value(id)]}))).unwrap();tx.commit().unwrap();
 let mut seen=0;sql::execute_script(&mut db,"SELECT doc FROM t ORDER BY doc DESC",|e|{if let Event::Row(v)=e{assert_eq!(v,vec![value(n-1-seen)]);seen+=1;}Ok(())}).unwrap();assert_eq!(seen,n);
 let c=d.path().join("compact.atomdb");let a=d.path().join("archive.enc");let r=d.path().join("restore.atomdb");
 compact::encrypted_relational(&mut db,&c,b"pack",None).unwrap();
 backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restore",None).unwrap();
 for(path,pw)in [(&c,b"pack".as_slice()),(&r,b"restore".as_slice())]{
  let mut copy=RelDb::open_encrypted(path,pw,None).unwrap();assert_eq!(copy.check().unwrap(),(1,n));
  let mut seen=0;copy.scan("t",0,u64::MAX,|row|{assert_eq!(row.id,seen);assert_eq!(row.values,vec![value(seen)]);seen+=1;Ok(true)}).unwrap();assert_eq!(seen,n);
 }
}
