use atomdb::{relational::{RelDb,Row,Value,Schema,Type,Column,TableConstraints,CheckOp},sql::{self,Event},backup,compact,recovery,snapshot::SharedRelDb};
fn script(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
fn rows(db:&mut RelDb,s:&str,p:&[Value])->Vec<Vec<Value>>{let mut r=vec![];sql::execute_prepared(db,s,p,|e|{if let Event::Row(row)=e{r.push(row);}Ok(())}).unwrap();r}
fn fail(db:&mut RelDb,s:&str){let g=db.stats().unwrap().generation;assert!(sql::execute_script(db,s,|_|Ok(())).is_err(),"{s}");assert_eq!(db.stats().unwrap().generation,g);}
#[test]
fn persisted_typed_defaults_checks_column_lists_and_atomic_sql(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("a.atomdb");let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, n INTEGER NOT NULL DEFAULT 7 CHECK(n>=0) CHECK(n<=10), word TEXT DEFAULT 'မြန်မာ', active BOOLEAN NOT NULL DEFAULT true CHECK(active=true), score REAL CHECK(score>0.0), raw BLOB DEFAULT x'00ff');");
    script(&mut db,"INSERT INTO t(id) VALUES(1); INSERT INTO t(word,id,n) VALUES('other',2,10); INSERT INTO t VALUES(3,DEFAULT,NULL,DEFAULT,2.5,DEFAULT); CREATE INDEX ix ON t(n); CREATE FULLTEXT INDEX ix_search ON t(word);");
    assert_eq!(rows(&mut db,"SELECT * FROM t WHERE id=1",&[]),vec![vec![Value::Unsigned(1),Value::Integer(7),Value::Text("မြန်မာ".into()),Value::Boolean(true),Value::Null,Value::Blob(vec![0,255])]]);
    assert_eq!(rows(&mut db,"SELECT word,n,score FROM t WHERE id=3",&[]),vec![vec![Value::Null,Value::Integer(7),Value::Real(2.5)]]);
    sql::execute_prepared(&mut db,"INSERT INTO t(id,n,word) VALUES(?,?,?)",&[Value::Unsigned(4),Value::Integer(0),Value::Text("hello".into())],|_|Ok(())).unwrap();
    for bad in [
        "INSERT INTO t(id,n) VALUES(5,1),(6,-1)",
        "INSERT INTO t(id,n) VALUES(5,11)",
        "INSERT INTO t(id,n) VALUES(5,NULL)",
        "INSERT INTO t(id,active) VALUES(5,false)",
        "INSERT INTO t(id,score) VALUES(5,0.0)",
        "INSERT INTO t(id,n,n) VALUES(5,1,2)",
        "INSERT INTO t(n) VALUES(5)",
        "INSERT INTO t(id,absent) VALUES(5,1)",
        "INSERT INTO t(id) VALUES(DEFAULT)",
        "INSERT INTO t VALUES(5,1)",
        "UPDATE t SET n=-1 WHERE id=1",
        "CREATE TABLE bad(id INTEGER PRIMARY KEY, x INTEGER DEFAULT 1 DEFAULT 2)",
        "CREATE TABLE bad(id INTEGER PRIMARY KEY, x INTEGER CHECK(y>0))",
        "CREATE TABLE bad(id INTEGER PRIMARY KEY, x TEXT CHECK(x>'z'))",
        "CREATE TABLE bad(id INTEGER PRIMARY KEY, x INTEGER CHECK(x=NULL))",
        "CREATE TABLE bad(id INTEGER PRIMARY KEY, x INTEGER NOT NULL DEFAULT NULL)",
        "CREATE TABLE bad(id INTEGER PRIMARY KEY, x INTEGER CHECK(x>0 AND x<10))",
    ]{fail(&mut db,bad);}
    assert_eq!(db.check().unwrap(),(1,4));let constraints=db.table("t").unwrap().constraints;assert_eq!(constraints.defaults().len(),4);assert_eq!(constraints.checks().len(),4);
    drop(db);let mut db=RelDb::open_encrypted(&p,b"fixture",None).unwrap();assert_eq!(db.table("t").unwrap().constraints,constraints);
    assert_eq!(rows(&mut db,"SELECT id FROM t WHERE word MATCH 'မြန်မာ'",&[]),vec![vec![Value::Unsigned(1)]]);assert_eq!(db.check().unwrap(),(1,4));
    script(&mut db,"CREATE TABLE required(id UNSIGNED PRIMARY KEY, n INTEGER NOT NULL);");fail(&mut db,"INSERT INTO required(id) VALUES(1)");fail(&mut db,"INSERT INTO required VALUES(1,DEFAULT)");
}
#[test]
fn native_single_batch_bulk_update_constraints_and_snapshot(){
    let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("plain.atomdb"),4096).unwrap();
    let schema=Schema{columns:vec![Column{name:"n".into(),data_type:Type::Unsigned,nullable:false}]};
    let constraints=TableConstraints::new(&schema,vec![(0,Value::Unsigned(2))],vec![(0,CheckOp::Ge,Value::Unsigned(1))]).unwrap();
    assert!(TableConstraints::new(&schema,vec![(0,Value::Real(f64::NAN))],vec![]).is_err());
    let row=|id,n|Row{id,values:vec![Value::Unsigned(n)]};let mut tx=db.transaction().unwrap();tx.create_table_with_constraints("t",schema.clone(),constraints).unwrap();tx.commit().unwrap();
    let g=db.stats().unwrap().generation;
    let mut tx=db.transaction().unwrap();assert!(tx.bulk_insert_sorted("t",vec![Ok(row(1,1)),Ok(row(2,0))]).is_err());assert!(tx.commit().is_err());
    assert_eq!(db.stats().unwrap().generation,g);assert_eq!(db.check().unwrap(),(1,0));
    let mut tx=db.transaction().unwrap();assert!(tx.insert_many("t",vec![Ok(row(1,1)),Ok(row(2,0))]).is_err());assert!(tx.commit().is_err());assert_eq!(db.check().unwrap(),(1,0));
    let mut tx=db.transaction().unwrap();assert!(tx.insert("t",row(1,0)).is_err());assert!(tx.commit().is_err());
    let mut tx=db.transaction().unwrap();tx.bulk_insert_sorted("t",(1..=100).map(|i|Ok(row(i,i)))).unwrap();tx.insert_with_defaults("t",101,vec![None]).unwrap();tx.commit().unwrap();
    assert_eq!(db.get("t",101).unwrap(),Some(row(101,2)));
    let mut tx=db.transaction().unwrap();assert!(tx.update("t",row(1,0)).is_err());assert!(tx.commit().is_err());
    assert_eq!(db.get("t",1).unwrap(),Some(row(1,1)));assert_eq!(db.check().unwrap(),(1,101));
    let shared=SharedRelDb::new(db).unwrap();let snapshot=shared.snapshot().unwrap();assert_eq!(snapshot.table("t").unwrap().constraints.checks().len(),1);
    assert!(shared.prepared("UPDATE t SET n=0 WHERE id=1",&[],|_|Ok(())).is_err());assert_eq!(snapshot.get("t",1).unwrap(),Some(row(1,1)));
}
#[test]
fn constraints_preserved_backup_compact_recovery_and_indexed_rollback(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("source.atomdb");let c=d.path().join("compact.atomdb");let a=d.path().join("archive.enc");let r=d.path().join("restore.atomdb");let old=d.path().join("old.atomdb");
    let mut db=RelDb::create_encrypted(&p,8192,b"source",None).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, n INTEGER DEFAULT 5 CHECK(n>=0), word TEXT DEFAULT 'မြန်မာ'); INSERT INTO t(id) VALUES(1); CREATE UNIQUE INDEX ix ON t(n) INCLUDE(word);");
    let g=db.stats().unwrap().generation;let expected=db.table("t").unwrap().constraints.clone();script(&mut db,"INSERT INTO t(id,n) VALUES(2,10);");
    compact::encrypted_relational(&mut db,&c,b"compact",None).unwrap();backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restore",None).unwrap();
    let mut c=RelDb::open_encrypted(&c,b"compact",None).unwrap();let mut r=RelDb::open_encrypted(&r,b"restore",None).unwrap();
    for copy in [&mut c,&mut r]{assert_eq!(copy.table("t").unwrap().constraints,expected);assert_eq!(copy.check().unwrap(),(1,2));fail(copy,"INSERT INTO t(id,n) VALUES(3,-10)");fail(copy,"INSERT INTO t(id) VALUES(3)");}
    drop(db);recovery::relational(&p,&old,g,b"source",None,b"old",None).unwrap();let mut old=RelDb::open_encrypted(&old,b"old",None).unwrap();assert_eq!(old.table("t").unwrap().constraints,expected);assert_eq!(old.check().unwrap(),(1,1));fail(&mut old,"UPDATE t SET n=-1 WHERE id=1");
}
