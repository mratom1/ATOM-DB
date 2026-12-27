use atomdb::{relational::{RelDb,Value},snapshot::SharedRelDb,sql::{Event,QueryControl}};
fn setup()->(tempfile::TempDir,SharedRelDb){
    let d=tempfile::tempdir().unwrap();
    let rel=RelDb::create_encrypted(d.path().join("db.atomdb"),4096,b"snapshot fixture password",None).unwrap();
    let db=SharedRelDb::new(rel).unwrap();
    db.sql("CREATE TABLE a(id UNSIGNED PRIMARY KEY,v TEXT); CREATE TABLE b(id UNSIGNED PRIMARY KEY,v TEXT); CREATE INDEX ix_a ON a(v); INSERT INTO a VALUES(1,'x'); INSERT INTO b VALUES(1,'initial')", |_|Ok(())).unwrap();
    (d,db)
}
fn text_rows(event:Event,rows:&mut Vec<Vec<Value>>)->atomdb::Result<()>{if let Event::Row(v)=event{rows.push(v);}Ok(())}
#[test]
fn rich_snapshot_queries_and_disjoint_table_commit(){
    let (_d,db)=setup();let mut tx=db.begin_sql_snapshot().unwrap();
    let mut rows=vec![];
    tx.query("SELECT v FROM a WHERE v=?", &[Value::Text("x".into())],&mut QueryControl::default(),|ev|text_rows(ev,&mut rows)).unwrap();
    assert_eq!(rows,vec![vec![Value::Text("x".into())]]);
    let g=tx.generation();db.sql("UPDATE b SET v='unrelated' WHERE id=1", |_|Ok(())).unwrap();
    assert!(db.snapshot().unwrap().generation()>g);
    assert!(tx.commit_batch("UPDATE a SET v=? WHERE id=1; SELECT v FROM a", &[Value::Text("updated".into())],&mut QueryControl::default(), |_|Ok(())).unwrap());
    assert_eq!(db.get("a",1).unwrap().unwrap().values,vec![Value::Text("updated".into())]);
    assert_eq!(db.get("b",1).unwrap().unwrap().values,vec![Value::Text("unrelated".into())]);assert_eq!(db.check().unwrap(),(2,2));
}
#[test]
fn old_predicate_snapshot_and_phantom_conflict_prevents_output(){
    let (_d,db)=setup();let mut tx=db.begin_sql_snapshot().unwrap();
    db.sql("INSERT INTO a VALUES(2,'x')", |_|Ok(())).unwrap();
    let mut rows=vec![];
    tx.query("SELECT COUNT(*) FROM a WHERE v=?", &[Value::Text("x".into())],&mut QueryControl::default(),|ev|text_rows(ev,&mut rows)).unwrap();
    assert_eq!(rows,vec![vec![Value::Unsigned(1)]]);
    let mut events=0;
    assert!(!tx.commit_batch("UPDATE b SET v='wrong' WHERE id=1",&[],&mut QueryControl::default(),|_|{events+=1;Ok(())}).unwrap());
    assert_eq!(events,0);assert_eq!(db.get("b",1).unwrap().unwrap().values,vec![Value::Text("initial".into())]);
    assert_eq!(db.check().unwrap(),(2,3));
}
#[test]
fn foreign_key_dependencies_and_read_only_guard(){
    let (_d,db)=setup();
    db.sql("CREATE TABLE parent(id UNSIGNED PRIMARY KEY,v TEXT); CREATE TABLE child(id UNSIGNED PRIMARY KEY,pid UNSIGNED REFERENCES parent(id)); INSERT INTO parent VALUES(1,'p')", |_|Ok(())).unwrap();
    let tx=db.begin_sql_snapshot().unwrap();
    db.sql("UPDATE parent SET v='changed' WHERE id=1", |_|Ok(())).unwrap();
    assert!(!tx.commit_batch("INSERT INTO child VALUES(1,1)",&[],&mut QueryControl::default(), |_|Ok(())).unwrap());
    assert!(db.get("child",1).unwrap().is_none());
    let mut tx=db.begin_sql_snapshot().unwrap();
    assert!(tx.query("DELETE FROM a WHERE id=1",&[],&mut QueryControl::default(), |_|Ok(())).is_err());
    assert!(tx.commit_batch("UPDATE b SET v='wrong' WHERE id=1", &[], &mut QueryControl::default(), |_|Ok(())).is_err());
    assert!(db.get("a",1).unwrap().is_some());
}
#[test]
fn join_dependency_and_cancelled_snapshot_are_not_replayed(){
    let (_d,db)=setup();let mut tx=db.begin_sql_snapshot().unwrap();let mut rows=vec![];
    tx.query("SELECT a.v,b.v FROM a INNER JOIN b ON a.id=b.id ORDER BY a.id", &[],&mut QueryControl::default(),|ev|text_rows(ev,&mut rows)).unwrap();
    assert_eq!(rows,vec![vec![Value::Text("x".into()),Value::Text("initial".into())]]);
    db.sql("UPDATE b SET v='changed' WHERE id=1", |_|Ok(())).unwrap();
    assert!(!tx.commit_batch("UPDATE a SET v='wrong' WHERE id=1",&[],&mut QueryControl::default(), |_|Ok(())).unwrap());
    let mut tx=db.begin_sql_snapshot().unwrap();
    let r=tx.query("SELECT * FROM a",&[],&mut QueryControl::default(),|_|Err(atomdb::Error::Invalid("cancel fixture")));
    assert!(r.is_err());assert!(tx.commit_batch("UPDATE a SET v='wrong' WHERE id=1",&[],&mut QueryControl::default(), |_|Ok(())).is_err());
}

#[test]
fn json_path_snapshot_reads_old_document_and_rejects_write_conflict(){
    let (_d,db)=setup();
    db.sql("CREATE TABLE docs(id UNSIGNED PRIMARY KEY,doc JSON); INSERT INTO docs VALUES(1,'{\"name\":\"old\"}')", |_|Ok(())).unwrap();
    let mut snapshot=db.begin_sql_snapshot().unwrap();let mut rows=vec![];
    db.sql("UPDATE docs SET doc='{\"name\":\"new\"}' WHERE id=1", |_|Ok(())).unwrap();
    snapshot.query("SELECT JSON_VALUE(doc,'$.name') FROM docs WHERE JSON_VALUE(doc,'$.name')=?",&[Value::Text("old".into())],&mut QueryControl::default(),|e|text_rows(e,&mut rows)).unwrap();
    assert_eq!(rows,vec![vec![Value::Text("old".into())]]);
    assert!(!snapshot.commit_batch("UPDATE docs SET doc='{\"name\":\"bad\"}' WHERE id=1",&[],&mut QueryControl::default(), |_|Ok(())).unwrap());
}
