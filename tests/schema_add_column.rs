use atomdb::{relational::{RelDb,Value,Row,Column,Schema,Type},sql::{self,Event},backup,compact,recovery,snapshot::SharedRelDb};
fn run(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
fn bad(db:&mut RelDb,s:&str){let g=db.stats().unwrap().generation;assert!(sql::execute_script(db,s,|_|Ok(())).is_err(),"{s}");assert_eq!(db.stats().unwrap().generation,g);}
fn rows(db:&mut RelDb,s:&str)->Vec<Vec<Value>>{let mut out=vec![];sql::execute_prepared(db,s,&[],|e|{if let Event::Row(v)=e{out.push(v);}Ok(())}).unwrap();out}
#[test]
fn append_column_migration_preserves_existing_fk_constraints_indexes_and_lifecycle(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("source.atomdb");
 let mut db=RelDb::create_encrypted(&p,4096,b"source",None).unwrap();
 run(&mut db,"CREATE TABLE parent(id UNSIGNED PRIMARY KEY, name TEXT); INSERT INTO parent VALUES(1,'p'); CREATE TABLE child(id UNSIGNED PRIMARY KEY,pid UNSIGNED DEFAULT 1 REFERENCES parent(id), num INTEGER DEFAULT 7 CHECK(num>=0), label TEXT DEFAULT 'မြန်မာ'); INSERT INTO child(id,num) VALUES(0,7),(18446744073709551615,8); CREATE INDEX ix_fk ON child(pid); CREATE UNIQUE INDEX ix_num ON child(num) INCLUDE(label); CREATE INDEX ix_composite ON child(pid,label); CREATE INDEX ix_partial ON child(num) WHERE pid=1; CREATE FULLTEXT INDEX ix_ft ON child(label); ALTER TABLE child RENAME TO renamed;");
 let old=db.table("renamed").unwrap();let g=db.stats().unwrap().generation;
 run(&mut db,"ALTER TABLE renamed ADD COLUMN title TEXT NOT NULL DEFAULT 'အသစ်'; ALTER TABLE renamed ADD score UNSIGNED DEFAULT 10 CHECK(score>=1); ALTER TABLE renamed ADD COLUMN extra BLOB;");
 let new=db.table("renamed").unwrap();assert_eq!(new.id,old.id);assert_eq!(new.indexes,old.indexes);assert_eq!(new.foreign_keys,old.foreign_keys);assert_eq!(new.retired_names,old.retired_names);assert_eq!(new.constraints.checks().len(),2);
 assert_eq!(rows(&mut db,"SELECT title,score,extra FROM renamed WHERE id=18446744073709551615"),vec![vec![Value::Text("အသစ်".into()),Value::Unsigned(10),Value::Null]]);
 assert_eq!(rows(&mut db,"SELECT label FROM renamed WHERE num=7"),vec![vec![Value::Text("မြန်မာ".into())]]);
 assert_eq!(rows(&mut db,"SELECT title FROM renamed WHERE num=7"),vec![vec![Value::Text("အသစ်".into())]]);
 assert_eq!(rows(&mut db,"SELECT id FROM renamed WHERE label MATCH 'မြန်မာ'"),vec![vec![Value::Unsigned(0)],vec![Value::Unsigned(u64::MAX)]]);
 assert_eq!(rows(&mut db,"SELECT id FROM renamed WHERE pid=1 AND label='မြန်မာ'"),vec![vec![Value::Unsigned(0)],vec![Value::Unsigned(u64::MAX)]]);
 for q in ["ALTER TABLE renamed ADD COLUMN id TEXT","ALTER TABLE renamed ADD COLUMN title BOOLEAN","ALTER TABLE renamed ADD x UNSIGNED NOT NULL","ALTER TABLE renamed ADD x UNSIGNED NOT NULL DEFAULT NULL","ALTER TABLE renamed ADD x TEXT DEFAULT 3","ALTER TABLE renamed ADD x UNSIGNED DEFAULT 0 CHECK(x>0)","ALTER TABLE renamed ADD x UNSIGNED CHECK(score>0)","ALTER TABLE renamed ADD x UNSIGNED REFERENCES parent(id)","UPDATE renamed SET score=0 WHERE id=0","UPDATE renamed SET num=-1 WHERE id=0","DELETE FROM parent WHERE id=1","ALTER TABLE renamed ADD x TEXT; ALTER TABLE renamed ADD x TEXT"]{bad(&mut db,q);}
 assert_eq!(db.table("renamed").unwrap().schema.columns.len(),6);
 sql::execute_prepared(&mut db,"ALTER TABLE renamed ADD COLUMN flag BOOLEAN DEFAULT ?",&[Value::Boolean(true)],|_|Ok(())).unwrap();
 assert!(sql::execute_prepared(&mut db,"ALTER TABLE renamed ADD COLUMN ? TEXT",&[Value::Text("no".into())],|_|Ok(())).is_err());
 run(&mut db,"INSERT INTO renamed(id,num,score) VALUES(1,9,NULL); CREATE INDEX ix_new ON renamed(score); UPDATE renamed SET score=12 WHERE id=1;");
 assert_eq!(rows(&mut db,"SELECT title,score,flag FROM renamed WHERE id=1"),vec![vec![Value::Text("အသစ်".into()),Value::Unsigned(12),Value::Boolean(true)]]);
 assert_eq!(db.check().unwrap(),(2,4));
 let cp=d.path().join("packed.atomdb");let a=d.path().join("backup.enc");let r=d.path().join("restore.atomdb");let selected=d.path().join("selected.atomdb");
 compact::encrypted_relational(&mut db,&cp,b"packed",None).unwrap();backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restore",None).unwrap();
 for (path,pw) in [(&cp,b"packed".as_slice()),(&r,b"restore".as_slice())]{let mut copy=RelDb::open_encrypted(path,pw,None).unwrap();assert_eq!(copy.check().unwrap(),(2,4));assert_eq!(rows(&mut copy,"SELECT score FROM renamed WHERE id=1"),vec![vec![Value::Unsigned(12)]]);bad(&mut copy,"UPDATE renamed SET score=0 WHERE id=1");}
 let prev=db.stats().unwrap().generation;run(&mut db,"ALTER TABLE renamed ADD column last TEXT;");drop(db);
 recovery::relational(&p,&selected,prev,b"source",None,b"selected",None).unwrap();let mut db=RelDb::open_encrypted(&selected,b"selected",None).unwrap();assert_eq!(db.check().unwrap(),(2,4));assert_eq!(db.table("renamed").unwrap().schema.columns.len(),7);assert!(g<prev);
}
#[test]
fn add_column_snapshot_and_bounded_large_batches(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("snapshot.atomdb"),4096).unwrap();
 let mut tx=db.transaction().unwrap();tx.create_table("t",Schema{columns:vec![Column{name:"v".into(),data_type:Type::Blob,nullable:false}]}).unwrap();
 let payload=vec![42;8192];tx.bulk_insert_sorted("t",(0..1200u64).chain(std::iter::once(u64::MAX)).map(|id|Ok(Row{id,values:vec![Value::Blob(payload.clone())]}))).unwrap();tx.commit().unwrap();
 let db=SharedRelDb::new(db).unwrap();let old=db.snapshot().unwrap();let id=old.table("t").unwrap().id;
 db.write(|tx|tx.add_column("t",Column{name:"new_value".into(),data_type:Type::Unsigned,nullable:false},Some(Value::Unsigned(9)),vec![])).unwrap();
 let now=db.snapshot().unwrap();assert_eq!(now.table("t").unwrap().id,id);assert_eq!(old.table("t").unwrap().schema.columns.len(),1);assert_eq!(now.table("t").unwrap().schema.columns.len(),2);
 for i in [0,511,512,1024,1199,u64::MAX]{assert_eq!(old.get("t",i).unwrap().unwrap().values,vec![Value::Blob(payload.clone())]);assert_eq!(now.get("t",i).unwrap().unwrap().values,vec![Value::Blob(payload.clone()),Value::Unsigned(9)]);}
 assert!(db.write(|tx|{tx.add_column("t",Column{name:"rollback".into(),data_type:Type::Text,nullable:true},None,vec![])?;tx.add_column("t",Column{name:"id".into(),data_type:Type::Text,nullable:true},None,vec![])}).is_err());
 assert_eq!(db.snapshot().unwrap().table("t").unwrap().schema.columns.len(),2);
}
#[test]
fn maximum_row_migration_failure_and_empty_table_validation(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("max.atomdb"),4096).unwrap();
 let mut tx=db.transaction().unwrap();tx.create_table("t",Schema{columns:vec![Column{name:"v".into(),data_type:Type::Blob,nullable:false}]}).unwrap();
 tx.insert("t",Row{id:1,values:vec![Value::Blob(vec![17;16*1024*1024-13])]}).unwrap();tx.commit().unwrap();
 bad(&mut db,"ALTER TABLE t ADD COLUMN b TEXT");assert_eq!(db.table("t").unwrap().schema.columns.len(),1);assert_eq!(db.get("t",1).unwrap().unwrap().values[0],Value::Blob(vec![17;16*1024*1024-13]));
 run(&mut db,"CREATE TABLE e(id UNSIGNED PRIMARY KEY,v TEXT); ALTER TABLE e ADD COLUMN n INTEGER DEFAULT NULL; ALTER TABLE e ADD flag BOOLEAN NOT NULL DEFAULT true;");
 bad(&mut db,"ALTER TABLE e ADD COLUMN x UNSIGNED NOT NULL");bad(&mut db,"ALTER TABLE e ADD COLUMN x INTEGER DEFAULT -1 CHECK(x>=0)");run(&mut db,"INSERT INTO e(id) VALUES(1);");
 assert_eq!(rows(&mut db,"SELECT n,flag FROM e"),vec![vec![Value::Null,Value::Boolean(true)]]);
 assert_eq!(db.check().unwrap(),(2,2));
}
