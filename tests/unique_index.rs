use atomdb::{relational::{RelDb,Value,Row},sql::{execute_script,execute_prepared,Event},compact,backup,recovery};
fn script(db:&mut RelDb,s:&str){execute_script(db,s,|_|Ok(())).unwrap();}
fn rows(db:&mut RelDb,s:&str)->Vec<Vec<Value>>{let mut out=Vec::new();execute_script(db,s,|ev|{if let Event::Row(r)=ev{out.push(r);}Ok(())}).unwrap();out}
fn plan(db:&mut RelDb,s:&str)->String{match &rows(db,s)[0][0]{Value::Text(x)=>x.clone(),_=>panic!("expected plan")}}
#[test]
fn unique_numeric_ddl_reopen_range_null_and_explain(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("index.atomdb");
    let mut db=RelDb::create(&p,4096).unwrap();
    script(&mut db,"CREATE TABLE items (id INTEGER PRIMARY KEY, score INTEGER, number UNSIGNED, label TEXT); INSERT INTO items VALUES (1,20,18446744073709551615,'မြန်မာ'),(2,-7,0,'b'),(3,NULL,NULL,'c'),(4,NULL,NULL,'d'),(5,-9223372036854775808,3,'e'),(6,9223372036854775807,4,'f');");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT * FROM items WHERE score=-7"),"TABLE SCAN");
    script(&mut db,"CREATE UNIQUE INDEX ix_score ON items(score); CREATE UNIQUE INDEX ix_number ON items(number);");
    assert_eq!(db.check().unwrap(),(1,6));
    assert_eq!(plan(&mut db,"EXPLAIN SELECT * FROM items WHERE score=-7"),"UNIQUE B+ TREE LOOKUP ix_score");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT * FROM items WHERE score>=-7"),"UNIQUE B+ TREE RANGE ix_score");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT * FROM items WHERE score>=-7 ORDER BY id"),"TABLE SCAN");
    assert_eq!(rows(&mut db,"SELECT id FROM items WHERE score>=-7"),vec![vec![Value::Unsigned(2)],vec![Value::Unsigned(1)],vec![Value::Unsigned(6)]]);
    assert_eq!(rows(&mut db,"SELECT id FROM items WHERE score>=-7 ORDER BY id"),vec![vec![Value::Unsigned(1)],vec![Value::Unsigned(2)],vec![Value::Unsigned(6)]]);
    assert_eq!(rows(&mut db,"SELECT id FROM items WHERE score<-9223372036854775808"),Vec::<Vec<Value>>::new());
    assert_eq!(rows(&mut db,"SELECT id FROM items WHERE number>18446744073709551615"),Vec::<Vec<Value>>::new());
    assert_eq!(rows(&mut db,"SELECT id FROM items WHERE score IS NULL"),vec![vec![Value::Unsigned(3)],vec![Value::Unsigned(4)]]);
    let mut prepared=Vec::new();
    execute_prepared(&mut db,"SELECT id,label FROM items WHERE score=?",&[Value::Integer(20)],|ev|{if let Event::Row(r)=ev{prepared.push(r);}Ok(())}).unwrap();
    assert_eq!(prepared,vec![vec![Value::Unsigned(1),Value::Text("မြန်မာ".into())]]);
    drop(db);
    let mut db=RelDb::open(&p).unwrap();
    assert_eq!(db.table("items").unwrap().indexes.len(),2);
    assert_eq!(db.lookup_unique("items","number",&Value::Unsigned(u64::MAX)).unwrap().unwrap().id,1);
    let mut ids=Vec::new();db.scan_unique_range("items","score",&Value::Integer(i64::MIN),&Value::Integer(-7),|r|{ids.push(r.id);Ok(true)}).unwrap();
    assert_eq!(ids,vec![5,2]);
    script(&mut db,"REINDEX ix_score; DROP INDEX ix_number;");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT * FROM items WHERE number=0"),"TABLE SCAN");
    assert_eq!(db.check().unwrap(),(1,6));
    script(&mut db,"DROP INDEX ix_score;");
    assert!(db.table("items").unwrap().indexes.is_empty());
}
#[test]
fn uniqueness_updates_deletes_insert_many_rollback_and_failed_creation(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("tx.atomdb");
    let mut db=RelDb::create(&p,4096).unwrap();
    script(&mut db,"CREATE TABLE t (id INTEGER PRIMARY KEY, v INTEGER); INSERT INTO t VALUES (1,10),(2,10);");
    assert!(execute_script(&mut db,"CREATE UNIQUE INDEX i ON t(v)",|_|Ok(())).is_err());
    assert!(db.table("t").unwrap().indexes.is_empty());
    script(&mut db,"UPDATE t SET v=20 WHERE id=2; CREATE UNIQUE INDEX i ON t(v);");
    let g=db.stats().unwrap().generation;
    assert!(execute_script(&mut db,"BEGIN; INSERT INTO t VALUES (3,30); INSERT INTO t VALUES (4,20); COMMIT;",|_|Ok(())).is_err());
    assert_eq!(db.stats().unwrap().generation,g);
    assert!(db.get("t",3).unwrap().is_none());
    assert!(db.lookup_unique("t","v",&Value::Integer(30)).unwrap().is_none());
    assert!(execute_script(&mut db,"UPDATE t SET v=20 WHERE id=1",|_|Ok(())).is_err());
    assert_eq!(db.lookup_unique("t","v",&Value::Integer(10)).unwrap().unwrap().id,1);
    script(&mut db,"UPDATE t SET v=-10 WHERE id=1; UPDATE t SET v=NULL WHERE id=2; INSERT INTO t VALUES (3,20),(4,NULL); DELETE FROM t WHERE id=1;");
    assert!(db.lookup_unique("t","v",&Value::Integer(-10)).unwrap().is_none());
    assert_eq!(db.lookup_unique("t","v",&Value::Integer(20)).unwrap().unwrap().id,3);
    assert_eq!(db.check().unwrap(),(1,3));
    let mut tx=db.transaction().unwrap();
    assert!(tx.insert("t",Row{id:9,values:vec![Value::Integer(20)]}).is_err());
    assert!(tx.commit().is_err());
    assert_eq!(db.check().unwrap(),(1,3));
    assert!(execute_script(&mut db,"CREATE INDEX nonunique ON t(v)",|_|Ok(())).is_err());
}
#[test]
fn indexed_encrypted_backup_compaction_recovery_preserve_index_metadata_and_rows(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("protected.atomdb");
    let compacted=dir.path().join("compact.atomdb");let archive=dir.path().join("backup.atomenc");let restore=dir.path().join("restore.atomdb");let recovered=dir.path().join("recover.atomdb");
    let mut db=RelDb::create_encrypted(&p,8192,b"source",None).unwrap();
    script(&mut db,"CREATE TABLE t (id INTEGER PRIMARY KEY, number UNSIGNED, word TEXT); INSERT INTO t VALUES (1,70,'မြန်မာ'),(2,99,'b'); CREATE UNIQUE INDEX ix ON t(number);");
    let g=db.stats().unwrap().generation;
    script(&mut db,"UPDATE t SET number=77 WHERE id=1; INSERT INTO t VALUES (3,123,'c');");
    compact::encrypted_relational(&mut db,&compacted,b"compact",None).unwrap();
    backup::relational(&mut db,&archive,b"backup",None).unwrap();
    backup::restore_encrypted(&archive,&restore,b"backup",None,b"restore",None).unwrap();
    let mut compacted=RelDb::open_encrypted(&compacted,b"compact",None).unwrap();
    let mut restored=RelDb::open_encrypted(&restore,b"restore",None).unwrap();
    for d in [&mut compacted,&mut restored] {
        assert_eq!(d.check().unwrap(),(1,3));
        assert_eq!(d.table("t").unwrap().indexes[0].name,"ix");
        assert_eq!(d.lookup_unique("t","number",&Value::Unsigned(77)).unwrap().unwrap().id,1);
        assert!(execute_script(d,"INSERT INTO t VALUES (8,77,'fail')",|_|Ok(())).is_err());
    }
    drop(db);
    recovery::relational(&p,&recovered,g,b"source",None,b"recovered",None).unwrap();
    let mut r=RelDb::open_encrypted(&recovered,b"recovered",None).unwrap();
    assert_eq!(r.check().unwrap(),(1,2));
    assert_eq!(r.lookup_unique("t","number",&Value::Unsigned(70)).unwrap().unwrap().id,1);
    assert!(r.lookup_unique("t","number",&Value::Unsigned(77)).unwrap().is_none());
}

