use atomdb::{relational::{RelDb,Schema,Column,Row,Type,Value},sql::{execute_script,execute_prepared,Event},backup,compact,recovery};
fn script(db:&mut RelDb,s:&str){execute_script(db,s,|_|Ok(())).unwrap();}
fn rows(db:&mut RelDb,s:&str)->Vec<Vec<Value>>{let mut out=Vec::new();execute_script(db,s,|ev|{if let Event::Row(r)=ev{out.push(r);}Ok(())}).unwrap();out}
fn plan(db:&mut RelDb,s:&str)->String{match &rows(db,s)[0][0]{Value::Text(x)=>x.clone(),_=>panic!("expected plan")}}
#[test]
fn large_duplicate_postings_full_u64_ids_numeric_ranges_and_nulls(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("duplicates.atomdb");
    let mut db=RelDb::create(&p,4096).unwrap();
    let mut tx=db.transaction().unwrap();
    tx.create_table("t",Schema{columns:vec![Column{name:"n".into(),data_type:Type::Integer,nullable:true}]}).unwrap();
    tx.bulk_insert_sorted("t",(0..5000u64).map(|id|Ok(Row{id,values:vec![Value::Integer(-7)]}))).unwrap();
    tx.insert("t",Row{id:u64::MAX-2,values:vec![Value::Integer(i64::MIN)]}).unwrap();
    tx.insert("t",Row{id:u64::MAX-1,values:vec![Value::Null]}).unwrap();
    tx.insert("t",Row{id:u64::MAX,values:vec![Value::Integer(-7)]}).unwrap();
    tx.create_index("ix","t","n").unwrap();tx.commit().unwrap();
    assert_eq!(db.check().unwrap(),(1,5003));
    let ix=db.table("t").unwrap().indexes[0].clone();
    assert!(!ix.unique);assert_eq!((ix.distinct_values,ix.entries),(2,5002));
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE n=-7"),"NONUNIQUE B+ POSTING TREE LOOKUP ix");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE n<=-7"),"NONUNIQUE B+ POSTING TREE RANGE ix");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE n<=-7 ORDER BY id"),"TABLE SCAN");
    assert_eq!(rows(&mut db,"SELECT COUNT(*) FROM t WHERE n=-7"),vec![vec![Value::Unsigned(5001)]]);
    assert_eq!(rows(&mut db,"SELECT id FROM t WHERE n=-7 LIMIT 3"),vec![vec![Value::Unsigned(0)],vec![Value::Unsigned(1)],vec![Value::Unsigned(2)]]);
    assert_eq!(rows(&mut db,"SELECT id FROM t WHERE n<-7"),vec![vec![Value::Unsigned(u64::MAX-2)]]);
    assert_eq!(rows(&mut db,"SELECT id FROM t WHERE n IS NULL"),vec![vec![Value::Unsigned(u64::MAX-1)]]);
    let mut ids=Vec::new();db.scan_posting_range("t","n",&Value::Integer(-7),&Value::Integer(-7),|r|{ids.push(r.id);Ok(true)}).unwrap();
    assert_eq!(ids.len(),5001);assert_eq!(ids[5000],u64::MAX);assert_eq!(&ids[..5000],&(0..5000).collect::<Vec<_>>());
    assert!(db.lookup_unique("t","n",&Value::Integer(-7)).is_err());
    drop(db);
    let mut db=RelDb::open(&p).unwrap();assert_eq!(db.check().unwrap(),(1,5003));
    let mut result=Vec::new();
    execute_prepared(&mut db,"SELECT id FROM t WHERE n=? LIMIT 2",&[Value::Integer(-7)],|ev|{if let Event::Row(v)=ev{result.push(v);}Ok(())}).unwrap();
    assert_eq!(result,vec![vec![Value::Unsigned(0)],vec![Value::Unsigned(1)]]);
}
#[test]
fn mixed_unique_posting_indexes_atomic_updates_rollback_rebuild_drop(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("mixed.atomdb");
    let mut db=RelDb::create(&p,4096).unwrap();
    script(&mut db,"CREATE TABLE t (id INTEGER PRIMARY KEY, u UNSIGNED, g INTEGER); INSERT INTO t VALUES(1,10,2),(2,20,2),(3,30,4),(4,NULL,NULL); CREATE UNIQUE INDEX iu ON t(u);");
    assert!(db.table("t").unwrap().indexes[0].unique);
    script(&mut db,"CREATE INDEX ig ON t(g);");
    assert_eq!(db.table("t").unwrap().indexes.len(),2);
    let generation=db.stats().unwrap().generation;
    assert!(execute_script(&mut db,"BEGIN; UPDATE t SET g=4 WHERE id=1; INSERT INTO t VALUES(5,20,4); COMMIT;",|_|Ok(())).is_err());
    assert_eq!(db.stats().unwrap().generation,generation);
    assert_eq!(rows(&mut db,"SELECT id FROM t WHERE g=2"),vec![vec![Value::Unsigned(1)],vec![Value::Unsigned(2)]]);
    script(&mut db,"UPDATE t SET g=4 WHERE id=1; UPDATE t SET g=NULL WHERE id=2; INSERT INTO t VALUES(5,50,4),(6,60,4); DELETE FROM t WHERE id=3; REINDEX ig;");
    assert_eq!(rows(&mut db,"SELECT id FROM t WHERE g=4"),vec![vec![Value::Unsigned(1)],vec![Value::Unsigned(5)],vec![Value::Unsigned(6)]]);
    assert!(rows(&mut db,"SELECT id FROM t WHERE g=2").is_empty());
    assert_eq!(db.check().unwrap(),(1,5));
    let t=db.table("t").unwrap();let i=t.indexes.iter().find(|x|x.name=="ig").unwrap();assert_eq!((i.distinct_values,i.entries),(1,3));
    script(&mut db,"DROP INDEX ig;");
    let t=db.table("t").unwrap();assert_eq!(t.indexes.len(),1);assert!(t.indexes[0].unique);
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE g=4"),"TABLE SCAN");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE u=10"),"UNIQUE B+ TREE LOOKUP iu");
    assert_eq!(db.check().unwrap(),(1,5));
}
#[test]
fn encrypted_postings_compaction_backup_restore_and_selected_recovery(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("encrypted.atomdb");
    let c=dir.path().join("compact.atomdb");let a=dir.path().join("backup.atomenc");let r=dir.path().join("restore.atomdb");let old=dir.path().join("old.atomdb");
    let mut db=RelDb::create_encrypted(&p,8192,b"source",None).unwrap();
    script(&mut db,"CREATE TABLE t (id INTEGER PRIMARY KEY, u UNSIGNED, g INTEGER, label TEXT); INSERT INTO t VALUES(1,10,7,'မြန်မာ'),(2,20,7,'b'),(3,30,8,'c'); CREATE UNIQUE INDEX iu ON t(u); CREATE INDEX ig ON t(g);");
    let g=db.stats().unwrap().generation;
    script(&mut db,"UPDATE t SET g=8 WHERE id=1; INSERT INTO t VALUES(4,40,8,'d'); DELETE FROM t WHERE id=2;");
    let expected=rows(&mut db,"SELECT id,label FROM t WHERE g=8");
    let rep=compact::encrypted_relational(&mut db,&c,b"compact",None).unwrap();assert_eq!(rep.records,3);
    backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restore",None).unwrap();
    let mut c=RelDb::open_encrypted(&c,b"compact",None).unwrap();let mut r=RelDb::open_encrypted(&r,b"restore",None).unwrap();
    for out in [&mut c,&mut r] {
        assert_eq!(out.check().unwrap(),(1,3));
        assert_eq!(rows(out,"SELECT id,label FROM t WHERE g=8"),expected);
        assert_eq!(plan(out,"EXPLAIN SELECT id FROM t WHERE g=8"),"NONUNIQUE B+ POSTING TREE LOOKUP ig");
        assert!(execute_script(out,"INSERT INTO t VALUES(9,40,8,'duplicate unique')",|_|Ok(())).is_err());
    }
    drop(db);
    recovery::relational(&p,&old,g,b"source",None,b"recovered",None).unwrap();
    let mut old=RelDb::open_encrypted(&old,b"recovered",None).unwrap();
    assert_eq!(old.check().unwrap(),(1,3));
    assert_eq!(rows(&mut old,"SELECT id FROM t WHERE g=7"),vec![vec![Value::Unsigned(1)],vec![Value::Unsigned(2)]]);
    assert_eq!(rows(&mut old,"SELECT id FROM t WHERE g=8"),vec![vec![Value::Unsigned(3)]]);
}
