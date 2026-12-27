use atomdb::{
    Db, Error,
    relational::{Column, RelDb, Row, Schema, Type, Value},
    sql::{Event, execute_script},
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
            "atomdb-rel-test-{}-{}.atomdb",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
fn schema() -> Schema {
    Schema {
        columns: vec![
            Column {
                name: "label".into(),
                data_type: Type::Text,
                nullable: false,
            },
            Column {
                name: "count".into(),
                data_type: Type::Integer,
                nullable: true,
            },
            Column {
                name: "active".into(),
                data_type: Type::Boolean,
                nullable: false,
            },
            Column {
                name: "data".into(),
                data_type: Type::Blob,
                nullable: true,
            },
        ],
    }
}
fn row(id: u64, label: &str) -> Row {
    Row {
        id,
        values: vec![
            Value::Text(label.into()),
            Value::Integer(-7),
            Value::Boolean(true),
            Value::Blob(vec![8; 9000]),
        ],
    }
}
#[test]
fn multiple_roots_same_keys_utf8_rollback_reopen() {
    let p = Temp::new();
    let mut db = RelDb::create(&p.0, 4096).unwrap();
    let mut tx = db.transaction().unwrap();
    assert_ne!(
        tx.create_table("first", schema()).unwrap(),
        tx.create_table("second", schema()).unwrap()
    );
    tx.insert("first", row(u64::MAX, "မြန်မာစာ")).unwrap();
    tx.insert("second", row(u64::MAX, "different")).unwrap();
    assert_eq!(
        tx.get("first", u64::MAX).unwrap(),
        Some(row(u64::MAX, "မြန်မာစာ"))
    );
    tx.commit().unwrap();
    drop(db);
    assert!(Db::open(&p.0).is_err());
    let mut db = RelDb::open(&p.0).unwrap();
    assert_eq!(db.check().unwrap(), (2, 2));
    let mut tx = db.transaction().unwrap();
    tx.update("first", row(u64::MAX, "changed")).unwrap();
    tx.delete("second", u64::MAX).unwrap();
    tx.create_table("rolled", schema()).unwrap();
    tx.rollback();
    drop(db);
    let mut db = RelDb::open(&p.0).unwrap();
    assert_eq!(
        db.get("first", u64::MAX).unwrap(),
        Some(row(u64::MAX, "မြန်မာစာ"))
    );
    assert_eq!(
        db.get("second", u64::MAX).unwrap(),
        Some(row(u64::MAX, "different"))
    );
    assert!(db.table("rolled").is_err());
    assert_eq!(db.check().unwrap(), (2, 2));
}
#[test]
fn invalid_type_duplicate_and_null_do_not_commit() {
    let p = Temp::new();
    let mut db = RelDb::create(&p.0, 4096).unwrap();
    let mut tx = db.transaction().unwrap();
    tx.create_table("sample", schema()).unwrap();
    tx.insert("sample", row(1, "a")).unwrap();
    tx.commit().unwrap();
    let mut tx = db.transaction().unwrap();
    tx.insert("sample", row(2, "other")).unwrap();
    let mut invalid = row(3, "bad");
    invalid.values[0] = Value::Null;
    assert!(tx.insert("sample", invalid).is_err());
    assert!(tx.commit().is_err());
    assert!(db.get("sample", 2).unwrap().is_none());
    let mut tx = db.transaction().unwrap();
    assert!(matches!(
        tx.insert("sample", row(1, "dup")),
        Err(Error::Exists)
    ));
    assert!(tx.commit().is_err());
    let mut tx = db.transaction().unwrap();
    let mut invalid = row(4, "bad");
    invalid.values[2] = Value::Text("true".into());
    assert!(tx.insert("sample", invalid).is_err());
    assert!(tx.commit().is_err());
    assert_eq!(db.check().unwrap(), (1, 1));
}
#[test]
fn raw_v1_unchanged_and_mode_separation() {
    let p = Temp::new();
    let mut db = Db::create(&p.0, 4096).unwrap();
    db.put(1, b"raw").unwrap();
    drop(db);
    assert!(RelDb::open(&p.0).is_err());
    assert_eq!(Db::open(&p.0).unwrap().get(1).unwrap().unwrap(), b"raw");
}
#[test]
fn multiple_table_bulk_bounded_range() {
    let p = Temp::new();
    let mut db = RelDb::create(&p.0, 4096).unwrap();
    let mut tx = db.transaction().unwrap();
    let sch = Schema {
        columns: vec![Column {
            name: "n".into(),
            data_type: Type::Unsigned,
            nullable: false,
        }],
    };
    tx.create_table("alpha", sch.clone()).unwrap();
    tx.create_table("beta", sch).unwrap();
    assert_eq!(
        tx.bulk_insert_sorted(
            "alpha",
            (0..50000).map(|id| Ok(Row {
                id,
                values: vec![Value::Unsigned(id * 2)]
            }))
        )
        .unwrap(),
        50000
    );
    assert_eq!(
        tx.bulk_insert_sorted(
            "beta",
            (0..50000).map(|id| Ok(Row {
                id,
                values: vec![Value::Unsigned(id * 3)]
            }))
        )
        .unwrap(),
        50000
    );
    tx.commit().unwrap();
    drop(db);
    let mut db = RelDb::open(&p.0).unwrap();
    assert_eq!(db.check().unwrap(), (2, 100000));
    let mut n = 0;
    db.scan("beta", 40, 45, |r| {
        assert_eq!(r.values, vec![Value::Unsigned(r.id * 3)]);
        n += 1;
        Ok(n < 3)
    })
    .unwrap();
    assert_eq!(n, 3);
    assert_eq!(
        db.get("alpha", 49999).unwrap().unwrap().values,
        vec![Value::Unsigned(99998)]
    );
}
#[test]
fn sql_real_crud_and_atomic_script() {
    let p = Temp::new();
    let mut db = RelDb::create(&p.0, 4096).unwrap();
    let mut events = Vec::new();
    execute_script(&mut db,"BEGIN; CREATE TABLE words (id INTEGER PRIMARY KEY, word TEXT NOT NULL, meaning TEXT NOT NULL, score REAL, active BOOLEAN, payload BLOB); INSERT INTO words VALUES(1,'water','ရေ',1.5,TRUE,X'00ff'),(2,'walk','လမ်းလျှောက်',NULL,FALSE,NULL); CREATE TABLE unrelated (id INTEGER PRIMARY KEY, label TEXT); INSERT INTO unrelated VALUES(1,'only here'); COMMIT;",|e|{events.push(e);Ok(())}).unwrap();
    assert_eq!(events.last(), Some(&Event::Transaction("commit")));
    drop(db);
    let mut db = RelDb::open(&p.0).unwrap();
    let mut r = Vec::new();
    execute_script(&mut db,"SELECT id,meaning FROM words WHERE word LIKE 'wa%' ORDER BY id LIMIT 1; SELECT COUNT(*) FROM words;",|e|{r.push(e);Ok(())}).unwrap();
    assert!(r.contains(&Event::Row(vec![
        Value::Unsigned(1),
        Value::Text("ရေ".into())
    ])));
    assert!(r.contains(&Event::Row(vec![Value::Unsigned(2)])));
    execute_script(
        &mut db,
        "UPDATE words SET meaning='ရေသန့်' WHERE id=1; DELETE FROM words WHERE id=2;",
        |_| Ok(()),
    )
    .unwrap();
    assert!(execute_script(&mut db,"INSERT INTO words VALUES(3,'a','b',NULL,NULL,NULL); INSERT INTO words VALUES(4,NULL,'bad',NULL,NULL,NULL);",|_|Ok(())).is_err());
    assert!(db.get("words", 3).unwrap().is_none());
    execute_script(
        &mut db,
        "BEGIN; INSERT INTO words VALUES(5,'rollback','x',NULL,NULL,NULL); ROLLBACK;",
        |_| Ok(()),
    )
    .unwrap();
    assert!(db.get("words", 5).unwrap().is_none());
    assert_eq!(db.check().unwrap(), (2, 2));
    assert!(
        execute_script(
            &mut db,
            "SELECT * FROM words WHERE nonexistent LIKE 'a%';",
            |_| Ok(())
        )
        .is_err()
    );
    assert!(execute_script(&mut db, "DROP TABLE words CASCADE;", |_| Ok(())).is_err());
    assert_eq!(db.check().unwrap(),(2,2));
    execute_script(&mut db, "DROP TABLE words RESTRICT;", |_| Ok(())).unwrap();
    assert!(db.table("words").is_err());
    assert_eq!(db.stats().unwrap().record_count,1);
}
#[test]
#[ignore = "child abort helper"]
fn crash_table_writer() {
    let p = std::env::var_os("ATOM_REL_CRASH").unwrap();
    let mut db = RelDb::open(p).unwrap();
    let mut tx = db.transaction().unwrap();
    tx.update("one", row(1, "not committed")).unwrap();
    tx.create_table("temp_table", schema()).unwrap();
    std::process::abort();
}
#[test]
fn catalog_crash_preserves_previous_snapshot() {
    let p = Temp::new();
    {
        let mut db = RelDb::create(&p.0, 4096).unwrap();
        let mut tx = db.transaction().unwrap();
        tx.create_table("one", schema()).unwrap();
        tx.insert("one", row(1, "durable")).unwrap();
        tx.commit().unwrap();
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "crash_table_writer"])
        .env("ATOM_REL_CRASH", &p.0)
        .status()
        .unwrap();
    assert!(!status.success());
    let mut db = RelDb::open(&p.0).unwrap();
    assert_eq!(db.get("one", 1).unwrap(), Some(row(1, "durable")));
    assert!(db.table("temp_table").is_err());
    assert_eq!(db.check().unwrap(), (1, 1));
}

