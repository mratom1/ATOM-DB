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

#[test]
fn indexed_mixed_atomic_run_preserves_order_constraints_callbacks_and_reopen(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("mixed");
    let mut db=RelDb::create_encrypted(&p,4096,b"mixed fixture",None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE parent(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO parent VALUES(1,'p'); CREATE TABLE t(id UNSIGNED PRIMARY KEY AUTOINCREMENT,n INTEGER NOT NULL CHECK(n>=0),v TEXT,pid UNSIGNED REFERENCES parent(id)); INSERT INTO t VALUES(1,1,'old',1),(2,2,'two',1); CREATE UNIQUE INDEX iu ON t(n); CREATE INDEX iv ON t(v); CREATE FULLTEXT INDEX ift ON t(v)",|_|Ok(())).unwrap();
    let mut affected=Vec::new();let mut seen=Vec::new();let g=db.stats().unwrap().generation;
    sql::execute_local_atomic_batch(&mut db,"UPDATE t SET n=?,v=? WHERE id=?; DELETE FROM t WHERE id=?; INSERT INTO t(n,v,pid) VALUES(?, ?, ?); UPDATE t SET v=? WHERE id=?; DELETE FROM t WHERE id=?; SELECT id,v FROM t ORDER BY id",
        &[Value::Integer(8),Value::Text("first".into()),Value::Unsigned(1),Value::Unsigned(2),Value::Integer(2),Value::Text("မြန်မာ".into()),Value::Unsigned(1),Value::Text("new".into()),Value::Unsigned(3),Value::Unsigned(999)],
        |event|{match event{sql::Event::Affected(n)=>affected.push(n),sql::Event::Row(row)=>seen.push(row),_=>{}}Ok(())}).unwrap();
    assert_eq!(affected,vec![1,1,1,1,0]);assert_eq!(db.stats().unwrap().generation,g+1);
    assert_eq!(seen,vec![vec![Value::Unsigned(1),Value::Text("first".into())],vec![Value::Unsigned(3),Value::Text("new".into())]]);
    let before=db.get("t",1).unwrap().unwrap();let g=db.stats().unwrap().generation;
    // Unique failure after a DELETE and UPDATE cannot leave partial changes.
    assert!(sql::execute_local_atomic_batch(&mut db,"UPDATE t SET n=9 WHERE id=1; DELETE FROM t WHERE id=3; INSERT INTO t VALUES(4,9,'duplicate',1)",&[],|_|Ok(())).is_err());
    assert_eq!(db.stats().unwrap().generation,g);assert_eq!(db.get("t",1).unwrap().unwrap(),before);assert!(db.get("t",3).unwrap().is_some());
    // FK and callback failures likewise undo the entire mixed run.
    assert!(sql::execute_local_atomic_batch(&mut db,"DELETE FROM t WHERE id=3; INSERT INTO t VALUES(4,4,'no-parent',999)",&[],|_|Ok(())).is_err());
    assert!(db.get("t",3).unwrap().is_some());
    assert!(sql::execute_local_atomic_batch(&mut db,"UPDATE t SET n=10 WHERE id=1; DELETE FROM t WHERE id=3",&[],|e|if matches!(e,sql::Event::Affected(_)){Err(atomdb::Error::Invalid("cancel"))}else{Ok(())}).is_err());
    assert_eq!(db.get("t",1).unwrap().unwrap(),before);assert_eq!(db.check().unwrap(),(2,3));drop(db);
    let mut db=RelDb::open_encrypted(&p,b"mixed fixture",None).unwrap();assert_eq!(db.get("t",1).unwrap().unwrap(),before);assert_eq!(db.check().unwrap(),(2,3));
}

#[test]
fn deferred_nonunique_numeric_postings_are_exact_for_repeated_ids_and_partial_index(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("numeric");
 let mut db=RelDb::create_encrypted(&p,4096,b"numeric fixture",None).unwrap();
 sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n INTEGER,v TEXT,active BOOLEAN); CREATE INDEX i ON t(n); CREATE INDEX ip ON t(n) WHERE active=true; INSERT INTO t VALUES(1,1,'a',true),(2,1,'b',true),(3,2,'c',false)",|_|Ok(())).unwrap();
 let before=db.stats().unwrap().generation;
 sql::execute_local_atomic_batch(&mut db,"UPDATE t SET n=2 WHERE id=1; UPDATE t SET n=1,active=false WHERE id=1; DELETE FROM t WHERE id=2; INSERT INTO t VALUES(2,2,'new',true); INSERT INTO t VALUES(4,2,'added',true); DELETE FROM t WHERE id=4; UPDATE t SET active=true WHERE id=3; UPDATE t SET n=1 WHERE id=3",&[],|_|Ok(())).unwrap();
 assert_eq!(db.stats().unwrap().generation,before+1);
 let mut rows=Vec::new();sql::execute_script(&mut db,"SELECT id FROM t WHERE n=1 ORDER BY id",|e|{if let sql::Event::Row(r)=e{rows.push(r);}Ok(())}).unwrap();
 assert_eq!(rows,vec![vec![Value::Unsigned(1)],vec![Value::Unsigned(3)]]);
 assert_eq!(db.check().unwrap(),(1,3));
 let mut actual=Vec::new();sql::execute_script(&mut db,"SELECT id FROM t WHERE n=1 AND active=true ORDER BY id",|e|{if let sql::Event::Row(r)=e{actual.push(r);}Ok(())}).unwrap();
 assert_eq!(actual,vec![vec![Value::Unsigned(3)]]);
 assert!(sql::execute_local_atomic_batch(&mut db,"UPDATE t SET n=99 WHERE id=1; INSERT INTO t VALUES(3,1,'duplicate',true)",&[],|_|Ok(())).is_err());
 assert_eq!(db.get("t",1).unwrap().unwrap().values[0],Value::Integer(1));assert_eq!(db.check().unwrap(),(1,3));drop(db);
 let mut db=RelDb::open_encrypted(&p,b"numeric fixture",None).unwrap();assert_eq!(db.check().unwrap(),(1,3));
}
#[test]
fn deferred_overlay_segments_remain_bounded_and_atomic(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("segmented");
 let mut db=RelDb::create_encrypted(&p,4096,b"segment fixture",None).unwrap();
 db.configure_buffers(4096*8,4096*4).unwrap();
 sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n INTEGER, m INTEGER); CREATE INDEX i ON t(n); CREATE INDEX j ON t(m); INSERT INTO t VALUES(0,0,0)",|_|Ok(())).unwrap();
 let inserts=(1..=9000).map(|i|format!("({i},{},{})",i%31,i%9)).collect::<Vec<_>>().join(",");
 let q=format!("INSERT INTO t VALUES {inserts}; DELETE FROM t WHERE id=0; UPDATE t SET n=100 WHERE id=9000");
 sql::execute_local_atomic_batch(&mut db,&q,&[],|_|Ok(())).unwrap();
 assert_eq!(db.check().unwrap(),(1,9000));assert!(db.get("t",0).unwrap().is_none());
 assert_eq!(db.get("t",9000).unwrap().unwrap().values[0],Value::Integer(100));drop(db);
 let mut db=RelDb::open_encrypted(&p,b"segment fixture",None).unwrap();assert_eq!(db.check().unwrap(),(1,9000));
}
