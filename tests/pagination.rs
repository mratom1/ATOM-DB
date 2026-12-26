use atomdb::{relational::{RelDb,Value},sql::{self,Event}};
fn script(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
fn rows(db:&mut RelDb,s:&str,p:&[Value])->Vec<Vec<Value>>{let mut r=vec![];sql::execute_prepared(db,s,p,|e|{if let Event::Row(v)=e{r.push(v);}Ok(())}).unwrap();r}
fn ids(db:&mut RelDb,s:&str,p:&[Value])->Vec<u64>{rows(db,s,p).into_iter().map(|v|match v[0]{Value::Unsigned(i)=>i,_=>panic!("id type")}).collect()}
fn text(s:&str)->Value{Value::Text(s.into())}
#[test]
fn primary_keyset_offset_and_unsigned_bounds_across_index_routes(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("paging.atomdb"),4096).unwrap();
 script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, n INTEGER, label TEXT, group_id UNSIGNED); INSERT INTO t VALUES(0,-1,'zero',1),(1,10,'one',1),(2,20,'two',1),(3,30,'three',2),(4,40,'four',2),(5,50,'five',2),(18446744073709551615,99,'last',3); CREATE UNIQUE INDEX ix_n ON t(n); CREATE INDEX ix_group ON t(group_id); CREATE UNIQUE INDEX ix_cover ON t(n) INCLUDE(label);");
 assert_eq!(ids(&mut db,"SELECT id FROM t ORDER BY id LIMIT 2 OFFSET 2",&[]),vec![2,3]);
 assert_eq!(ids(&mut db,"SELECT id FROM t WHERE id>? ORDER BY id LIMIT ? OFFSET ?",&[Value::Unsigned(1),Value::Unsigned(2),Value::Unsigned(1)]),vec![3,4]);
 assert_eq!(rows(&mut db,"EXPLAIN SELECT id FROM t WHERE id>=2 AND id<5 ORDER BY id LIMIT 2",&[]),vec![vec![text("PRIMARY B+ TREE RANGE")]]);
 assert_eq!(ids(&mut db,"SELECT id FROM t WHERE id>=2 AND id<5 ORDER BY id LIMIT 2",&[]),vec![2,3]);
 assert_eq!(ids(&mut db,"SELECT id FROM t WHERE id<0",&[]),Vec::<u64>::new());
 assert_eq!(ids(&mut db,"SELECT id FROM t WHERE id>18446744073709551615",&[]),Vec::<u64>::new());
 assert_eq!(ids(&mut db,"SELECT id FROM t WHERE id>=18446744073709551615",&[]),vec![u64::MAX]);
 assert!(ids(&mut db,"SELECT id FROM t WHERE id>5 AND id<5",&[]).is_empty());
 assert_eq!(ids(&mut db,"SELECT id FROM t WHERE n>=10 AND n<50 LIMIT 2 OFFSET 1",&[]),vec![2,3]);
 assert_eq!(ids(&mut db,"SELECT id FROM t WHERE group_id=2 ORDER BY id LIMIT 1 OFFSET 1",&[]),vec![4]);
 assert_eq!(rows(&mut db,"SELECT label FROM t WHERE n=20 LIMIT 1 OFFSET 1",&[]),Vec::<Vec<Value>>::new());
 assert_eq!(ids(&mut db,"SELECT id FROM t OFFSET 5",&[]),vec![5,u64::MAX]);
 assert!(ids(&mut db,"SELECT id FROM t LIMIT 0 OFFSET 18446744073709551615",&[]).is_empty());
 assert_eq!(rows(&mut db,"SELECT COUNT(*) FROM t LIMIT 1 OFFSET 0",&[]),vec![vec![Value::Unsigned(7)]]);
 assert!(rows(&mut db,"SELECT COUNT(*) FROM t OFFSET 1",&[]).is_empty());
 for q in ["SELECT id FROM t LIMIT -1","SELECT id FROM t OFFSET -1","SELECT id FROM t OFFSET 18446744073709551616","SELECT id FROM t LIMIT 1 OFFSET 1 OFFSET 2","EXPLAIN ANALYZE DELETE FROM t WHERE id=1"]{assert!(sql::execute_script(&mut db,q,|_|Ok(())).is_err(),"{q}");}
 let g=db.stats().unwrap().generation;
 let r=rows(&mut db,"EXPLAIN ANALYZE SELECT id FROM t WHERE id>1 ORDER BY id LIMIT 2",&[]);
 assert_eq!(r.len(),1);assert_eq!(r[0][0],text("PRIMARY B+ TREE RANGE"));assert_eq!(r[0][1],Value::Unsigned(2));assert!(matches!(r[0][2],Value::Unsigned(_)));assert_eq!(db.stats().unwrap().generation,g);
}
#[test]
fn offset_after_distinct_sort_group_having_and_join(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create_encrypted(d.path().join("rel.atomdb"),4096,b"fixture",None).unwrap();
 script(&mut db,"CREATE TABLE parent(id UNSIGNED PRIMARY KEY,name TEXT); CREATE TABLE t(id UNSIGNED PRIMARY KEY,pid UNSIGNED,n UNSIGNED); INSERT INTO parent VALUES(1,'one'),(2,'two'),(3,'three'); INSERT INTO t VALUES(1,1,10),(2,1,10),(3,2,20),(4,2,20),(5,3,30),(6,3,30);");
 assert_eq!(rows(&mut db,"SELECT DISTINCT n FROM t ORDER BY n DESC LIMIT 1 OFFSET 1",&[]),vec![vec![Value::Unsigned(20)]]);
 assert!(rows(&mut db,"SELECT SUM(n) FROM t OFFSET 1",&[]).is_empty());
 assert!(rows(&mut db,"SELECT AVG(n) FROM t HAVING AVG(n)>0 OFFSET 1",&[]).is_empty());
 assert_eq!(rows(&mut db,"SELECT n FROM t ORDER BY n ASC LIMIT 2 OFFSET 1",&[]),vec![vec![Value::Unsigned(10)],vec![Value::Unsigned(20)]]);
 assert_eq!(rows(&mut db,"SELECT pid,COUNT(*) FROM t GROUP BY pid HAVING COUNT(*)>=2 ORDER BY pid LIMIT 1 OFFSET 1",&[]),vec![vec![Value::Unsigned(2),Value::Unsigned(2)]]);
 assert_eq!(ids(&mut db,"SELECT t.id,parent.name FROM t JOIN parent ON t.pid=parent.id ORDER BY t.id LIMIT 2 OFFSET 2",&[]),vec![3,4]);
 for q in ["EXPLAIN ANALYZE SELECT DISTINCT n FROM t ORDER BY n LIMIT 1 OFFSET 1","EXPLAIN ANALYZE SELECT pid,COUNT(*) FROM t GROUP BY pid LIMIT 1 OFFSET 1","EXPLAIN ANALYZE SELECT t.id,parent.name FROM t JOIN parent ON t.pid=parent.id LIMIT 1 OFFSET 1"]{
  let r=rows(&mut db,q,&[]);assert_eq!(r.len(),1);assert!(matches!(r[0][0],Value::Text(_)));assert_eq!(r[0][1],Value::Unsigned(1));assert!(matches!(r[0][2],Value::Unsigned(_)));
 }
 assert_eq!(db.check().unwrap(),(2,9));
}
