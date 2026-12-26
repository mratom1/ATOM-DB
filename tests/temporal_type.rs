use atomdb::{relational::{RelDb,Value,Date,Time,Timestamp,Type,Column,Schema,Row},sql::{self,Event},backup,compact,recovery};
fn date(s:&str)->Value{Value::Date(Date::parse(s).unwrap())}
fn time(s:&str)->Value{Value::Time(Time::parse(s).unwrap())}
fn ts(s:&str)->Value{Value::Timestamp(Timestamp::parse(s).unwrap())}
fn run(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
fn rows(db:&mut RelDb,s:&str)->Vec<Vec<Value>>{let mut out=vec![];sql::execute_prepared(db,s,&[],|e|{if let Event::Row(v)=e{out.push(v);}Ok(())}).unwrap();out}
fn bad(db:&mut RelDb,s:&str){let g=db.stats().unwrap().generation;assert!(sql::execute_script(db,s,|_|Ok(())).is_err(),"{s}");assert_eq!(db.stats().unwrap().generation,g);}
#[test]
fn temporal_sql_ordered_indexes_offset_equivalence_and_constraints(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create_encrypted(d.path().join("temporal.atomdb"),4096,b"fixture",None).unwrap();
 run(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, day DATE DEFAULT '1970-01-01' CHECK(day>='0001-01-01'), clock TIME DEFAULT '00:00:00', stamp TIMESTAMP); INSERT INTO t VALUES(1,'1969-12-31','23:59:59.999999','1969-12-31T23:59:59.999999Z'),(2,DEFAULT,DEFAULT,'1970-01-01T06:30:00+06:30'),(3,'2000-02-29','12:00:00','2000-02-29T00:00:00Z'),(4,'9999-12-31','23:59:59.999999','9999-12-31T23:59:59.999999Z'),(5,NULL,NULL,NULL),(6,'0001-01-01','00:00:00','0001-01-01T00:00:00Z');");
 let reference=rows(&mut db,"SELECT id FROM t WHERE stamp>='1969-12-31T23:59:59.999999Z' AND stamp<'2000-02-29T00:00:00Z' ORDER BY id");
 assert_eq!(reference,vec![vec![Value::Unsigned(1)],vec![Value::Unsigned(2)]]);
 run(&mut db,"CREATE UNIQUE INDEX ix_stamp ON t(stamp); CREATE INDEX ix_day ON t(day); CREATE INDEX ix_clock ON t(clock); CREATE UNIQUE INDEX ix_cover ON t(stamp) INCLUDE(day,clock); CREATE INDEX ix_partial ON t(day) WHERE clock='00:00:00'; CREATE INDEX ix_tuple ON t(day,clock);");
 assert_eq!(rows(&mut db,"EXPLAIN SELECT id FROM t WHERE stamp<'1970-01-01T00:00:00Z'"),vec![vec![Value::Text("UNIQUE B+ TREE RANGE ix_stamp".into())]]);
 assert_eq!(rows(&mut db,"SELECT id FROM t WHERE stamp>='1969-12-31T23:59:59.999999Z' AND stamp<'2000-02-29T00:00:00Z' ORDER BY id"),reference);
 assert_eq!(rows(&mut db,"EXPLAIN SELECT id FROM t WHERE stamp>='1969-12-31T23:59:59.999999Z' AND stamp<'2000-02-29T00:00:00Z'"),vec![vec![Value::Text("UNIQUE B+ TREE RANGE ix_stamp".into())]]);
 assert!(rows(&mut db,"SELECT id FROM t WHERE stamp>'2000-02-29T00:00:00Z' AND stamp<'1970-01-01T00:00:00Z'").is_empty());
 assert!(rows(&mut db,"SELECT id FROM t WHERE stamp>=NULL AND stamp<'2000-02-29T00:00:00Z'").is_empty());

 assert_eq!(rows(&mut db,"SELECT id FROM t WHERE day<'1970-01-01'"),vec![vec![Value::Unsigned(6)],vec![Value::Unsigned(1)]]);
 assert_eq!(rows(&mut db,"SELECT id FROM t WHERE clock='23:59:59.999999'"),vec![vec![Value::Unsigned(1)],vec![Value::Unsigned(4)]]);
 assert_eq!(rows(&mut db,"SELECT day,clock FROM t WHERE stamp='1970-01-01T00:00:00Z'"),vec![vec![date("1970-01-01"),time("00:00:00")]]);
 assert_eq!(rows(&mut db,"SELECT MIN(stamp),MAX(stamp) FROM t"),vec![vec![ts("0001-01-01T00:00:00Z"),ts("9999-12-31T23:59:59.999999Z")]]);
 assert_eq!(rows(&mut db,"SELECT clock,COUNT(*) FROM t GROUP BY clock ORDER BY clock ASC"),vec![vec![Value::Null,Value::Unsigned(1)],vec![time("00:00:00"),Value::Unsigned(2)],vec![time("12:00:00"),Value::Unsigned(1)],vec![time("23:59:59.999999"),Value::Unsigned(2)]]);
 assert_eq!(rows(&mut db,"SELECT DISTINCT day FROM t ORDER BY day"),vec![vec![Value::Null],vec![date("0001-01-01")],vec![date("1969-12-31")],vec![date("1970-01-01")],vec![date("2000-02-29")],vec![date("9999-12-31")]]);
 for s in ["UPDATE t SET stamp='1969-12-31T19:00:00-05:00' WHERE id=3","UPDATE t SET day='1900-02-29' WHERE id=3","UPDATE t SET clock='24:00:00' WHERE id=3","UPDATE t SET stamp='1970-01-01T00:00:00' WHERE id=3","SELECT SUM(stamp) FROM t","SELECT AVG(day) FROM t","SELECT day FROM t WHERE day LIKE '2%'","CREATE TABLE c(id UNSIGNED PRIMARY KEY,p DATE REFERENCES t(id))"]{bad(&mut db,s);}
 for wrong in [Value::Integer(0),Value::Text("1970-01-01".into()),time("00:00:00")]{assert!(sql::execute_prepared(&mut db,"SELECT day FROM t WHERE day=?",&[wrong],|_|Ok(())).is_err());}
 run(&mut db,"ALTER TABLE t ADD COLUMN instant TIMESTAMP DEFAULT '1969-12-31T23:59:59.999999Z' CHECK(instant<'1970-01-01T00:00:00Z');");
 assert_eq!(rows(&mut db,"SELECT instant FROM t WHERE id=2"),vec![vec![ts("1969-12-31T23:59:59.999999Z")]]);
 bad(&mut db,"UPDATE t SET instant='1970-01-01T00:00:00Z' WHERE id=2");assert_eq!(db.check().unwrap(),(1,6));
}
#[test]
fn temporal_encrypted_sort_and_lifecycle(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("source.atomdb");let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();let mut tx=db.transaction().unwrap();
 tx.create_table("t",Schema{columns:vec![Column{name:"ts".into(),data_type:Type::Timestamp,nullable:false}]}).unwrap();
 let n=60_000u64;
 tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![Value::Timestamp(Timestamp::new(0-id as i64)?)]}))).unwrap();tx.commit().unwrap();
 let mut seen=0u64;sql::execute_script(&mut db,"SELECT ts FROM t ORDER BY ts",|e|{if let Event::Row(v)=e{assert_eq!(v,vec![Value::Timestamp(Timestamp::new(-((n-1-seen)as i64)).unwrap())]);seen+=1;}Ok(())}).unwrap();assert_eq!(seen,n);
 let g=db.stats().unwrap().generation;run(&mut db,"UPDATE t SET ts='1970-01-01T00:00:00.000001Z' WHERE id=0;");
 let c=d.path().join("packed.atomdb");let a=d.path().join("backup.enc");let r=d.path().join("restore.atomdb");let old=d.path().join("old.atomdb");
 compact::encrypted_relational(&mut db,&c,b"pack",None).unwrap();backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restore",None).unwrap();
 for(path,pw)in[(&c,b"pack".as_slice()),(&r,b"restore".as_slice())]{let mut copy=RelDb::open_encrypted(path,pw,None).unwrap();assert_eq!(copy.get("t",0).unwrap().unwrap().values,vec![ts("1970-01-01T00:00:00.000001Z")]);assert_eq!(copy.check().unwrap(),(1,n));}
 drop(db);recovery::relational(&p,&old,g,b"fixture",None,b"old",None).unwrap();let mut old=RelDb::open_encrypted(&old,b"old",None).unwrap();assert_eq!(old.get("t",0).unwrap().unwrap().values,vec![ts("1970-01-01T00:00:00Z")]);assert_eq!(old.check().unwrap(),(1,n));
}
