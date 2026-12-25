use atomdb::{relational::{RelDb,Value,Column,Type,Schema,Row},sql::{self,Event}};
fn query(db:&mut RelDb,s:&str,params:&[Value])->Vec<Vec<Value>>{
    let mut r=vec![];sql::execute_prepared(db,s,params,|e|{if let Event::Row(row)=e{r.push(row);}Ok(())}).unwrap();r
}
fn fixture()->(tempfile::TempDir,RelDb){
    let d=tempfile::tempdir().unwrap();let mut db=RelDb::create_encrypted(d.path().join("join.atomdb"),4096,b"fixture",None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE departments(id UNSIGNED PRIMARY KEY, name TEXT); INSERT INTO departments VALUES(1,'မြန်မာ'),(2,'😀'),(18446744073709551615,'maximum'); CREATE TABLE people(id UNSIGNED PRIMARY KEY, dept INTEGER, person TEXT); INSERT INTO people VALUES(0,1,'one'),(1,1,'two'),(2,2,'three'),(3,NULL,'null'),(4,-1,'negative'),(5,99,'missing'); CREATE TABLE unsigned_people(id UNSIGNED PRIMARY KEY, dept UNSIGNED); INSERT INTO unsigned_people VALUES(18446744073709551615,18446744073709551615);",|_|Ok(())).unwrap();
    (d,db)
}
#[test]
fn indexed_inner_join_duplicates_null_negative_missing_unsigned_and_unicode(){
    let (_d,mut db)=fixture();
    let expected=vec![vec![Value::Unsigned(0),Value::Text("one".into()),Value::Text("မြန်မာ".into())],vec![Value::Unsigned(1),Value::Text("two".into()),Value::Text("မြန်မာ".into())],vec![Value::Unsigned(2),Value::Text("three".into()),Value::Text("😀".into())]];
    assert_eq!(query(&mut db,"SELECT people.id,people.person,departments.name FROM people INNER JOIN departments ON people.dept=departments.id ORDER BY people.id ASC",&[]),expected);
    assert_eq!(query(&mut db,"SELECT people.id,people.person,departments.name FROM people JOIN departments ON departments.id=people.dept",&[]),expected);
    assert_eq!(query(&mut db,"SELECT unsigned_people.id,departments.name FROM unsigned_people JOIN departments ON unsigned_people.dept=departments.id",&[]),vec![vec![Value::Unsigned(u64::MAX),Value::Text("maximum".into())]]);
    assert_eq!(query(&mut db,"SELECT * FROM people JOIN departments ON people.dept=departments.id WHERE people.id=?",&[Value::Unsigned(0)]),vec![vec![Value::Unsigned(0),Value::Integer(1),Value::Text("one".into()),Value::Unsigned(1),Value::Text("မြန်မာ".into())]]);
    assert_eq!(query(&mut db,"SELECT people.id FROM people JOIN departments ON people.dept=departments.id WHERE departments.name=? LIMIT ?",&[Value::Text("မြန်မာ".into()),Value::Unsigned(1)]),vec![vec![Value::Unsigned(0)]]);
    assert!(query(&mut db,"SELECT people.id FROM people JOIN departments ON people.dept=departments.id WHERE departments.name=?",&[Value::Text("' OR 1=1; --".into())]).is_empty());
    assert!(query(&mut db,"SELECT people.id FROM people JOIN departments ON people.dept=departments.id LIMIT 0",&[]).is_empty());
    assert!(matches!(&query(&mut db,"EXPLAIN SELECT people.id FROM people JOIN departments ON people.dept=departments.id",&[])[0][0],Value::Text(p)if p.contains("RIGHT PRIMARY B+ TREE LOOKUP departments")));
}
#[test]
fn rejects_unsupported_join_shapes_before_any_result_and_unwanted_writes(){
    let(_d,mut db)=fixture();
    for bad in ["SELECT id FROM people JOIN departments ON people.dept=departments.id","SELECT people.id FROM people JOIN departments ON people.person=departments.id","SELECT people.id FROM people JOIN departments ON people.dept=departments.name","SELECT people.id FROM people JOIN departments ON people.dept=people.id","SELECT unknown.id FROM people JOIN departments ON people.dept=departments.id","SELECT people.id FROM people LEFT JOIN departments ON people.dept=departments.id","SELECT people.id FROM people JOIN departments ON people.dept=departments.id ORDER BY people.id DESC","SELECT people.id FROM people JOIN departments ON people.dept=departments.id ORDER BY departments.id","SELECT people.id FROM people JOIN departments ON people.dept=departments.id WHERE missing.name='foo'","SELECT people.id FROM people JOIN people ON people.dept=people.id","SELECT COUNT(*) FROM people JOIN departments ON people.dept=departments.id"]{
        let mut emitted=0;assert!(sql::execute_script(&mut db,bad,|e|{if matches!(e,Event::Row(_)){emitted+=1;}Ok(())}).is_err(),"{bad}");assert_eq!(emitted,0);
    }
    assert!(sql::execute_script(&mut db,"INSERT INTO people VALUES(10,1,'rollback'); SELECT people.id FROM people JOIN departments ON people.person=departments.id;",|_|Ok(())).is_err());
    assert!(query(&mut db,"SELECT * FROM people WHERE id=10",&[]).is_empty());
}
#[test]
fn bounded_batches_resume_exactly_and_maximum_id_no_wrap(){
    let(_d,mut db)=fixture();
    let mut t=db.transaction().unwrap();t.create_table("many",Schema{columns:vec![Column{name:"dept".into(),data_type:Type::Unsigned,nullable:true}]}).unwrap();
    let mut ids=(0..2000u64).collect::<Vec<_>>();ids.push(u64::MAX);
    t.bulk_insert_sorted("many",ids.iter().copied().map(|i|Ok(Row{id:i,values:vec![if i%3==0{Value::Null}else{Value::Unsigned(1)}]}))).unwrap();t.commit().unwrap();
    let rows=query(&mut db,"SELECT many.id,departments.name FROM many JOIN departments ON many.dept=departments.id ORDER BY many.id",&[]);
    let expected=ids.into_iter().filter(|i|i%3!=0).map(|i|vec![Value::Unsigned(i),Value::Text("မြန်မာ".into())]).collect::<Vec<_>>();
    assert_eq!(rows,expected);
    let subset=query(&mut db,"SELECT many.id,departments.name FROM many JOIN departments ON many.dept=departments.id WHERE many.id >= ? LIMIT ?",&[Value::Unsigned(1000),Value::Unsigned(10)]);
    assert_eq!(subset,expected.into_iter().filter(|r|matches!(r[0],Value::Unsigned(i) if i>=1000)).take(10).collect::<Vec<_>>());
}
#[test]
fn payload_budget_resumes_without_drops_and_prevents_duplicate_projection_amplification(){
    let(_d,mut db)=fixture();
    let mut t=db.transaction().unwrap();t.create_table("wide",Schema{columns:vec![Column{name:"dept".into(),data_type:Type::Unsigned,nullable:false},Column{name:"payload".into(),data_type:Type::Blob,nullable:false}]}).unwrap();
    t.bulk_insert_sorted("wide",(0..8u64).map(|i|Ok(Row{id:i,values:vec![Value::Unsigned(1),Value::Blob(vec![i as u8;3*1024*1024])]}))).unwrap();t.commit().unwrap();
    assert_eq!(query(&mut db,"SELECT wide.id FROM wide JOIN departments ON wide.dept=departments.id",&[]),(0..8).map(|i|vec![Value::Unsigned(i)]).collect::<Vec<_>>());
    let mut statement=String::from("SELECT ");statement.push_str(&vec!["wide.payload";6].join(","));statement.push_str(" FROM wide JOIN departments ON wide.dept=departments.id");
    let mut emits=0;let err=sql::execute_script(&mut db,&statement,|e|{if matches!(e,Event::Row(_)){emits+=1;}Ok(())}).unwrap_err();
    assert!(err.to_string().contains("projected row exceeds memory limit"));assert_eq!(emits,0);
}
#[test]
fn query_local_right_cache_never_reuses_stale_hits_or_misses(){
    let(_d,mut db)=fixture();
    let s="SELECT people.id,departments.name FROM people JOIN departments ON people.dept=departments.id";
    assert_eq!(query(&mut db,s,&[]).len(),3);
    sql::execute_script(&mut db,"UPDATE departments SET name='updated' WHERE id=1; INSERT INTO departments VALUES(99,'previous miss');",|_|Ok(())).unwrap();
    let result=query(&mut db,s,&[]);
    assert_eq!(result,vec![vec![Value::Unsigned(0),Value::Text("updated".into())],vec![Value::Unsigned(1),Value::Text("updated".into())],vec![Value::Unsigned(2),Value::Text("😀".into())],vec![Value::Unsigned(5),Value::Text("previous miss".into())]]);
    sql::execute_script(&mut db,"DELETE FROM departments WHERE id=1;",|_|Ok(())).unwrap();
    assert_eq!(query(&mut db,s,&[]),vec![vec![Value::Unsigned(2),Value::Text("😀".into())],vec![Value::Unsigned(5),Value::Text("previous miss".into())]]);
}
