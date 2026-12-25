use atomdb::{relational::{RelDb,Row,Schema,Type,Column,Value},sql::{self,Event},Error};
fn query(db:&mut RelDb,s:&str,p:&[Value])->Vec<Vec<Value>>{
    let mut rows=vec![];sql::execute_prepared(db,s,p,|e|{if let Event::Row(r)=e{rows.push(r);}Ok(())}).unwrap();rows
}
fn fixture()->(tempfile::TempDir,RelDb){
    let d=tempfile::tempdir().unwrap();let mut db=RelDb::create_encrypted(d.path().join("sort.atomdb"),4096,b"fixture",None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, word TEXT, n INTEGER, r REAL); INSERT INTO t VALUES(1,'မြန်မာ',-2,0.0),(2,'မြန်မာ',-2,-0.0),(3,'abc',4,2.5),(4,'zzz',NULL,NULL),(5,NULL,5,-2.0),(6,'abc',NULL,2.5); CREATE INDEX ix_word ON t(word);",|_|Ok(())).unwrap();
    (d,db)
}
#[test]
fn exact_distinct_null_signed_zero_sort_deterministic_and_prepared(){
    let(_d,mut db)=fixture();
    assert_eq!(query(&mut db,"SELECT DISTINCT word FROM t ORDER BY word ASC",&[]),vec![vec![Value::Null],vec![Value::Text("abc".into())],vec![Value::Text("zzz".into())],vec![Value::Text("မြန်မာ".into())]]);
    assert_eq!(query(&mut db,"SELECT DISTINCT r FROM t ORDER BY r DESC",&[]),vec![vec![Value::Real(2.5)],vec![Value::Real(0.)],vec![Value::Real(-2.)],vec![Value::Null]]);
    assert_eq!(query(&mut db,"SELECT id,n FROM t ORDER BY n DESC LIMIT ?",&[Value::Unsigned(3)]),vec![vec![Value::Unsigned(5),Value::Integer(5)],vec![Value::Unsigned(3),Value::Integer(4)],vec![Value::Unsigned(1),Value::Integer(-2)]]);
    assert_eq!(query(&mut db,"SELECT DISTINCT word,n FROM t WHERE word=? ORDER BY word",&[Value::Text("မြန်မာ".into())]),vec![vec![Value::Text("မြန်မာ".into()),Value::Integer(-2)]]);
    assert!(query(&mut db,"SELECT DISTINCT word FROM t LIMIT 0",&[]).is_empty());
    assert!(query(&mut db,"SELECT word FROM t WHERE word=? ORDER BY word",&[Value::Text("' OR 1=1;--".into())]).is_empty());
    assert!(matches!(&query(&mut db,"EXPLAIN SELECT DISTINCT word FROM t WHERE word='မြန်မာ' ORDER BY word",&[])[0][0],Value::Text(p)if p.contains("ENCRYPTED SPILL")&&p.contains("TEXT HASH B+ EQUALITY LOOKUP")));
    for bad in ["SELECT word FROM t ORDER BY n","SELECT DISTINCT COUNT(*) FROM t","SELECT DISTINCT word,COUNT(*) FROM t GROUP BY word","SELECT DISTINCT a.id FROM t JOIN t ON t.id=t.id","SELECT DISTINCT missing FROM t"]{
        assert!(sql::execute_script(&mut db,bad,|_|Ok(())).is_err(),"{bad}");
    }
}
#[test]
fn actual_external_spill_sql_exact_reference_and_callback_rollback(){
    let d=tempfile::tempdir().unwrap();let mut db=RelDb::create_encrypted(d.path().join("large.atomdb"),4096,b"fixture",None).unwrap();
    let mut t=db.transaction().unwrap();t.create_table("big",Schema{columns:vec![Column{name:"word".into(),data_type:Type::Text,nullable:false},Column{name:"n".into(),data_type:Type::Unsigned,nullable:false}]}).unwrap();
    let n=25_000u64;
    t.bulk_insert_sorted("big",(0..n).map(|id|Ok(Row{id,values:vec![Value::Text(format!("{:03}{}",id%257,"မြန်မာ".repeat(15))),Value::Unsigned(n-id)]}))).unwrap();t.commit().unwrap();
    // >4 MiB accounted projection state; exact external merge ordering and distinct across runs.
    let mut seen=0u64;
    sql::execute_prepared(&mut db,"SELECT id,n,word FROM big ORDER BY n ASC",&[],|e|{
        if let Event::Row(r)=e{
            let id=n-1-seen;
            assert_eq!(r,vec![Value::Unsigned(id),Value::Unsigned(seen+1),Value::Text(format!("{:03}{}",id%257,"မြန်မာ".repeat(15)))]);seen+=1;
        }Ok(())
    }).unwrap();assert_eq!(seen,n);
    let distinct=query(&mut db,"SELECT DISTINCT word FROM big ORDER BY word DESC",&[]);
    let expected=(0..257).rev().map(|g|vec![Value::Text(format!("{g:03}{}","မြန်မာ".repeat(15)))]).collect::<Vec<_>>();
    assert_eq!(distinct,expected);
    let mut rows=0;
    let result=sql::execute_script(&mut db,"INSERT INTO big VALUES(30000,'transient',0); SELECT id,n,word FROM big ORDER BY n ASC",|e|{
        if matches!(e,Event::Row(_)){rows+=1;return Err(Error::Invalid("cancel fixture"));}Ok(())
    });
    assert!(result.is_err());assert_eq!(rows,1);
    assert!(query(&mut db,"SELECT * FROM big WHERE id=30000",&[]).is_empty());
}
#[test]
fn checked_projected_row_budget_and_duplicate_amplification(){
    let(_d,mut db)=fixture();let mut t=db.transaction().unwrap();
    t.insert("t",Row{id:20,values:vec![Value::Text("x".repeat(600_000)),Value::Integer(1),Value::Real(1.)]}).unwrap();t.commit().unwrap();
    assert!(sql::execute_script(&mut db,"SELECT word,word FROM t ORDER BY word",|_|Ok(())).is_err());
    assert_eq!(query(&mut db,"SELECT COUNT(*) FROM t",&[]),vec![vec![Value::Unsigned(7)]]);
}
