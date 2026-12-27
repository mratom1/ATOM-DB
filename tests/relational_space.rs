use atomdb::{relational::{RelDb,Row,Value},sql::execute_script};
fn script(d:&mut RelDb,s:&str){execute_script(d,s,|_|Ok(())).unwrap();}
#[test]
fn relational_space_census_protects_both_headers_and_all_nested_index_rows(){
    let t=tempfile::tempdir().unwrap();let p=t.path().join("space.atomdb");
    let mut d=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
    script(&mut d,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, word TEXT, n UNSIGNED, payload TEXT); CREATE TABLE other(id UNSIGNED PRIMARY KEY, n UNSIGNED);");
    let mut tx=d.transaction().unwrap();
    for id in 1..=150{
        tx.insert("t",Row{id,values:vec![Value::Text("common word".into()),Value::Unsigned(id%7),Value::Text("large ".repeat(1000))]}).unwrap();
        tx.insert("other",Row{id,values:vec![Value::Unsigned(id)]}).unwrap();
    }
    tx.commit().unwrap();
    script(&mut d,"CREATE INDEX iw ON t(word); CREATE INDEX inum ON t(n); CREATE INDEX ic ON t(word,n); CREATE FULLTEXT INDEX ift ON t(word); CREATE UNIQUE INDEX iu ON other(n);");
    assert_eq!(d.check().unwrap(),(2,300));
    let initial=d.space_report(8*1024*1024).unwrap();
    assert_eq!(initial.allocated_pages,initial.current_reachable_pages+initial.fallback_only_pages+initial.unreachable_both_pages);
    assert!(initial.current_reachable_pages>150);
    for n in 1..=3{script(&mut d,&format!("UPDATE t SET word='changed{n}' WHERE id=1; UPDATE t SET n={} WHERE id=2;",n+10));}
    assert_eq!(d.check().unwrap(),(2,300));
    drop(d);let before=std::fs::read(&p).unwrap();let mut d=RelDb::open_encrypted(&p,b"fixture",None).unwrap();let report=d.space_report(8*1024*1024).unwrap();
    assert_eq!(report.allocated_pages,report.current_reachable_pages+report.fallback_only_pages+report.unreachable_both_pages);
    assert!(report.fallback_only_pages>0&&report.unreachable_both_pages>0);
    assert_eq!(report.unreachable_logical_bytes,report.unreachable_both_pages*4096);
    assert!(d.space_report(2).is_err());drop(d);assert_eq!(std::fs::read(&p).unwrap(),before);
    let mut d=RelDb::open_encrypted(&p,b"fixture",None).unwrap();
    assert_eq!(d.space_report(8*1024*1024).unwrap(),report);assert_eq!(d.check().unwrap(),(2,300));
}
