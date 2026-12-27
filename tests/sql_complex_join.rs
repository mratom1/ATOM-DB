use atomdb::{relational::{RelDb,Value},sql::{self,Event}};
fn rows(db:&mut RelDb,s:&str,p:&[Value])->Vec<Vec<Value>>{
 let mut out=vec![];sql::execute_prepared(db,s,p,|e|{if let Event::Row(r)=e{out.push(r)}Ok(())}).unwrap();out
}
#[test]
fn aliases_three_tables_indexed_non_primary_and_order(){
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create_encrypted(d.path().join("join.atomdb"),4096,b"fixture",None).unwrap();
 sql::execute_script(&mut db,"CREATE TABLE media(id UNSIGNED PRIMARY KEY,title TEXT); CREATE TABLE mapping(id UNSIGNED PRIMARY KEY,media_id UNSIGNED,genre_id INTEGER); CREATE TABLE genres(id UNSIGNED PRIMARY KEY,name TEXT); INSERT INTO media VALUES(1,'one'),(2,'two'); INSERT INTO mapping VALUES(1,1,5),(2,1,4),(3,2,4),(4,1,NULL),(5,1,-1),(6,1,99); INSERT INTO genres VALUES(4,'a'),(5,'z'); CREATE INDEX ix_mapping ON mapping(media_id)",|_|Ok(())).unwrap();
 let q="SELECT m.id,m.title,g.name FROM media m JOIN mapping mg ON m.id=mg.media_id JOIN genres g ON mg.genre_id=g.id WHERE m.id=? ORDER BY g.name";
 assert_eq!(rows(&mut db,q,&[Value::Unsigned(1)]),vec![vec![Value::Unsigned(1),Value::Text("one".into()),Value::Text("a".into())],vec![Value::Unsigned(1),Value::Text("one".into()),Value::Text("z".into())]]);
 assert_eq!(rows(&mut db,q,&[Value::Unsigned(2)]).len(),1);
 assert!(rows(&mut db,q,&[Value::Unsigned(0)]).is_empty());
 assert_eq!(rows(&mut db,"SELECT m.id,g.name FROM media AS m INNER JOIN mapping AS mg ON mg.media_id=m.id INNER JOIN genres AS g ON g.id=mg.genre_id WHERE m.id=1 ORDER BY g.name DESC LIMIT 1",&[]),vec![vec![Value::Unsigned(1),Value::Text("z".into())]]);
 for bad in ["SELECT z.id FROM media m JOIN mapping mg ON m.id=mg.media_id","SELECT m.id FROM media m JOIN mapping m ON m.id=m.media_id","SELECT m.id FROM media m JOIN mapping mg ON m.title=mg.media_id"]{assert!(sql::execute_script(&mut db,bad,|_|Ok(())).is_err(),"{bad}");}
}