#[test]
fn monotonic_and_unsorted_unique_across_batches_and_duplicate_rollback(){
    let d=tempfile::tempdir().unwrap();
    let mut db=RelDb::create_encrypted(d.path().join("pack.atomdb"),4096,b"fixture",None).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, a UNSIGNED, b UNSIGNED, label TEXT);");
    let n=8192u64;
    let mut tx=db.transaction().unwrap();
    tx.bulk_insert_sorted("t",(0..n).map(|id| Ok(Row{id,values:vec![Value::Unsigned(id),Value::Unsigned((id*8191)%n),Value::Text(format!("row-{id}"))]}))).unwrap();
    tx.commit().unwrap();
    // Ascending keys (direct packed path), descending keys (authenticated sort).
    script(&mut db,"CREATE UNIQUE INDEX ix_a ON t(a); CREATE UNIQUE INDEX ix_b ON t(b) INCLUDE(label);");
    assert_eq!(db.check().unwrap(),(1,n));
    assert_eq!(rows(&mut db,"SELECT id FROM t WHERE a=1024"),vec![vec![Value::Unsigned(1024)]]);
    assert_eq!(rows(&mut db,"SELECT label FROM t WHERE b=1"),vec![vec![Value::Text("row-8191".into())]]);
    script(&mut db,"DROP INDEX ix_a; DROP INDEX ix_b; UPDATE t SET a=1023 WHERE id=1024;");
    let g=db.stats().unwrap().generation;
    assert!(execute_script(&mut db,"CREATE UNIQUE INDEX ix_a ON t(a)",|_|Ok(())).is_err());
    assert_eq!(db.stats().unwrap().generation,g);
    assert!(db.table("t").unwrap().indexes.is_empty());
    // Non-adjacent duplicate after the unsorted fallback.
    script(&mut db,"UPDATE t SET b=0 WHERE id=8191;");
    let g=db.stats().unwrap().generation;
    assert!(execute_script(&mut db,"CREATE UNIQUE INDEX ix_b ON t(b) INCLUDE(label)",|_|Ok(())).is_err());
    assert_eq!(db.stats().unwrap().generation,g);
    assert!(db.table("t").unwrap().indexes.is_empty());
    assert_eq!(db.check().unwrap(),(1,n));
}
