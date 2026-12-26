use atomdb::{relational::{RelDb,Value},sql::{self,Event},backup,compact,recovery,snapshot::SharedRelDb};
fn run(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
fn bad(db:&mut RelDb,s:&str){let g=db.stats().unwrap().generation;assert!(sql::execute_script(db,s,|_|Ok(())).is_err(),"{s}");assert_eq!(db.stats().unwrap().generation,g);}
fn rows(db:&mut RelDb,s:&str)->Vec<Vec<Value>>{let mut out=vec![];sql::execute_prepared(db,s,&[],|e|{if let Event::Row(v)=e{out.push(v);}Ok(())}).unwrap();out}
#[test]
fn rename_preserves_constraints_indexes_fk_and_reserves_old_names(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("source.atomdb");
 let mut db=RelDb::create_encrypted(&p,4096,b"source",None).unwrap();
 run(&mut db,"CREATE TABLE p(id UNSIGNED PRIMARY KEY, x TEXT); CREATE TABLE c(id UNSIGNED PRIMARY KEY,pid UNSIGNED DEFAULT 1 REFERENCES p(id), n INTEGER DEFAULT 5 CHECK(n>=0), word TEXT DEFAULT 'မြန်မာ'); INSERT INTO p VALUES(1,'parent'); INSERT INTO c(id) VALUES(1); CREATE INDEX ix ON c(pid); CREATE UNIQUE INDEX num ON c(n) INCLUDE(word); CREATE INDEX composite ON c(pid,word); CREATE FULLTEXT INDEX ft ON c(word); CREATE INDEX partial ON c(n) WHERE pid=1;");
 let p0=db.table("p").unwrap();let c0=db.table("c").unwrap();
 let generation=db.stats().unwrap().generation;
 run(&mut db,"ALTER TABLE p RENAME TO Parent; ALTER TABLE c RENAME TO Child; ALTER TABLE child RENAME COLUMN pid TO parent_id; ALTER TABLE child RENAME COLUMN n TO number; ALTER TABLE child RENAME COLUMN word TO label;");
 let p1=db.table("parent").unwrap();let c1=db.table("child").unwrap();
 assert_eq!((p1.id,c1.id),(p0.id,c0.id));assert_eq!(c0.indexes,c1.indexes);assert_eq!(c0.constraints,c1.constraints);assert_eq!(c0.foreign_keys,c1.foreign_keys);assert_eq!(p0.referenced_by,p1.referenced_by);assert_eq!(p1.retired_names,vec!["p"]);assert_eq!(c1.retired_names,vec!["c"]);
 assert_eq!(rows(&mut db,"SELECT label FROM child WHERE number=5"),vec![vec![Value::Text("မြန်မာ".into())]]);
 assert_eq!(rows(&mut db,"SELECT id FROM child WHERE parent_id=1 AND label='မြန်မာ'"),vec![vec![Value::Unsigned(1)]]);
 assert_eq!(rows(&mut db,"SELECT id FROM child WHERE label MATCH 'မြန်မာ'"),vec![vec![Value::Unsigned(1)]]);
 for s in ["INSERT INTO child(id,parent_id) VALUES(2,99)","UPDATE child SET number=-1 WHERE id=1","DELETE FROM parent WHERE id=1","CREATE TABLE p(id UNSIGNED PRIMARY KEY,x TEXT)","ALTER TABLE child RENAME TO p","ALTER TABLE child RENAME COLUMN number TO id","ALTER TABLE child RENAME COLUMN number TO label","ALTER TABLE child RENAME COLUMN id TO new_id","ALTER TABLE parent RENAME TO parent","ALTER TABLE parent RENAME TO child","ALTER TABLE child ADD COLUMN a TEXT","ALTER TABLE child RENAME TO temp; ALTER TABLE temp RENAME COLUMN number TO id"]{bad(&mut db,s);}
 assert!(db.table("temp").is_err());assert!(db.table("c").is_err());assert!(db.table("p").is_err());
 run(&mut db,"BEGIN; ALTER TABLE child RENAME TO temporary; ROLLBACK;");assert!(db.table("temporary").is_err());
 sql::execute_prepared(&mut db,"ALTER TABLE child RENAME COLUMN label TO title",&[],|_|Ok(())).unwrap();
 assert!(sql::execute_prepared(&mut db,"ALTER TABLE child RENAME COLUMN title TO ?",&[Value::Text("bad".into())],|_|Ok(())).is_err());
 run(&mut db,"ALTER TABLE parent RENAME TO p; ALTER TABLE p RENAME TO parent;");
 let cp=d.path().join("packed.atomdb");let a=d.path().join("backup.enc");let r=d.path().join("restore.atomdb");let old=d.path().join("old.atomdb");
 compact::encrypted_relational(&mut db,&cp,b"packed",None).unwrap();backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restore",None).unwrap();
 for(path,pw) in [(&cp,b"packed".as_slice()),(&r,b"restore".as_slice())]{let mut copy=RelDb::open_encrypted(path,pw,None).unwrap();assert_eq!(copy.check().unwrap(),(2,2));assert_eq!(copy.table("parent").unwrap().id,p0.id);bad(&mut copy,"CREATE TABLE p(id UNSIGNED PRIMARY KEY,x TEXT)");bad(&mut copy,"DELETE FROM parent WHERE id=1");}
 // Only most recent retained generation can be recovered; capture a later point.
 let g=db.stats().unwrap().generation;run(&mut db,"ALTER TABLE child RENAME COLUMN title TO text;");drop(db);
 recovery::relational(&p,&old,g,b"source",None,b"old",None).unwrap();let mut old=RelDb::open_encrypted(&old,b"old",None).unwrap();assert_eq!(old.check().unwrap(),(2,2));assert_eq!(rows(&mut old,"SELECT title FROM child"),vec![vec![Value::Text("မြန်မာ".into())]]);
 assert!(generation<g);
}
#[test]
fn snapshots_retain_old_names_and_failed_rename_rolls_back(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("snap.atomdb"),4096).unwrap();
 run(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, a TEXT); INSERT INTO t VALUES(1,'original');");
 let shared=SharedRelDb::new(db).unwrap();let old=shared.snapshot().unwrap();let id=old.table("t").unwrap().id;
 shared.write(|tx|{tx.rename_table("t","new_t")?;tx.rename_column("new_t","a","new_a")}).unwrap();
 let now=shared.snapshot().unwrap();assert_eq!(old.table("t").unwrap().schema.columns[0].name,"a");assert_eq!(now.table("new_t").unwrap().id,id);assert_eq!(now.table("new_t").unwrap().schema.columns[0].name,"new_a");assert!(now.table("t").is_err());assert!(old.table("new_t").is_err());
 assert!(shared.write(|tx|{tx.rename_table("new_t","third")?;tx.rename_column("third","new_a","id")}).is_err());assert!(shared.snapshot().unwrap().table("third").is_err());assert!(shared.snapshot().unwrap().table("new_t").is_ok());
}
