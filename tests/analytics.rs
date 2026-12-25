use atomdb::{relational::{RelDb,Value,Row},sql::{self,Event}};
fn rows(db:&mut RelDb,s:&str)->Vec<Vec<Value>>{
    let mut r=vec![];sql::execute_script(db,s,|e|{if let Event::Row(v)=e{r.push(v);}Ok(())}).unwrap();r
}
fn fixture()->(tempfile::TempDir,RelDb){
    let d=tempfile::tempdir().unwrap();
    let mut db=RelDb::create_encrypted(d.path().join("analytics.atomdb"),4096,b"fixture",None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, grp TEXT, n INTEGER, u UNSIGNED, r REAL); INSERT INTO t VALUES(1,'မြန်မာ',-3,1,1.0),(2,'မြန်မာ',5,4,2.5),(3,'beta',7,9,-2.5),(4,'beta',NULL,10,NULL),(5,NULL,NULL,NULL,NULL); CREATE INDEX ix_grp ON t(grp); CREATE INDEX ix_n ON t(n);",|_|Ok(())).unwrap();
    (d,db)
}
#[test]
fn streaming_aggregate_null_semantics_numeric_types_and_overflow(){
    let (_d,mut db)=fixture();
    assert_eq!(rows(&mut db,"SELECT COUNT(*), COUNT(n), SUM(n), AVG(n), MIN(n), MAX(n), SUM(u), SUM(r), MIN(grp), MAX(grp) FROM t"),vec![vec![Value::Unsigned(5),Value::Unsigned(3),Value::Integer(9),Value::Real(3.),Value::Integer(-3),Value::Integer(7),Value::Unsigned(24),Value::Real(1.),Value::Text("beta".into()),Value::Text("မြန်မာ".into())]]);
    assert_eq!(rows(&mut db,"SELECT COUNT(n), SUM(n), AVG(n), MIN(n), MAX(n) FROM t WHERE id=999"),vec![vec![Value::Unsigned(0),Value::Null,Value::Null,Value::Null,Value::Null]]);
    assert_eq!(rows(&mut db,"SELECT COUNT(n), SUM(n) FROM t WHERE grp IS NULL"),vec![vec![Value::Unsigned(0),Value::Null]]);
    assert!(rows(&mut db,"SELECT SUM(n) FROM t LIMIT 0").is_empty());
    assert_eq!(rows(&mut db,"SELECT COUNT(*) FROM t"),vec![vec![Value::Unsigned(5)]]);
    assert!(sql::execute_script(&mut db,"SELECT SUM(grp) FROM t",|_|Ok(())).is_err());
    assert!(sql::execute_script(&mut db,"SELECT AVG(missing) FROM t",|_|Ok(())).is_err());
    sql::execute_script(&mut db,"CREATE TABLE ov(id UNSIGNED PRIMARY KEY, u UNSIGNED, i INTEGER); INSERT INTO ov VALUES(1,18446744073709551615,9223372036854775807),(2,1,1);",|_|Ok(())).unwrap();
    assert!(sql::execute_script(&mut db,"SELECT SUM(u) FROM ov",|_|Ok(())).is_err());
    assert!(sql::execute_script(&mut db,"SELECT SUM(i) FROM ov",|_|Ok(())).is_err());
    assert_eq!(rows(&mut db,"SELECT AVG(u) FROM ov"),vec![vec![Value::Real(9223372036854775808.0)]]);
}
#[test]
fn grouped_having_order_limit_index_and_typed_parameters(){
    let(_d,mut db)=fixture();
    assert_eq!(rows(&mut db,"SELECT grp, COUNT(*), COUNT(n), SUM(n), MIN(n), MAX(n) FROM t GROUP BY grp ORDER BY grp DESC"),vec![
        vec![Value::Text("မြန်မာ".into()),Value::Unsigned(2),Value::Unsigned(2),Value::Integer(2),Value::Integer(-3),Value::Integer(5)],
        vec![Value::Text("beta".into()),Value::Unsigned(2),Value::Unsigned(1),Value::Integer(7),Value::Integer(7),Value::Integer(7)],
        vec![Value::Null,Value::Unsigned(1),Value::Unsigned(0),Value::Null,Value::Null,Value::Null]]);
    let mut out=vec![];
    sql::execute_prepared(&mut db,"SELECT grp, COUNT(*), SUM(n) FROM t WHERE n >= ? GROUP BY grp HAVING SUM(n) > ? ORDER BY grp ASC LIMIT ?", &[Value::Integer(-3),Value::Integer(1),Value::Unsigned(1)],|e|{if let Event::Row(v)=e{out.push(v);}Ok(())}).unwrap();
    assert_eq!(out,vec![vec![Value::Text("beta".into()),Value::Unsigned(1),Value::Integer(7)]]);
    let plan=rows(&mut db,"EXPLAIN SELECT grp, SUM(n) FROM t WHERE grp='မြန်မာ' GROUP BY grp");
    assert!(matches!(&plan[0][0],Value::Text(s)if s.contains("BOUNDED B-TREE GROUP AGGREGATE")&&s.contains("TEXT HASH B+ EQUALITY LOOKUP")));
    assert!(rows(&mut db,"SELECT grp,SUM(n) FROM t WHERE id=999 GROUP BY grp").is_empty());
    for bad in ["SELECT grp,n,SUM(n) FROM t GROUP BY grp","SELECT grp,SUM(n) FROM t","SELECT grp FROM t GROUP BY grp","SELECT grp,SUM(n) FROM t GROUP BY grp HAVING COUNT(*)>1","SELECT grp,SUM(n) FROM t GROUP BY grp ORDER BY n"]{
        assert!(sql::execute_script(&mut db,bad,|_|Ok(())).is_err(),"{bad}");
    }
}
#[test]
fn bounded_group_memory_rejects_large_state_and_rolls_back_script(){
    let(_d,mut db)=fixture();
    let mut tx=db.transaction().unwrap();
    tx.insert("t",Row{id:10,values:vec![Value::Text("x".repeat(1024*1024+1)),Value::Integer(1),Value::Unsigned(1),Value::Real(1.)]}).unwrap();tx.commit().unwrap();
    assert!(sql::execute_script(&mut db,"INSERT INTO t VALUES(11,'transient',1,1,1.0); SELECT grp,COUNT(*) FROM t GROUP BY grp;",|_|Ok(())).is_err());
    assert!(rows(&mut db,"SELECT * FROM t WHERE id=11").is_empty());
    assert_eq!(rows(&mut db,"SELECT COUNT(*) FROM t"),vec![vec![Value::Unsigned(6)]]);
}
#[test]
fn group_budget_rejects_high_cardinality_without_partial_rows(){
    use atomdb::relational::{Column,Schema,Type};
    let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("groups.atomdb"),4096).unwrap();
    let mut t=db.transaction().unwrap();t.create_table("g",Schema{columns:vec![Column{name:"n".into(),data_type:Type::Unsigned,nullable:false}]}).unwrap();
    t.bulk_insert_sorted("g",(0..60_000).map(|i|Ok(Row{id:i,values:vec![Value::Unsigned(i)]}))).unwrap();t.commit().unwrap();
    let mut out=0;let err=sql::execute_script(&mut db,"SELECT n,COUNT(*) FROM g GROUP BY n",|e|{if matches!(e,Event::Row(_)){out+=1;}Ok(())}).unwrap_err();
    assert!(err.to_string().contains("aggregation memory budget exceeded"));assert_eq!(out,0);
    assert_eq!(rows(&mut db,"SELECT COUNT(*) FROM g"),vec![vec![Value::Unsigned(60000)]]);
}
