use atomdb::{relational::{RelDb,Value},sql};
#[test]
fn nested_savepoints_rollback_catalog_rows_indexes_and_auto_ids(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("db.atomdb");let pwd=b"savepoint fixture password";
    let mut db=RelDb::create_encrypted(&p,4096,pwd,None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE items(id UNSIGNED PRIMARY KEY AUTOINCREMENT,v TEXT); CREATE UNIQUE INDEX ix ON items(v); INSERT INTO items(v) VALUES('base');",|_|Ok(())).unwrap();
    sql::execute_script(&mut db,"BEGIN; SAVEPOINT outer; INSERT INTO items(v) VALUES('first'); SAVEPOINT inner; INSERT INTO items(v) VALUES('discarded'); CREATE TABLE temporary(id UNSIGNED PRIMARY KEY,v TEXT); ROLLBACK TO SAVEPOINT inner; RELEASE SAVEPOINT inner; INSERT INTO items(v) VALUES('replacement'); RELEASE outer; COMMIT;",|_|Ok(())).unwrap();
    assert_eq!(db.check().unwrap(),(1,3));assert!(db.table("temporary").is_err());
    assert_eq!(db.get("items",2).unwrap().unwrap().values,vec![Value::Text("first".into())]);
    assert_eq!(db.get("items",3).unwrap().unwrap().values,vec![Value::Text("replacement".into())]);
    sql::execute_script(&mut db,"BEGIN; SAVEPOINT p; DELETE FROM items WHERE id=1; CREATE TABLE discarded(id UNSIGNED PRIMARY KEY,v TEXT); ROLLBACK TO p; UPDATE items SET v='changed' WHERE id=1; COMMIT;",|_|Ok(())).unwrap();
    assert_eq!(db.check().unwrap(),(1,3));assert!(db.table("discarded").is_err());
    assert_eq!(db.get("items",1).unwrap().unwrap().values,vec![Value::Text("changed".into())]);
    assert!(sql::execute_script(&mut db,"BEGIN; INSERT INTO items(v) VALUES('must rollback'); ROLLBACK TO missing; COMMIT;",|_|Ok(())).is_err());
    assert_eq!(db.check().unwrap(),(1,3));drop(db);
    let mut db=RelDb::open_encrypted(&p,pwd,None).unwrap();assert_eq!(db.check().unwrap(),(1,3));
    assert!(sql::execute_script(&mut db,"SAVEPOINT p;",|_|Ok(())).is_err());
    assert!(sql::execute_prepared(&mut db,"SAVEPOINT p",&[],|_|Ok(())).is_err());
}
#[cfg(unix)]
#[test]
fn journaled_savepoint_rollback_commit_and_full_error_rollback(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("db.atomdb");let pw=b"fixture";
    let mut db=RelDb::create_encrypted_journaled(&p,4096,pw,None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO t VALUES(1,'base');",|_|Ok(())).unwrap();
    sql::execute_script(&mut db,"BEGIN; SAVEPOINT p; UPDATE t SET v='discard' WHERE id=1; ROLLBACK TO p; UPDATE t SET v='kept' WHERE id=1; COMMIT;",|_|Ok(())).unwrap();
    assert!(!atomdb::journal::sidecar_path(&p).unwrap().exists());assert_eq!(db.get("t",1).unwrap().unwrap().values,vec![Value::Text("kept".into())]);
    assert!(sql::execute_script(&mut db,"BEGIN; SAVEPOINT p; UPDATE t SET v='bad' WHERE id=1; INSERT INTO t VALUES(1,'duplicate'); ROLLBACK TO p; COMMIT;",|_|Ok(())).is_err());
    assert_eq!(db.get("t",1).unwrap().unwrap().values,vec![Value::Text("kept".into())]);assert_eq!(db.check().unwrap(),(1,1));
}

#[test]
fn bounded_named_savepoint_stack_and_shadowing(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("db.atomdb");let mut db=RelDb::create(&p,4096).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v INTEGER); INSERT INTO t VALUES(1,0);",|_|Ok(())).unwrap();
    sql::execute_script(&mut db,"BEGIN; SAVEPOINT p; UPDATE t SET v=1 WHERE id=1; SAVEPOINT p; UPDATE t SET v=2 WHERE id=1; ROLLBACK TO p; RELEASE p; ROLLBACK TO p; RELEASE p; COMMIT;",|_|Ok(())).unwrap();
    assert_eq!(db.get("t",1).unwrap().unwrap().values,vec![Value::Integer(0)]);
    let generation=db.stats().unwrap().generation;
    let mut script="BEGIN; UPDATE t SET v=7 WHERE id=1;".to_string();
    for i in 0..65{script.push_str(&format!("SAVEPOINT s{i};"));}
    script.push_str("COMMIT;");
    assert!(sql::execute_script(&mut db,&script,|_|Ok(())).is_err());
    assert_eq!(db.stats().unwrap().generation,generation);
    assert_eq!(db.get("t",1).unwrap().unwrap().values,vec![Value::Integer(0)]);
}

#[cfg(unix)]
#[test]
fn journaled_rust_savepoint_restores_overflow_blob_pages(){
    use atomdb::relational::Row;
    let d=tempfile::tempdir().unwrap();let p=d.path().join("db.atomdb");let pw=b"test pass";
    let mut db=RelDb::create_encrypted_journaled(&p,4096,pw,None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE blobs(id UNSIGNED PRIMARY KEY,v BLOB);",|_|Ok(())).unwrap();
    let old=vec![0xa5;512*1024];let discarded=vec![0x11;768*1024];let next=vec![0x73;768*1024];
    let mut tx=db.transaction().unwrap();
    tx.insert("blobs",Row{id:1,values:vec![Value::Blob(old.clone())]}).unwrap();
    tx.savepoint("p").unwrap();
    tx.update("blobs",Row{id:1,values:vec![Value::Blob(discarded)]}).unwrap();
    tx.rollback_to_savepoint("p").unwrap();
    tx.insert("blobs",Row{id:2,values:vec![Value::Blob(next.clone())]}).unwrap();tx.commit().unwrap();
    assert_eq!(db.check().unwrap(),(1,2));drop(db);
    let mut db=RelDb::open_encrypted_journaled(&p,pw,None).unwrap();
    assert_eq!(db.get("blobs",1).unwrap().unwrap().values,vec![Value::Blob(old)]);
    assert_eq!(db.get("blobs",2).unwrap().unwrap().values,vec![Value::Blob(next)]);
}
