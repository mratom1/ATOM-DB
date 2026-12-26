use atomdb::{relational::{RelDb,Value},sql::{self,Event,QueryControl,PreparedStatement}};
fn rows(db:&mut RelDb,s:&str)->Vec<Vec<Value>>{let mut r=vec![];sql::execute_script(db,s,|e|{if let Event::Row(v)=e{r.push(v);}Ok(())}).unwrap();r}
fn text(s:&str)->Value{Value::Text(s.into())}
#[test]
fn studio_catalog_schemas_indexes_checks_and_status_are_real(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create_encrypted(d.path().join("studio.atomdb"),4096,b"fixture",None).unwrap();
 rows(&mut db,"CREATE TABLE parent(id UNSIGNED PRIMARY KEY AUTOINCREMENT,n TEXT); INSERT INTO parent(n) VALUES('hello'); CREATE TABLE child(id UNSIGNED PRIMARY KEY,pid UNSIGNED REFERENCES parent(id), doc JSON DEFAULT '{}', qty INTEGER DEFAULT 3 CHECK(qty>=0)); INSERT INTO child(id,pid) VALUES(10,1); CREATE UNIQUE INDEX ix_qty ON child(qty) INCLUDE(doc);");
 assert_eq!(rows(&mut db,"SHOW TABLES"),vec![vec![Value::Unsigned(1),text("parent"),Value::Unsigned(1),Value::Boolean(true),Value::Unsigned(1)],vec![Value::Unsigned(2),text("child"),Value::Unsigned(1),Value::Boolean(false),Value::Null]]);
 assert_eq!(rows(&mut db,"SHOW TABLES LIMIT 1 OFFSET 1")[0][1],text("child"));
 let c=rows(&mut db,"DESCRIBE child");assert_eq!(c.len(),4);assert_eq!(c[0][0],text("id"));assert_eq!(c[0][3],Value::Boolean(true));assert_eq!(c[2][1],text("JSON"));assert_eq!(c[2][4],Value::Boolean(true));assert_eq!(c[3][5],Value::Integer(3));
 let i=rows(&mut db,"SHOW INDEXES FROM child");assert_eq!(i.len(),1);assert_eq!(i[0][0],text("ix_qty"));assert_eq!(i[0][2],text("qty"));assert_eq!(i[0][4],text("doc"));assert_eq!(i[0][7],Value::Unsigned(1));
 assert_eq!(rows(&mut db,"SHOW CHECKS FROM child"),vec![vec![text("qty"),text(">="),Value::Integer(0)]]);
 assert_eq!(rows(&mut db,"SHOW FOREIGN KEYS FROM child"),vec![vec![text("pid"),Value::Unsigned(1),text("id"),text("RESTRICT"),text("RESTRICT")]]);
 let s=rows(&mut db,"SHOW STATUS");assert_eq!(s.iter().find(|r|r[0]==text("encrypted")).unwrap()[1],Value::Boolean(true));assert_eq!(s.iter().find(|r|r[0]==text("tables")).unwrap()[1],Value::Unsigned(2));
 let g=db.stats().unwrap().generation;
 assert!(sql::execute_script(&mut db,"DESCRIBE missing",|_|Ok(())).is_err());assert_eq!(db.stats().unwrap().generation,g);
 let mut c=QueryControl::new(None,Some(1),None).unwrap();let q=PreparedStatement::prepare("SHOW TABLES").unwrap();assert!(q.execute_controlled(&mut db,&[],&mut c,|_|Ok(())).is_err());
 assert_eq!(db.check().unwrap(),(2,2));
}