#[test]
fn committed_descriptor_cache_fenced_from_staged_rollback_and_schema_change(){
    use atomdb::{relational::{RelDb,Value},sql::{self,Event}};
    let d=tempfile::tempdir().unwrap();let mut db=RelDb::create_encrypted(d.path().join("cache.atomdb"),4096,b"fixture",None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, x TEXT); INSERT INTO t VALUES(1,'first')",|_|Ok(())).unwrap();
    assert_eq!(db.get("t",1).unwrap().unwrap().values,vec![Value::Text("first".into())]);
    sql::execute_script(&mut db,"BEGIN; UPDATE t SET x='rollback' WHERE id=1; SELECT * FROM t WHERE id=1; ROLLBACK;",|_|Ok(())).unwrap();
    assert_eq!(db.get("t",1).unwrap().unwrap().values,vec![Value::Text("first".into())]);
    sql::execute_script(&mut db,"UPDATE t SET x='second' WHERE id=1",|_|Ok(())).unwrap();
    let mut rows=vec![];sql::execute_prepared(&mut db,"SELECT x FROM t WHERE id=?",&[Value::Unsigned(1)],|e|{if let Event::Row(r)=e{rows.push(r)}Ok(())}).unwrap();
    assert_eq!(rows,vec![vec![Value::Text("second".into())]]);
    sql::execute_script(&mut db,"ALTER TABLE t RENAME TO u",|_|Ok(())).unwrap();
    assert!(db.get("t",1).is_err());assert_eq!(db.get("u",1).unwrap().unwrap().values,vec![Value::Text("second".into())]);
}
