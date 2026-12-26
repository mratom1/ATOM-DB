use atomdb::{relational::{RelDb,Value},sql::{self,Event},backup,compact,recovery,snapshot::SharedRelDb};
fn run(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
fn bad(db:&mut RelDb,s:&str){let g=db.stats().unwrap().generation;assert!(sql::execute_script(db,s,|_|Ok(())).is_err(),"{s}");assert_eq!(db.stats().unwrap().generation,g);}
fn rows(db:&mut RelDb,s:&str)->Vec<Vec<Value>>{let mut out=vec![];sql::execute_prepared(db,s,&[],|e|{if let Event::Row(v)=e{out.push(v);}Ok(())}).unwrap();out}
#[test]
fn drop_restrict_multiple_parents_and_durable_identity_floor(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("source.atomdb");
 let mut db=RelDb::create_encrypted(&p,4096,b"source",None).unwrap();
 run(&mut db,"CREATE TABLE p(id UNSIGNED PRIMARY KEY, v TEXT); CREATE TABLE q(id UNSIGNED PRIMARY KEY,v TEXT); CREATE TABLE c(id UNSIGNED PRIMARY KEY,pid UNSIGNED REFERENCES p(id),qid UNSIGNED REFERENCES q(id)); CREATE INDEX ix ON c(pid); ALTER TABLE c RENAME TO child;");
 let child=db.table("child").unwrap().id;assert_eq!(db.table("p").unwrap().referenced_by,vec![child]);assert_eq!(db.table("q").unwrap().referenced_by,vec![child]);
 for s in ["DROP TABLE p","DROP TABLE q","DROP TABLE child CASCADE","DROP TABLE unknown","DROP TABLE IF EXISTS child","BEGIN; DROP TABLE child; DROP TABLE unknown; COMMIT"]{bad(&mut db,s);}
 assert_eq!(db.stats().unwrap().record_count,3);assert_eq!(db.check().unwrap(),(3,0));
 run(&mut db,"DROP TABLE child RESTRICT;");assert_eq!(db.stats().unwrap().record_count,2);assert!(db.table("p").unwrap().referenced_by.is_empty());assert!(db.table("q").unwrap().referenced_by.is_empty());
 for s in ["CREATE TABLE child(id UNSIGNED PRIMARY KEY,x TEXT)","CREATE TABLE c(id UNSIGNED PRIMARY KEY,x TEXT)","ALTER TABLE p RENAME TO child","ALTER TABLE p RENAME TO c"]{bad(&mut db,s);}
 run(&mut db,"CREATE TABLE newer(id UNSIGNED PRIMARY KEY,v INTEGER); CREATE INDEX ix ON newer(v);");let newer=db.table("newer").unwrap().id;assert!(newer>child);
 run(&mut db,"DROP TABLE p; DROP TABLE q; DROP TABLE newer;");
 assert_eq!(db.stats().unwrap().record_count,0);assert_eq!(db.check().unwrap(),(0,0));let mut names=vec![];db.list_tables(|t|{names.push(t.name.clone());Ok(true)}).unwrap();assert!(names.is_empty());
 let cp=d.path().join("packed.atomdb");let a=d.path().join("archive.enc");let r=d.path().join("restore.atomdb");let selected=d.path().join("selected.atomdb");
 compact::encrypted_relational(&mut db,&cp,b"packed",None).unwrap();backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restore",None).unwrap();
 for(path,pw)in[(&cp,b"packed".as_slice()),(&r,b"restore".as_slice())]{let mut copy=RelDb::open_encrypted(path,pw,None).unwrap();assert_eq!(copy.check().unwrap(),(0,0));assert_eq!(copy.stats().unwrap().record_count,0);bad(&mut copy,"CREATE TABLE newer(id UNSIGNED PRIMARY KEY,x TEXT)");run(&mut copy,"CREATE TABLE fresh(id UNSIGNED PRIMARY KEY,x TEXT);");assert!(copy.table("fresh").unwrap().id>newer);}
 let g=db.stats().unwrap().generation;run(&mut db,"CREATE TABLE last(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO last VALUES(1,'alive');");let last=db.table("last").unwrap().id;assert!(last>newer);drop(db);
 recovery::relational(&p,&selected,g,b"source",None,b"selected",None).unwrap();let mut selected=RelDb::open_encrypted(&selected,b"selected",None).unwrap();assert_eq!(selected.check().unwrap(),(0,0));bad(&mut selected,"CREATE TABLE newer(id UNSIGNED PRIMARY KEY,x TEXT)");run(&mut selected,"CREATE TABLE another(id UNSIGNED PRIMARY KEY,x TEXT);");assert!(selected.table("another").unwrap().id>newer);
 let mut db=RelDb::open_encrypted(&p,b"source",None).unwrap();assert_eq!(db.check().unwrap(),(1,1));assert_eq!(db.table("last").unwrap().id,last);assert_eq!(rows(&mut db,"SELECT v FROM last"),vec![vec![Value::Text("alive".into())]]);
}
#[test]
fn dropped_table_snapshot_counts_and_rollback(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("snap.atomdb"),4096).unwrap();run(&mut db,"CREATE TABLE a(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO a VALUES(1,'old');");
 let shared=SharedRelDb::new(db).unwrap();let snapshot=shared.snapshot().unwrap();let id=snapshot.table("a").unwrap().id;
 assert!(shared.write(|tx|{tx.drop_table("a")?;tx.drop_table("missing")}).is_err());assert_eq!(shared.stats().unwrap().record_count,1);assert!(shared.snapshot().unwrap().table("a").is_ok());
 shared.sql("BEGIN; DROP TABLE a; ROLLBACK;",|_|Ok(())).unwrap();assert_eq!(shared.stats().unwrap().record_count,1);
 shared.prepared("DROP TABLE a",&[],|_|Ok(())).unwrap();
 let now=shared.snapshot().unwrap();assert_eq!(now.table_count(),0);assert_eq!(snapshot.table_count(),1);assert!(now.table("a").is_err());assert_eq!(snapshot.get("a",1).unwrap().unwrap().values,vec![Value::Text("old".into())]);assert_eq!(shared.stats().unwrap().record_count,0);
 assert!(shared.sql("CREATE TABLE a(id UNSIGNED PRIMARY KEY,v TEXT);",|_|Ok(())).is_err());
 shared.sql("CREATE TABLE b(id UNSIGNED PRIMARY KEY,v TEXT);",|_|Ok(())).unwrap();assert!(shared.snapshot().unwrap().table("b").unwrap().id>id);assert_eq!(shared.stats().unwrap().record_count,1);
}
