use atomdb::{relational::{RelDb,Value,Type,Column,Schema,Row,parse_uuid,format_uuid},sql::{self,Event},backup,compact,recovery,snapshot::SharedRelDb};
const NIL:&str="00000000-0000-0000-0000-000000000000";
const MID:&str="12345678-9abc-def0-1234-56789abcdef0";
const MAX:&str="ffffffff-ffff-ffff-ffff-ffffffffffff";
fn v(s:&str)->Value{Value::Uuid(parse_uuid(s).unwrap())}
fn run(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
fn bad(db:&mut RelDb,s:&str){let g=db.stats().unwrap().generation;assert!(sql::execute_script(db,s,|_|Ok(())).is_err(),"{s}");assert_eq!(db.stats().unwrap().generation,g);}
fn rows(db:&mut RelDb,s:&str)->Vec<Vec<Value>>{let mut out=vec![];sql::execute_prepared(db,s,&[],|e|{if let Event::Row(v)=e{out.push(v);}Ok(())}).unwrap();out}
#[test]
fn uuid_canonical_validation_and_typed_sql(){
 assert_eq!(parse_uuid(NIL).unwrap(),[0;16]);assert_eq!(parse_uuid(MAX).unwrap(),[255;16]);assert_eq!(format_uuid(&parse_uuid(&MID.to_uppercase()).unwrap()),MID);
 for s in ["","123456789abcdef0123456789abcdef0","12345678-9abc-def0-1234-56789abcdefg","12345678+9abc-def0-1234-56789abcdef0"," 12345678-9abc-def0-1234-56789abcdef0","12345678-9abc-def0-1234-56789abcdeあ","{12345678-9abc-def0-1234-56789abcdef0}"]{assert!(parse_uuid(s).is_err(),"{s}");}
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create_encrypted(d.path().join("uuid.atomdb"),4096,b"fixture",None).unwrap();
 run(&mut db,&format!("CREATE TABLE t(id UNSIGNED PRIMARY KEY, uid UUID DEFAULT '{NIL}', n UNSIGNED NOT NULL); INSERT INTO t(id,n) VALUES(1,1); INSERT INTO t VALUES(2,'{MID}',2),(3,'{MAX}',3),(4,NULL,4),(5,'{MID}',5); CREATE UNIQUE INDEX ix ON t(uid,n); CREATE UNIQUE INDEX cover ON t(n) INCLUDE(uid); CREATE INDEX part ON t(n) WHERE uid='{MID}';"));
 assert_eq!(rows(&mut db,&format!("SELECT id FROM t WHERE uid='{MID}' AND n=2")),vec![vec![Value::Unsigned(2)]]);
 assert_eq!(rows(&mut db,"SELECT uid FROM t WHERE n=2"),vec![vec![v(MID)]]);
 assert_eq!(rows(&mut db,"SELECT DISTINCT uid FROM t ORDER BY uid"),vec![vec![Value::Null],vec![v(NIL)],vec![v(MID)],vec![v(MAX)]]);
 assert_eq!(rows(&mut db,"SELECT MIN(uid),MAX(uid) FROM t"),vec![vec![v(NIL),v(MAX)]]);
 assert_eq!(rows(&mut db,"SELECT uid,COUNT(*) FROM t GROUP BY uid ORDER BY uid ASC"),vec![vec![Value::Null,Value::Unsigned(1)],vec![v(NIL),Value::Unsigned(1)],vec![v(MID),Value::Unsigned(2)],vec![v(MAX),Value::Unsigned(1)]]);
 assert_eq!(rows(&mut db,"SELECT id FROM t WHERE uid IS NULL"),vec![vec![Value::Unsigned(4)]]);
 let mut out=vec![];sql::execute_prepared(&mut db,"SELECT id FROM t WHERE uid=?",&[v(MID)],|e|{if let Event::Row(v)=e{out.push(v);}Ok(())}).unwrap();assert_eq!(out,vec![vec![Value::Unsigned(2)],vec![Value::Unsigned(5)]]);
 for wrong in [Value::Blob(vec![0;16]),Value::Text(MID.into())]{assert!(sql::execute_prepared(&mut db,"SELECT uid FROM t WHERE uid=?",&[wrong],|_|Ok(())).is_err());}
 for q in ["CREATE UNIQUE INDEX solo ON t(uid)","SELECT SUM(uid) FROM t","SELECT AVG(uid) FROM t","SELECT uid FROM t WHERE uid LIKE 'a%'","SELECT uid FROM t WHERE uid MATCH 'a'","SELECT uid FROM t WHERE uid>'00000000-0000-0000-0000-000000000000'","INSERT INTO t VALUES(6,'not UUID',9)"]{bad(&mut db,q);}
 run(&mut db,"CREATE INDEX solo ON t(uid);");
 assert_eq!(rows(&mut db,&format!("EXPLAIN SELECT id FROM t WHERE uid='{MID}'")),vec![vec![Value::Text("UUID HASH B+ EQUALITY LOOKUP solo".into())]]);
 assert_eq!(rows(&mut db,&format!("SELECT id FROM t WHERE uid='{MID}'")),vec![vec![Value::Unsigned(2)],vec![Value::Unsigned(5)]]);
 run(&mut db,"CREATE TABLE unique_uuid(id UNSIGNED PRIMARY KEY,u UUID); CREATE UNIQUE INDEX unique_u ON unique_uuid(u);");
 run(&mut db,&format!("INSERT INTO unique_uuid VALUES(1,'{MID}'),(2,NULL),(3,NULL);"));
 bad(&mut db,&format!("INSERT INTO unique_uuid VALUES(4,'{MID}');"));
 assert_eq!(db.lookup_unique("unique_uuid","u",&v(MID)).unwrap().unwrap().id,1);
 run(&mut db,&format!("ALTER TABLE t ADD COLUMN checked UUID DEFAULT '{MAX}' CHECK(checked='{MAX}');"));
 assert_eq!(rows(&mut db,"SELECT checked FROM t WHERE id=1"),vec![vec![v(MAX)]]);
 bad(&mut db,&format!("UPDATE t SET checked='{MID}' WHERE id=1"));assert_eq!(db.check().unwrap(),(2,8));
}
#[test]
fn uuid_encrypted_spill_and_lifecycle_exact_bytes(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("source.atomdb");let mut db=RelDb::create_encrypted(&p,4096,b"source",None).unwrap();let mut tx=db.transaction().unwrap();
 tx.create_table("t",Schema{columns:vec![Column{name:"uid".into(),data_type:Type::Uuid,nullable:false}]}).unwrap();
 let n=60_000u64;
 tx.bulk_insert_sorted("t",(0..n).map(|id|{let bytes=((n-1-id) as u128).to_be_bytes();Ok(Row{id,values:vec![Value::Uuid(bytes)]})})).unwrap();tx.commit().unwrap();
 let mut seen=0u64;sql::execute_script(&mut db,"SELECT uid FROM t ORDER BY uid",|e|{if let Event::Row(v)=e{assert_eq!(v,vec![Value::Uuid((seen as u128).to_be_bytes())]);seen+=1;}Ok(())}).unwrap();assert_eq!(seen,n);
 let g=db.stats().unwrap().generation;run(&mut db,&format!("UPDATE t SET uid='{MAX}' WHERE id=0"));
 let cp=d.path().join("packed.atomdb");let a=d.path().join("archive.enc");let r=d.path().join("restore.atomdb");let prev=d.path().join("prev.atomdb");
 compact::encrypted_relational(&mut db,&cp,b"packed",None).unwrap();backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restore",None).unwrap();
 for(path,pw)in[(&cp,b"packed".as_slice()),(&r,b"restore".as_slice())]{let mut c=RelDb::open_encrypted(path,pw,None).unwrap();assert_eq!(c.get("t",0).unwrap().unwrap().values,vec![v(MAX)]);assert_eq!(c.check().unwrap(),(1,n));}
 drop(db);recovery::relational(&p,&prev,g,b"source",None,b"prev",None).unwrap();let db=RelDb::open_encrypted(&prev,b"prev",None).unwrap();let shared=SharedRelDb::new(db).unwrap();let old=shared.snapshot().unwrap();assert_eq!(old.get("t",0).unwrap().unwrap().values,vec![Value::Uuid(((n-1) as u128).to_be_bytes())]);assert_eq!(shared.check().unwrap(),(1,n));
}
