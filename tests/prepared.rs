use atomdb::{
    relational::{RelDb, Value},
    sql::{Event, PreparedStatement, execute_prepared, execute_script},
};
use std::{fs,path::PathBuf,sync::atomic::{AtomicU64, Ordering}};
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("atomdb-prepared-{}-{}.atomdb", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))))
    }
}
impl Drop for Temp {
    fn drop(&mut self) { let _=fs::remove_file(&self.0); }
}
fn db(temp: &Temp) -> RelDb {
    let mut db=RelDb::create(&temp.0,4096).unwrap();
    execute_script(&mut db,"CREATE TABLE terms (id UNSIGNED PRIMARY KEY, word TEXT NOT NULL, number INTEGER, active BOOLEAN, raw BLOB, real_value REAL)", |_| Ok(())).unwrap();db
}
fn run(db:&mut RelDb,sql:&str,params:&[Value])->Vec<Event>{
    let mut result=Vec::new();
    execute_prepared(db,sql,params,|e|{result.push(e);Ok(())}).unwrap();
    result
}
#[test]
fn repeat_typed_prepared_inserts_and_exact_reads(){
    let t=Temp::new(); let mut db=db(&t);
    let q=PreparedStatement::prepare("INSERT INTO terms VALUES(?, ?, ?, ?, ?, ?);").unwrap();
    assert_eq!(q.parameter_count(),6);
    for id in [0,u64::MAX] {
        q.execute(&mut db,&[Value::Unsigned(id),Value::Text("မင်္ဂလာပါ".into()),Value::Integer(-5),Value::Boolean(true),Value::Blob(vec![0,255,1]),Value::Real(3.25)], |_|Ok(())).unwrap();
    }
    let ev=run(&mut db,"SELECT word, number, active, raw, real_value FROM terms WHERE id=?",&[Value::Unsigned(u64::MAX)]);
    assert!(ev.contains(&Event::Row(vec![Value::Text("မင်္ဂလာပါ".into()),Value::Integer(-5),Value::Boolean(true),Value::Blob(vec![0,255,1]),Value::Real(3.25)])));
    let ev=run(&mut db,"SELECT count(*) FROM terms",&[]);
    assert!(ev.contains(&Event::Row(vec![Value::Unsigned(2)])));
}
#[test]
fn injected_text_remains_data_and_quotes_question_mark_literal(){
    let t=Temp::new();let mut db=db(&t);
    let attack="'; DELETE FROM terms WHERE id=1; -- ?";
    run(&mut db,"INSERT INTO terms VALUES(1, ?, NULL, NULL, NULL, NULL)",&[Value::Text(attack.into())]);
    let ev=run(&mut db,"SELECT word FROM terms WHERE word = ?",&[Value::Text(attack.into())]);
    assert!(ev.contains(&Event::Row(vec![Value::Text(attack.into())])));
    let stmt=PreparedStatement::prepare("INSERT INTO terms VALUES(2, '?', NULL, NULL, NULL, NULL);").unwrap();
    assert_eq!(stmt.parameter_count(),0);stmt.execute(&mut db,&[], |_|Ok(())).unwrap();
    let ev=run(&mut db,"SELECT count(*) FROM terms",&[]);
    assert!(ev.contains(&Event::Row(vec![Value::Unsigned(2)])));
}
#[test]
fn rejects_wrong_arity_unbound_identifier_multiple_and_wrong_types_without_writes(){
    let t=Temp::new();let mut db=db(&t);
    let q=PreparedStatement::prepare("INSERT INTO terms VALUES(1, ?, NULL, NULL, NULL, NULL)").unwrap();
    assert!(q.execute(&mut db,&[], |_|Ok(())).is_err());
    assert!(q.execute(&mut db,&[Value::Text("a".into()),Value::Text("b".into())], |_|Ok(())).is_err());
    assert!(q.execute(&mut db,&[Value::Integer(12)], |_|Ok(())).is_err());
    assert!(execute_script(&mut db,"INSERT INTO terms VALUES(2, ?, NULL, NULL, NULL, NULL)", |_|Ok(())).is_err());
    assert!(PreparedStatement::prepare("INSERT INTO terms VALUES(3, ?, NULL, NULL, NULL, NULL); DELETE FROM terms WHERE id=1").is_err());
    assert!(execute_prepared(&mut db,"SELECT * FROM ?",&[Value::Text("terms".into())], |_|Ok(())).is_err());
    assert!(execute_prepared(&mut db,"SELECT ? FROM terms",&[Value::Text("word".into())], |_|Ok(())).is_err());
    assert!(execute_prepared(&mut db,"BEGIN",&[], |_|Ok(())).is_err());
    assert!(execute_prepared(&mut db,"INSERT INTO terms VALUES(?, 'oops', NULL, NULL, NULL, NULL)",&[Value::Integer(-1)], |_|Ok(())).is_err());
    assert!(execute_prepared(&mut db,"INSERT INTO terms VALUES(1, 'oops', NULL, NULL, NULL, ?)",&[Value::Real(f64::NAN)], |_|Ok(())).is_err());
    assert!(execute_prepared(&mut db,"INSERT INTO terms VALUES(1, ?, NULL, NULL, NULL, NULL)",&[Value::Text("x".repeat(16*1024*1024+1))], |_|Ok(())).is_err());
    let ev=run(&mut db,"SELECT count(*) FROM terms",&[]);
    assert!(ev.contains(&Event::Row(vec![Value::Unsigned(0)])));
}
#[test]
fn typed_update_delete_like_and_limit(){
    let t=Temp::new();let mut db=db(&t);
    for i in 1..=3 {run(&mut db,"INSERT INTO terms VALUES(?, ?, NULL, NULL, NULL, NULL)", &[Value::Unsigned(i),Value::Text(format!("word{i}"))]);}
    run(&mut db,"UPDATE terms SET word=? WHERE id=?",&[Value::Text("word'; bad".into()),Value::Integer(2)]);
    let ev=run(&mut db,"SELECT word FROM terms WHERE word LIKE ? ORDER BY id LIMIT ?",&[Value::Text("word%".into()),Value::Integer(1)]);
    assert_eq!(ev.iter().filter(|e| matches!(e,Event::Row(_))).count(),1);
    assert!(execute_prepared(&mut db,"SELECT word FROM terms WHERE word LIKE ?",&[Value::Text("word%bad".into())], |_|Ok(())).is_err());
    run(&mut db,"DELETE FROM terms WHERE id=?",&[Value::Unsigned(2)]);
    let ev=run(&mut db,"SELECT count(*) FROM terms",&[]);
    assert!(ev.contains(&Event::Row(vec![Value::Unsigned(2)])));
}
