use atomdb::{Result,relational::{RelDb,Value},sql::{PreparedStatement,execute_script,Event}};
fn rows(db:&mut RelDb,p:&PreparedStatement,args:&[Value])->Result<Vec<Vec<Value>>>{
    let mut v=Vec::new();p.execute(db,args,|e|{if let Event::Row(r)=e{v.push(r)}Ok(())})?;Ok(v)
}
#[test]
fn primary_template_binds_each_invocation_and_obeys_schema_changes()->Result<()>{
    let d=tempfile::tempdir()?;let mut db=RelDb::create(d.path().join("test.atomdb"),4096)?;
    execute_script(&mut db,"CREATE TABLE kv(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO kv VALUES(1,'one'),(2,'two')",|_|Ok(()))?;
    let p=PreparedStatement::prepare("SELECT v FROM kv WHERE id=?")?;
    assert_eq!(rows(&mut db,&p,&[Value::Unsigned(1)])?,vec![vec![Value::Text("one".into())]]);
    assert_eq!(rows(&mut db,&p,&[Value::Integer(2)])?,vec![vec![Value::Text("two".into())]]);
    assert!(rows(&mut db,&p,&[Value::Text("1 OR 1=1".into())]).is_err());
    assert!(rows(&mut db,&p,&[Value::Integer(-1)]).is_err());
    assert!(rows(&mut db,&p,&[]).is_err());
    assert!(rows(&mut db,&p,&[Value::Unsigned(3)])?.is_empty());
    execute_script(&mut db,"UPDATE kv SET v='changed' WHERE id=1",|_|Ok(()))?;
    assert_eq!(rows(&mut db,&p,&[Value::Unsigned(1)])?,vec![vec![Value::Text("changed".into())]]);
    let count=PreparedStatement::prepare("SELECT COUNT(*) FROM kv WHERE id=?")?;
    assert_eq!(rows(&mut db,&count,&[Value::Unsigned(1)])?,vec![vec![Value::Unsigned(1)]]);
    let lim=PreparedStatement::prepare("SELECT v FROM kv WHERE id=? LIMIT 0")?;
    assert!(rows(&mut db,&lim,&[Value::Unsigned(1)])?.is_empty());
    execute_script(&mut db,"ALTER TABLE kv RENAME COLUMN v TO renamed",|_|Ok(()))?;
    assert!(rows(&mut db,&p,&[Value::Unsigned(1)]).is_err());
    Ok(())
}
