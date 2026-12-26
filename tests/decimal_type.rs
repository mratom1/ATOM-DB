use atomdb::{relational::{RelDb,Value,Decimal,Type,Column,Schema,Row},sql::{self,Event},backup,compact,recovery};
fn v(s:&str)->Value{Value::Decimal(Decimal::parse(s).unwrap())}
fn run(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
fn bad(db:&mut RelDb,s:&str){let g=db.stats().unwrap().generation;assert!(sql::execute_script(db,s,|_|Ok(())).is_err(),"{s}");assert_eq!(db.stats().unwrap().generation,g);}
fn rows(db:&mut RelDb,s:&str)->Vec<Vec<Value>>{let mut out=vec![];sql::execute_prepared(db,s,&[],|e|{if let Event::Row(v)=e{out.push(v);}Ok(())}).unwrap();out}
#[test]
fn exact_decimal_sql_comparison_index_and_constraints(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create_encrypted(d.path().join("dec.atomdb"),4096,b"fixture",None).unwrap();
 run(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n UNSIGNED NOT NULL,d DECIMAL DEFAULT 1.000 CHECK(d>=-100)); INSERT INTO t(id,n) VALUES(1,1); INSERT INTO t VALUES(2,2,-99.999999999999999999999999999999999999),(3,3,0.00000000000000000000000000000000000001),(4,4,1.00),(5,5,NULL),(6,6,99999999999999999999999999999999999999); CREATE INDEX ix ON t(d); CREATE UNIQUE INDEX cover ON t(n) INCLUDE(d); CREATE INDEX composite ON t(n,d); CREATE INDEX part ON t(n) WHERE d=1.0;");
 assert_eq!(rows(&mut db,"SELECT id FROM t WHERE d=1.000"),vec![vec![Value::Unsigned(1)],vec![Value::Unsigned(4)]]);
 assert_eq!(rows(&mut db,"EXPLAIN SELECT id FROM t WHERE d=1"),vec![vec![Value::Text("DECIMAL HASH B+ EQUALITY LOOKUP ix".into())]]);
 assert_eq!(rows(&mut db,"EXPLAIN SELECT id FROM t WHERE d>0"),vec![vec![Value::Text("TABLE SCAN".into())]]);
 assert_eq!(rows(&mut db,"SELECT id FROM t WHERE d>0 AND d<1"),vec![vec![Value::Unsigned(3)]]);
 assert_eq!(rows(&mut db,"SELECT d FROM t WHERE n=2"),vec![vec![v("-99.999999999999999999999999999999999999")]]);
 assert_eq!(rows(&mut db,"SELECT id FROM t WHERE n=4 AND d=1"),vec![vec![Value::Unsigned(4)]]);
 assert_eq!(rows(&mut db,"SELECT MIN(d), MAX(d) FROM t"),vec![vec![v("-99.999999999999999999999999999999999999"),v("99999999999999999999999999999999999999")]]);
 assert_eq!(rows(&mut db,"SELECT DISTINCT d FROM t ORDER BY d ASC"),vec![vec![Value::Null],vec![v("-99.999999999999999999999999999999999999")],vec![v("0.00000000000000000000000000000000000001")],vec![v("1")],vec![v("99999999999999999999999999999999999999")]]);
 let g=rows(&mut db,"SELECT d,COUNT(*) FROM t GROUP BY d ORDER BY d ASC");assert_eq!(g[3],vec![v("1"),Value::Unsigned(2)]);
 for s in ["UPDATE t SET d=-101 WHERE id=1","UPDATE t SET d=1e3 WHERE id=1","UPDATE t SET d='NaN' WHERE id=1","CREATE UNIQUE INDEX bad ON t(d)","CREATE TABLE p(id UNSIGNED PRIMARY KEY,v DECIMAL(18,2))"]{bad(&mut db,s);}
 for wrong in [Value::Text("1".into()),Value::Real(1.0),Value::Blob(vec![0;17])]{assert!(sql::execute_prepared(&mut db,"SELECT id FROM t WHERE d=?",&[wrong],|_|Ok(())).is_err());}
 sql::execute_prepared(&mut db,"UPDATE t SET d=? WHERE id=4",&[v("0.10")],|_|Ok(())).unwrap();
 run(&mut db,"ALTER TABLE t ADD COLUMN exact DECIMAL NOT NULL DEFAULT 0.20000 CHECK(exact>=0);");
 assert_eq!(rows(&mut db,"SELECT d,exact FROM t WHERE id=4"),vec![vec![v("0.1"),v("0.2")]]);
 run(&mut db,"CREATE TABLE unique_decimal(id UNSIGNED PRIMARY KEY,d DECIMAL); CREATE UNIQUE INDEX ud ON unique_decimal(d); INSERT INTO unique_decimal VALUES(1,1.00),(2,NULL),(3,NULL);");
 bad(&mut db,"INSERT INTO unique_decimal VALUES(4,1.0000)");assert_eq!(db.lookup_unique("unique_decimal","d",&v("1")).unwrap().unwrap().id,1);
 assert_eq!(db.check().unwrap(),(2,9));
 run(&mut db,"CREATE TABLE calc(id UNSIGNED PRIMARY KEY,d DECIMAL); INSERT INTO calc VALUES(1,0.1),(2,0.2);");
 assert_eq!(rows(&mut db,"SELECT SUM(d), AVG(d) FROM calc"),vec![vec![v("0.3"),v("0.15")]]);
 run(&mut db,"INSERT INTO calc VALUES(3,0.2)");bad(&mut db,"SELECT AVG(d) FROM calc");
 assert_eq!(rows(&mut db,"SELECT SUM(d) FROM calc"),vec![vec![v("0.5")]]);

}
#[test]
fn encrypted_decimal_sort_spill_and_lifecycle(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("source.atomdb");let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();let mut tx=db.transaction().unwrap();
 tx.create_table("t",Schema{columns:vec![Column{name:"d".into(),data_type:Type::Decimal,nullable:false}]}).unwrap();
 let n=60_000u64;tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![Value::Decimal(Decimal::new((n-id)as i128,4)?)]}))).unwrap();tx.commit().unwrap();
 let mut seen=0u64;sql::execute_script(&mut db,"SELECT d FROM t ORDER BY d",|e|{if let Event::Row(row)=e{seen+=1;assert_eq!(row,vec![Value::Decimal(Decimal::new(seen as i128,4).unwrap())]);}Ok(())}).unwrap();assert_eq!(seen,n);
 let generation=db.stats().unwrap().generation;run(&mut db,"UPDATE t SET d=-123456789.0123456789 WHERE id=0;");
 let c=d.path().join("packed.atomdb");let a=d.path().join("archive.enc");let r=d.path().join("restore.atomdb");let old=d.path().join("old.atomdb");
 compact::encrypted_relational(&mut db,&c,b"pack",None).unwrap();backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restore",None).unwrap();
 for(path,pw)in[(&c,b"pack".as_slice()),(&r,b"restore".as_slice())]{let mut copy=RelDb::open_encrypted(path,pw,None).unwrap();assert_eq!(copy.get("t",0).unwrap().unwrap().values,vec![v("-123456789.0123456789")]);assert_eq!(copy.check().unwrap(),(1,n));}
 drop(db);recovery::relational(&p,&old,generation,b"fixture",None,b"old",None).unwrap();let mut old=RelDb::open_encrypted(&old,b"old",None).unwrap();assert_eq!(old.get("t",0).unwrap().unwrap().values,vec![v("6")]);assert_eq!(old.check().unwrap(),(1,n));
}
