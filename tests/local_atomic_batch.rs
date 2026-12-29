use atomdb::{relational::{RelDb,Value},sql};
#[test]
fn native_typed_atomic_batch_rejects_partial_write_and_parameter_sql_injection(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("data");
    let mut db=RelDb::create_encrypted(&p,4096,b"fixture password",None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, value TEXT)",|_|Ok(())).unwrap();
    let err=sql::execute_local_atomic_batch(&mut db,"INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)",
        &[Value::Unsigned(1),Value::Text("first".into()),Value::Unsigned(1),Value::Text("duplicate".into())],|_|Ok(()));
    assert!(err.is_err());assert!(db.get("t",1).unwrap().is_none());
    let text="'; DROP TABLE t; -- မြန်မာ";
    sql::execute_local_atomic_batch(&mut db,"INSERT INTO t VALUES(?,?); INSERT INTO t VALUES(?,?)",
        &[Value::Unsigned(1),Value::Text(text.into()),Value::Unsigned(2),Value::Text("next".into())],|_|Ok(())).unwrap();
    assert_eq!(db.get("t",1).unwrap().unwrap().values[0],Value::Text(text.into()));
    assert!(sql::execute_local_atomic_batch(&mut db,"UPDATE t SET value=? WHERE id=1; SELECT * FROM t",
        &[Value::Text("will roll back".into())],
        |event|if matches!(event,sql::Event::Row(_)){Err(atomdb::Error::Invalid("cancel fixture"))}else{Ok(())}).is_err());
    assert_eq!(db.get("t",1).unwrap().unwrap().values[0],Value::Text(text.into()));
    assert!(sql::execute_local_atomic_batch(&mut db,"BEGIN; INSERT INTO t VALUES(3,'no'); COMMIT",&[],|_|Ok(())).is_err());
    assert_eq!(db.check().unwrap(),(1,2));
}
