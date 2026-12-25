use atomdb::{relational::{RelDb,Value,IndexKeyKind},sql::{self,Event},backup,compact,recovery};
fn script(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
fn rows(db:&mut RelDb,s:&str,p:&[Value])->Vec<Vec<Value>>{let mut rows=vec![];sql::execute_prepared(db,s,p,|e|{if let Event::Row(r)=e{rows.push(r);}Ok(())}).unwrap();rows}
fn plan(db:&mut RelDb,s:&str)->String{match &rows(db,s,&[])[0][0]{Value::Text(s)=>s.clone(),_=>panic!()}}
fn ids(db:&mut RelDb,s:&str,p:&[Value])->Vec<u64>{rows(db,s,p).into_iter().map(|r|match r[0]{Value::Unsigned(id)=>id,_=>panic!()}).collect()}
#[test]
fn composite_typed_and_order_residual_null_exact_and_single_index_compatibility(){
    let d=tempfile::tempdir().unwrap();let path=d.path().join("data.atomdb");let mut db=RelDb::create_encrypted(&path,4096,b"fixture",None).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, word TEXT, n INTEGER, flag BOOLEAN, b BLOB, r REAL); INSERT INTO t VALUES(1,'မြန်မာ',-2,true,x'00ff',0.0),(2,'မြန်မာ',-2,false,x'00ff',-0.0),(3,'မြန်မာ',7,true,x'01',1.0),(4,'other',-2,true,x'00ff',0.0),(5,NULL,-2,true,x'00ff',0.0),(6,'မြန်မာ',NULL,true,x'00ff',0.0),(18446744073709551615,'မြန်မာ',-2,true,x'00ff',0.0); CREATE INDEX ix_word ON t(word); CREATE INDEX ix_n ON t(n);");
    drop(db);let mut db=RelDb::open_encrypted(&path,b"fixture",None).unwrap();assert_eq!(db.check().unwrap(),(1,7));
    script(&mut db,"CREATE INDEX ix_tuple ON t(word,n); CREATE INDEX ix_all ON t(word,n,flag,b,r);");
    assert_eq!(db.table("t").unwrap().indexes.iter().find(|i|i.name=="ix_tuple").unwrap().columns,vec![0,1]);
    assert_eq!(db.table("t").unwrap().indexes.iter().find(|i|i.name=="ix_all").unwrap().key_kind,IndexKeyKind::CompositeHash);
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE n=-2 AND word='မြန်မာ'"),"COMPOSITE HASH B+ EQUALITY LOOKUP ix_tuple");
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE n=? AND word=? ORDER BY id",&[Value::Integer(-2),Value::Text("မြန်မာ".into())]),vec![1,2,u64::MAX]);
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE word='မြန်မာ' AND n=-2 AND flag=true",&[]),vec![1,u64::MAX]);
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE r=? AND b=? AND flag=? AND n=? AND word=?",&[Value::Real(-0.),Value::Blob(vec![0,255]),Value::Boolean(true),Value::Integer(-2),Value::Text("မြန်မာ".into())]),vec![1,u64::MAX]);
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE word='မြန်မာ'"),"TEXT HASH B+ EQUALITY LOOKUP ix_word");
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE word='မြန်မာ' AND n=-2 AND n=7",&[]),Vec::<u64>::new());
    assert!(ids(&mut db,"SELECT id FROM t WHERE word=NULL AND n=-2",&[]).is_empty());
    assert_eq!(rows(&mut db,"SELECT COUNT(*) FROM t WHERE word='မြန်မာ' AND n=-2",&[]),vec![vec![Value::Unsigned(3)]]);
    assert_eq!(rows(&mut db,"SELECT SUM(n) FROM t WHERE word='မြန်မာ' AND n=-2",&[]),vec![vec![Value::Integer(-6)]]);
    assert_eq!(rows(&mut db,"SELECT DISTINCT word FROM t WHERE word='မြန်မာ' AND n=-2 ORDER BY word",&[]),vec![vec![Value::Text("မြန်မာ".into())]]);
    assert!(sql::execute_prepared(&mut db,"SELECT id FROM t WHERE word=? AND n=?",&[Value::Text("မြန်မာ".into()),Value::Text("wrong".into())],|_|Ok(())).is_err());
    assert!(db.scan_composite_eq("t","ix_tuple",&[Value::Text("မြန်မာ".into())],|_|Ok(true)).is_err());
    assert_eq!(db.check().unwrap(),(1,7));
    script(&mut db,"UPDATE t SET n=8 WHERE id=2; DELETE FROM t WHERE id=1; REINDEX ix_tuple; REINDEX ix_all;");
    drop(db);let mut db=RelDb::open_encrypted(&path,b"fixture",None).unwrap();
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE word='မြန်မာ' AND n=-2",&[]),vec![u64::MAX]);assert_eq!(db.check().unwrap(),(1,6));
    script(&mut db,"DROP INDEX ix_tuple; DROP INDEX ix_all;");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE word='မြန်မာ' AND n=-2"),"TEXT HASH B+ EQUALITY LOOKUP ix_word");
    assert_eq!(db.check().unwrap(),(1,6));drop(db);
    assert_eq!(RelDb::open_encrypted(&path,b"fixture",None).unwrap().check().unwrap(),(1,6));
}
#[test]
fn composite_unique_collision_ambiguity_null_and_atomic_dml(){
    let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("data.atomdb"),4096).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, a TEXT,b TEXT); INSERT INTO t VALUES(1,'ab','c'),(2,'a','bc'),(3,NULL,'c'),(4,NULL,'c'),(5,'ab','c');");
    assert!(sql::execute_script(&mut db,"CREATE UNIQUE INDEX ix ON t(a,b)",|_|Ok(())).is_err());
    assert!(db.table("t").unwrap().indexes.is_empty());
    script(&mut db,"DELETE FROM t WHERE id=5; CREATE UNIQUE INDEX ix ON t(a,b);");
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE a='ab' AND b='c'",&[]),vec![1]);
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE b='bc' AND a='a'",&[]),vec![2]);
    let g=db.stats().unwrap().generation;
    assert!(sql::execute_script(&mut db,"INSERT INTO t VALUES(6,'different','v'); UPDATE t SET a='ab',b='c' WHERE id=2;",|_|Ok(())).is_err());
    assert_eq!(db.stats().unwrap().generation,g);assert!(db.get("t",6).unwrap().is_none());
    assert!(sql::execute_script(&mut db,"CREATE INDEX duplicate ON t(a,a)",|_|Ok(())).is_err());
    script(&mut db,"INSERT INTO t VALUES(6,NULL,'c'); UPDATE t SET b='new' WHERE id=2;");
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE a='a' AND b='new'",&[]),vec![2]);assert_eq!(db.check().unwrap(),(1,5));
}
#[test]
fn encrypted_composite_backup_compaction_recovery_and_reopen_preserve_every_mapping(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("src.atomdb");let c=d.path().join("compact.atomdb");let a=d.path().join("backup.atomenc");let r=d.path().join("restore.atomdb");let old=d.path().join("recover.atomdb");
    let mut db=RelDb::create_encrypted(&p,8192,b"source",None).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, word TEXT,n UNSIGNED); INSERT INTO t VALUES(1,'မြန်မာ',1),(2,'မြန်မာ',2),(3,'ကောင်း',1); CREATE UNIQUE INDEX ix ON t(word,n);");
    let generation=db.stats().unwrap().generation;
    script(&mut db,"INSERT INTO t VALUES(4,'ကောင်း',2); UPDATE t SET n=3 WHERE id=2;");
    compact::encrypted_relational(&mut db,&c,b"packed",None).unwrap();
    backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restored",None).unwrap();
    let mut c=RelDb::open_encrypted(&c,b"packed",None).unwrap();let mut r=RelDb::open_encrypted(&r,b"restored",None).unwrap();
    for x in [&mut c,&mut r]{
        assert_eq!(x.check().unwrap(),(1,4));assert_eq!(ids(x,"SELECT id FROM t WHERE word='မြန်မာ' AND n=3",&[]),vec![2]);
        assert!(sql::execute_script(x,"INSERT INTO t VALUES(5,'မြန်မာ',1)",|_|Ok(())).is_err());
    }
    drop(db);recovery::relational(&p,&old,generation,b"source",None,b"recovered",None).unwrap();
    let mut old=RelDb::open_encrypted(&old,b"recovered",None).unwrap();assert_eq!(old.check().unwrap(),(1,3));assert_eq!(ids(&mut old,"SELECT id FROM t WHERE word='မြန်မာ' AND n=2",&[]),vec![2]);
}
