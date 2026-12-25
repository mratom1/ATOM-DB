use atomdb::{relational::{RelDb,Value},sql::{self,Event},backup,compact,recovery};
fn script(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
fn rows(db:&mut RelDb,s:&str,p:&[Value])->Vec<Vec<Value>>{let mut r=vec![];sql::execute_prepared(db,s,p,|e|{if let Event::Row(v)=e{r.push(v);}Ok(())}).unwrap();r}
fn ids(db:&mut RelDb,s:&str,p:&[Value])->Vec<u64>{rows(db,s,p).into_iter().map(|r|match r[0]{Value::Unsigned(i)=>i,_=>panic!()}).collect()}
fn plan(db:&mut RelDb,s:&str)->String{match &rows(db,s,&[])[0][0]{Value::Text(s)=>s.clone(),_=>panic!()}}
#[test]
fn predicate_implication_conservative_typed_and_residual_with_full_index_coexistence(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("partial.atomdb");let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n INTEGER,active BOOLEAN,word TEXT); INSERT INTO t VALUES(1,7,true,'မြန်မာ'),(2,7,false,'other'),(3,7,NULL,'missing'),(4,8,true,'မြန်မာ'),(5,7,true,'extra'); CREATE INDEX ix_partial ON t(n) WHERE active=true;");
    let t=db.table("t").unwrap();let i=&t.indexes[0];assert_eq!(i.entries,3);assert_eq!(i.predicate.as_ref().unwrap().value(),&Value::Boolean(true));
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE n=7"),"TABLE SCAN");
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE n=7",&[]),vec![1,2,3,5]);
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE n=7 AND active=true"),"PARTIAL POSTING B+ EQUALITY LOOKUP ix_partial");
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE active=? AND n=?",&[Value::Boolean(true),Value::Integer(7)]),vec![1,5]);
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE n=7 AND active=true AND word='မြန်မာ'",&[]),vec![1]);
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE n=7 AND active=false",&[]),vec![2]);
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE n=7 AND active IS NULL",&[]),vec![3]);
    assert!(ids(&mut db,"SELECT id FROM t WHERE n=7 AND active=true AND active=false",&[]).is_empty());
    assert_eq!(rows(&mut db,"SELECT SUM(n) FROM t WHERE n=7 AND active=true",&[]),vec![vec![Value::Integer(14)]]);
    assert_eq!(rows(&mut db,"SELECT DISTINCT n FROM t WHERE n=7 AND active=true",&[]),vec![vec![Value::Integer(7)]]);
    script(&mut db,"CREATE INDEX ix_full ON t(n);");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE n=7"),"NONUNIQUE B+ POSTING TREE LOOKUP ix_full");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE n=7 AND active=false"),"NONUNIQUE B+ POSTING TREE LOOKUP ix_full");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE n=7 AND active=true"),"PARTIAL POSTING B+ EQUALITY LOOKUP ix_partial");
    script(&mut db,"UPDATE t SET active=false WHERE id=1; UPDATE t SET active=true WHERE id=2; REINDEX ix_partial;");
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE n=7 AND active=true",&[]),vec![2,5]);assert_eq!(db.check().unwrap(),(1,5));
    drop(db);let mut db=RelDb::open_encrypted(&p,b"fixture",None).unwrap();assert_eq!(db.check().unwrap(),(1,5));
    script(&mut db,"DROP INDEX ix_partial;");assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE n=7 AND active=true"),"NONUNIQUE B+ POSTING TREE LOOKUP ix_full");
}
#[test]
fn partial_unique_only_eligible_rows_and_atomic_rollback(){
    let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("p.atomdb"),4096).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n UNSIGNED,active BOOLEAN); INSERT INTO t VALUES(1,7,true),(2,7,false),(3,7,NULL),(4,8,true); CREATE UNIQUE INDEX ix ON t(n) WHERE active=true;");
    assert!(db.lookup_unique("t","n",&Value::Unsigned(7)).is_err()); // partial is not global uniqueness
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE n=7 AND active=true"),"PARTIAL UNIQUE B+ EQUALITY LOOKUP ix");
    let g=db.stats().unwrap().generation;
    assert!(sql::execute_script(&mut db,"INSERT INTO t VALUES(5,9,false); UPDATE t SET active=true WHERE id=2;",|_|Ok(())).is_err());
    assert_eq!(db.stats().unwrap().generation,g);assert!(db.get("t",5).unwrap().is_none());
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE n=7 AND active=true",&[]),vec![1]);
    script(&mut db,"UPDATE t SET active=false WHERE id=1; UPDATE t SET active=true WHERE id=2; INSERT INTO t VALUES(5,7,false);");
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE n=7 AND active=true",&[]),vec![2]);
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE n=7",&[]),vec![1,2,3,5]);
    for bad in ["CREATE INDEX ix_bad ON t(n) WHERE active=NULL","CREATE INDEX ix_bad ON t(n) WHERE active='wrong'","CREATE INDEX ix_bad ON t(n,active) WHERE active=true","CREATE INDEX ix_bad ON t(active) WHERE n=7","CREATE INDEX ix_bad ON t(n) WHERE active IS NULL","CREATE INDEX ix_bad ON t(n) WHERE active=true"]{
        assert!(sql::execute_script(&mut db,bad,|_|Ok(())).is_err(),"{bad}");
    }
    assert_eq!(db.check().unwrap(),(1,5));
    let mut t=db.transaction().unwrap();assert!(t.create_partial_index("bad","t","n","active",Value::Boolean(true),true).is_err());assert!(t.commit().is_err());
}
#[test]
fn encrypted_partial_lifecycle_backup_compaction_recovery_preserves_eligibility(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("partial.atomdb");let c=d.path().join("packed.atomdb");let a=d.path().join("archive.atomenc");let r=d.path().join("restored.atomdb");let old=d.path().join("recovered.atomdb");
    let mut db=RelDb::create_encrypted(&p,8192,b"source",None).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n UNSIGNED,kind TEXT); INSERT INTO t VALUES(1,7,'မြန်မာ'),(2,7,'other'),(3,8,'မြန်မာ'); CREATE UNIQUE INDEX ix ON t(n) WHERE kind='မြန်မာ';");
    let generation=db.stats().unwrap().generation;
    script(&mut db,"UPDATE t SET kind='other' WHERE id=1; UPDATE t SET kind='မြန်မာ' WHERE id=2; INSERT INTO t VALUES(4,7,'other');");
    compact::encrypted_relational(&mut db,&c,b"packed",None).unwrap();backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restored",None).unwrap();
    let mut c=RelDb::open_encrypted(&c,b"packed",None).unwrap();let mut r=RelDb::open_encrypted(&r,b"restored",None).unwrap();
    for copy in [&mut c,&mut r]{
        assert_eq!(copy.check().unwrap(),(1,4));assert_eq!(ids(copy,"SELECT id FROM t WHERE n=7 AND kind='မြန်မာ'",&[]),vec![2]);
        assert_eq!(ids(copy,"SELECT id FROM t WHERE n=7",&[]),vec![1,2,4]);
        assert!(sql::execute_script(copy,"INSERT INTO t VALUES(5,7,'မြန်မာ')",|_|Ok(())).is_err());
    }
    drop(db);recovery::relational(&p,&old,generation,b"source",None,b"recovered",None).unwrap();let mut old=RelDb::open_encrypted(&old,b"recovered",None).unwrap();
    assert_eq!(old.check().unwrap(),(1,3));assert_eq!(ids(&mut old,"SELECT id FROM t WHERE n=7 AND kind='မြန်မာ'",&[]),vec![1]);
}
#[test]
fn partial_predicate_signed_zero_blob_and_bounded_input(){
    let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("typed.atomdb"),4096).unwrap();
    script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n INTEGER,r REAL,b BLOB); INSERT INTO t VALUES(1,-3,-0.0,x'00ff'),(2,-3,0.0,x'00ff'),(3,-3,1.0,x'01'); CREATE INDEX ir ON t(n) WHERE r=-0.0; CREATE INDEX ib ON t(n) WHERE b=x'00ff';");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE n=-3 AND r=0.0"),"PARTIAL POSTING B+ EQUALITY LOOKUP ir");
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE n=? AND r=?",&[Value::Integer(-3),Value::Real(0.)]),vec![1,2]);
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM t WHERE n=-3 AND b=x'00ff'"),"PARTIAL POSTING B+ EQUALITY LOOKUP ib");
    assert_eq!(ids(&mut db,"SELECT id FROM t WHERE n=-3 AND b=?",&[Value::Blob(vec![0,255])]),vec![1,2]);
    assert!(sql::execute_script(&mut db,"CREATE INDEX dup ON t(n) WHERE r=0.0",|_|Ok(())).is_err());
    let mut tx=db.transaction().unwrap();assert!(tx.create_partial_index("huge","t","n","b",Value::Blob(vec![1;5000]),false).is_err());assert!(tx.commit().is_err());
    assert_eq!(db.check().unwrap(),(1,3));
}
