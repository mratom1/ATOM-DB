use atomdb::{relational::{RelDb,Value,Row},sql::{self,Event},backup,compact,recovery};
fn script(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
fn rows(db:&mut RelDb,s:&str,p:&[Value])->Vec<Vec<Value>>{let mut r=vec![];sql::execute_prepared(db,s,p,|e|{if let Event::Row(row)=e{r.push(row);}Ok(())}).unwrap();r}
fn plan(db:&mut RelDb,s:&str)->String{match &rows(db,s,&[])[0][0]{Value::Text(s)=>s.clone(),_=>panic!()}}
#[test]
fn exact_index_only_projection_and_regular_fallback(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("cover.atomdb");let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n INTEGER,word TEXT,b BLOB,active BOOLEAN,r REAL,extra TEXT); INSERT INTO t VALUES(1,-7,'မြန်မာ',x'00ff',true,-0.0,'uncovered'),(2,9,NULL,NULL,false,2.5,'other'),(18446744073709551615,10,'😀',x'01',true,NULL,'max'); CREATE UNIQUE INDEX ix_full ON t(n);");
    let s="SELECT word,n,id,b,active,r FROM t WHERE n=?";
    let expected=rows(&mut db,s,&[Value::Integer(-7)]);
    assert_eq!(plan(&mut db,"EXPLAIN SELECT word,n,id,b,active,r FROM t WHERE n=-7"),"UNIQUE B+ TREE LOOKUP ix_full");
    script(&mut db,"CREATE UNIQUE INDEX ix_cover ON t(n) INCLUDE (r,word,b,active);");
    let t=db.table("t").unwrap();let i=t.indexes.iter().find(|i|i.name=="ix_cover").unwrap();assert_eq!(i.included,vec![1,2,3,4]);
    assert_eq!(plan(&mut db,"EXPLAIN SELECT word,n,id,b,active,r FROM t WHERE n=-7"),"COVERING UNIQUE B+ INDEX-ONLY EQUALITY LOOKUP ix_cover");
    assert_eq!(rows(&mut db,s,&[Value::Integer(-7)]),expected);
    assert_eq!(rows(&mut db,s,&[Value::Integer(9)]),vec![vec![Value::Null,Value::Integer(9),Value::Unsigned(2),Value::Null,Value::Boolean(false),Value::Real(2.5)]]);
    assert_eq!(rows(&mut db,s,&[Value::Integer(10)])[0][2],Value::Unsigned(u64::MAX));
    assert!(rows(&mut db,s,&[Value::Integer(999)]).is_empty());
    assert_eq!(plan(&mut db,"EXPLAIN SELECT word,extra FROM t WHERE n=-7"),"UNIQUE B+ TREE LOOKUP ix_full");
    assert_eq!(rows(&mut db,"SELECT extra FROM t WHERE n=-7",&[]),vec![vec![Value::Text("uncovered".into())]]);
    assert_eq!(plan(&mut db,"EXPLAIN SELECT word FROM t WHERE n=-7 AND active=true"),"UNIQUE B+ TREE LOOKUP ix_full");
    assert_eq!(db.check().unwrap(),(1,3));
    script(&mut db,"DROP INDEX ix_full;");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT extra FROM t WHERE n=-7"),"TABLE SCAN");
    assert_eq!(rows(&mut db,s,&[Value::Integer(-7)]),expected);drop(db);
    let mut db=RelDb::open_encrypted(&p,b"fixture",None).unwrap();assert_eq!(db.check().unwrap(),(1,3));
    assert_eq!(rows(&mut db,s,&[Value::Integer(-7)]),expected);
}
#[test]
fn covering_updates_same_key_key_change_delete_and_atomic_rollback(){
    let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("cover.atomdb"),4096).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n UNSIGNED,word TEXT,extra TEXT); INSERT INTO t VALUES(1,7,'old','x'),(2,8,'keep','y'); CREATE UNIQUE INDEX ic ON t(n) INCLUDE(word);");
    script(&mut db,"UPDATE t SET word='new' WHERE id=1; UPDATE t SET extra='changed' WHERE id=1;");
    assert_eq!(rows(&mut db,"SELECT id,word FROM t WHERE n=7",&[]),vec![vec![Value::Unsigned(1),Value::Text("new".into())]]);
    let g=db.stats().unwrap().generation;
    assert!(sql::execute_script(&mut db,"UPDATE t SET word='transient' WHERE id=1; UPDATE t SET n=8 WHERE id=1;",|_|Ok(())).is_err());
    assert_eq!(db.stats().unwrap().generation,g);
    assert_eq!(rows(&mut db,"SELECT word FROM t WHERE n=7",&[]),vec![vec![Value::Text("new".into())]]);
    script(&mut db,"UPDATE t SET n=9 WHERE id=1; DELETE FROM t WHERE id=2; INSERT INTO t VALUES(3,8,'reused','z'); REINDEX ic;");
    assert!(rows(&mut db,"SELECT word FROM t WHERE n=7",&[]).is_empty());
    assert_eq!(rows(&mut db,"SELECT word FROM t WHERE n=9",&[]),vec![vec![Value::Text("new".into())]]);
    assert_eq!(rows(&mut db,"SELECT word FROM t WHERE n=8",&[]),vec![vec![Value::Text("reused".into())]]);
    assert_eq!(db.check().unwrap(),(1,2));
    for bad in ["CREATE INDEX nonunique ON t(n) INCLUDE(word)","CREATE UNIQUE INDEX duplicate ON t(n) INCLUDE(word,word)","CREATE UNIQUE INDEX keyinclude ON t(n) INCLUDE(n)","CREATE UNIQUE INDEX wrong ON t(word) INCLUDE(n)","CREATE UNIQUE INDEX duplicate ON t(n) INCLUDE(word)","CREATE UNIQUE INDEX invalid ON t(n) INCLUDE(word) WHERE extra='z'"]{
        assert!(sql::execute_script(&mut db,bad,|_|Ok(())).is_err(),"{bad}");
    }
    let mut tx=db.transaction().unwrap();
    assert!(tx.insert("t",Row{id:4,values:vec![Value::Unsigned(11),Value::Text("x".repeat(70_000)),Value::Text("extra".into())]}).is_err());assert!(tx.commit().is_err());assert!(db.get("t",4).unwrap().is_none());
}
#[test]
fn encrypted_covering_backup_compaction_recovery_and_projection_bound(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("source.atomdb");let c=d.path().join("packed.atomdb");let a=d.path().join("archive.atomenc");let r=d.path().join("restored.atomdb");let old=d.path().join("recovered.atomdb");
    let mut db=RelDb::create_encrypted(&p,8192,b"source",None).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n UNSIGNED,word TEXT); INSERT INTO t VALUES(1,1,'မြန်မာ'),(2,2,'ကောင်း'); CREATE UNIQUE INDEX ic ON t(n) INCLUDE(word);");
    let generation=db.stats().unwrap().generation;script(&mut db,"UPDATE t SET word='ပြောင်း' WHERE id=1; INSERT INTO t VALUES(3,3,'new');");
    compact::encrypted_relational(&mut db,&c,b"packed",None).unwrap();
    backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restored",None).unwrap();
    let mut packed=RelDb::open_encrypted(&c,b"packed",None).unwrap();let mut restored=RelDb::open_encrypted(&r,b"restored",None).unwrap();
    for copy in [&mut packed,&mut restored]{
        assert_eq!(copy.check().unwrap(),(1,3));assert_eq!(plan(copy,"EXPLAIN SELECT word FROM t WHERE n=1"),"COVERING UNIQUE B+ INDEX-ONLY EQUALITY LOOKUP ic");assert_eq!(rows(copy,"SELECT word FROM t WHERE n=1",&[]),vec![vec![Value::Text("ပြောင်း".into())]]);
    }
    drop(db);recovery::relational(&p,&old,generation,b"source",None,b"recovered",None).unwrap();let mut old=RelDb::open_encrypted(&old,b"recovered",None).unwrap();assert_eq!(old.check().unwrap(),(1,2));assert_eq!(rows(&mut old,"SELECT word FROM t WHERE n=1",&[]),vec![vec![Value::Text("မြန်မာ".into())]]);
    let mut tx=restored.transaction().unwrap();tx.insert("t",Row{id:4,values:vec![Value::Unsigned(4),Value::Text("x".repeat(60_000))]}).unwrap();tx.commit().unwrap();
    let names=vec!["word".to_owned();20];assert!(restored.lookup_covering("t","ic",&Value::Unsigned(4),&names).is_err());assert_eq!(restored.check().unwrap(),(1,4));
}
