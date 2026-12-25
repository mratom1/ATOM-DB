use atomdb::{relational::{RelDb,Value,Row,IndexKeyKind},sql::{self,Event},backup,compact,recovery};
fn script(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
fn rows(db:&mut RelDb,s:&str,p:&[Value])->Vec<Vec<Value>>{let mut r=vec![];sql::execute_prepared(db,s,p,|e|{if let Event::Row(row)=e{r.push(row);}Ok(())}).unwrap();r}
fn ids(db:&mut RelDb,s:&str,p:&[Value])->Vec<u64>{rows(db,s,p).into_iter().map(|r|match r[0]{Value::Unsigned(i)=>i,_=>panic!()}).collect()}
fn plan(db:&mut RelDb,s:&str)->String{match &rows(db,s,&[])[0][0]{Value::Text(s)=>s.clone(),_=>panic!()}}
#[test]
fn exact_unicode_token_membership_scan_vs_index_normalization_and_boundaries(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("text.atomdb");let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, body TEXT,n INTEGER); INSERT INTO t VALUES(1,'မြန်မာ စကားလုံး၊ HELLO hello',7),(2,'မြန်မာစာ goodbye',8),(3,'hello, world မြန်မာ။',9),(4,'É é 😀',10),(5,NULL,11),(18446744073709551615,'hello HELLO',12); CREATE INDEX ix_exact ON t(body);");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE body MATCH 'hello'"),"TABLE SCAN");
    let expected=ids(&mut db,"SELECT id FROM t WHERE body MATCH ?",&[Value::Text("HELLO!".into())]);assert_eq!(expected,vec![1,3,u64::MAX]);
    script(&mut db,"CREATE FULLTEXT INDEX ix_search ON t(body);");
    let t=db.table("t").unwrap();assert!(t.indexes.iter().any(|i|i.key_kind==IndexKeyKind::FullTextHash));assert_eq!(t.indexes.len(),2);
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE body MATCH 'hello'"),"FULLTEXT TOKEN HASH B+ POSTING LOOKUP ix_search");
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH ? ORDER BY id ASC",&[Value::Text("HELLO!".into())]),expected);
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH 'မြန်မာ'",&[]),vec![1,3]);
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH 'စကားလုံး'",&[]),vec![1]);
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH 'မြန်မာစာ'",&[]),vec![2]);
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH 'é'",&[]),vec![4]);
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH 'é'",&[]),vec![4]);
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH '😀'",&[]),vec![4]);
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH 'hello' AND n>7",&[]),vec![3,u64::MAX]);
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH 'hello' AND body MATCH 'မြန်မာ'",&[]),vec![1,3]);
    assert_eq!(rows(&mut db,"SELECT COUNT(*) FROM t WHERE body MATCH 'hello'",&[]),vec![vec![Value::Unsigned(3)]]);
    assert_eq!(rows(&mut db,"SELECT SUM(n) FROM t WHERE body MATCH 'hello'",&[]),vec![vec![Value::Integer(28)]]);
    assert_eq!(rows(&mut db,"SELECT DISTINCT n FROM t WHERE body MATCH 'hello' ORDER BY n DESC",&[]),vec![vec![Value::Integer(12)],vec![Value::Integer(9)],vec![Value::Integer(7)]]);
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE body='hello HELLO'"),"TEXT HASH B+ EQUALITY LOOKUP ix_exact");
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body='hello HELLO'",&[]),vec![u64::MAX]);
    for bad in ["SELECT id FROM t WHERE body MATCH 'hello hello'","SELECT id FROM t WHERE body MATCH 'hello world'","SELECT id FROM t WHERE body MATCH '။'","SELECT id FROM t WHERE n MATCH '7'","CREATE FULLTEXT INDEX duplicate ON t(body)","CREATE FULLTEXT INDEX wrong ON t(n)"]{
        assert!(sql::execute_script(&mut db,bad,|_|Ok(())).is_err(),"{bad}");
    }
    assert_eq!(db.check().unwrap(),(1,6));drop(db);
    let mut db=RelDb::open_encrypted(&p,b"fixture",None).unwrap();assert_eq!(db.check().unwrap(),(1,6));
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH 'hello'",&[]),expected);
}
#[test]
fn fulltext_update_delete_null_and_bounded_atomic_rollback(){
    let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("t.atomdb"),4096).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,body TEXT); INSERT INTO t VALUES(1,'one one two'),(2,'one three'),(3,NULL); CREATE FULLTEXT INDEX ix ON t(body);");
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH 'one'",&[]),vec![1,2]);
    script(&mut db,"UPDATE t SET body='TWO two four' WHERE id=1; DELETE FROM t WHERE id=2; UPDATE t SET body='one five' WHERE id=3; REINDEX ix;");
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH 'one'",&[]),vec![3]);assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH 'two'",&[]),vec![1]);
    let g=db.stats().unwrap().generation;
    let mut tx=db.transaction().unwrap();tx.insert("t",Row{id:4,values:vec![Value::Text("transient".into())]}).unwrap();
    assert!(tx.update("t",Row{id:1,values:vec![Value::Text("a".repeat(257))]}).is_err());assert!(tx.commit().is_err());assert_eq!(db.stats().unwrap().generation,g);
    assert!(db.get("t",4).unwrap().is_none());assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH 'two'",&[]),vec![1]);
    let oversized=(0..1025).map(|i|format!("t{i} ")).collect::<String>();
    let mut tx=db.transaction().unwrap();assert!(tx.insert("t",Row{id:5,values:vec![Value::Text(oversized)]}).is_err());assert!(tx.commit().is_err());
    assert_eq!(db.check().unwrap(),(1,2));
    script(&mut db,"DROP INDEX ix;");assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE body MATCH 'one'"),"TABLE SCAN");
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH 'one'",&[]),vec![3]);
}
#[test]
fn encrypted_fulltext_backup_compaction_recovery_and_large_membership_batches(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("source.atomdb");let c=d.path().join("packed.atomdb");let a=d.path().join("archive.enc");let r=d.path().join("restored.atomdb");let old=d.path().join("old.atomdb");
    let mut db=RelDb::create_encrypted(&p,8192,b"source",None).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,body TEXT); INSERT INTO t VALUES(1,'မြန်မာ hello'),(2,'မြန်မာ world'),(3,'other hello');");
    // Multiple rows each contribute 1024 distinct tokens, forcing pair batch rollover.
    let tokens=(0..1024).map(|i|format!("x{i}")).collect::<Vec<_>>().join(" ");
    let mut tx=db.transaction().unwrap();tx.insert("t",Row{id:4,values:vec![Value::Text(tokens.clone())]}).unwrap();tx.insert("t",Row{id:5,values:vec![Value::Text(tokens)]}).unwrap();tx.create_fulltext_index("ix","t","body").unwrap();tx.commit().unwrap();
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE body MATCH 'x1023'",&[]),vec![4,5]);
    let gen_before=db.stats().unwrap().generation;script(&mut db,"UPDATE t SET body='different' WHERE id=1; INSERT INTO t VALUES(6,'မြန်မာ new');");
    compact::encrypted_relational(&mut db,&c,b"packed",None).unwrap();backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restored",None).unwrap();
    let mut c=RelDb::open_encrypted(&c,b"packed",None).unwrap();let mut r=RelDb::open_encrypted(&r,b"restored",None).unwrap();
    for copy in [&mut c,&mut r]{assert_eq!(copy.check().unwrap(),(1,6));assert_eq!(ids(copy,"SELECT id FROM t WHERE body MATCH 'မြန်မာ'",&[]),vec![2,6]);assert_eq!(ids(copy,"SELECT id FROM t WHERE body MATCH 'x1023'",&[]),vec![4,5]);}
    drop(db);recovery::relational(&p,&old,gen_before,b"source",None,b"recovered",None).unwrap();let mut old=RelDb::open_encrypted(&old,b"recovered",None).unwrap();
    assert_eq!(old.check().unwrap(),(1,5));assert_eq!(ids(&mut old,"SELECT id FROM t WHERE body MATCH 'မြန်မာ'",&[]),vec![1,2]);
}
