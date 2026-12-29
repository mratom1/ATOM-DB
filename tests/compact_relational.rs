use atomdb::{relational::{RelDb,Value},sql,compact,backup};
fn seed(d:&mut RelDb){
 sql::execute_script(d,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n INTEGER,word TEXT, data BLOB); CREATE INDEX i ON t(n); CREATE INDEX w ON t(word)",|_|Ok(())).unwrap();
 for (id,n) in [(1,0),(2,513),(3,2000),(4,40000)]{
   sql::execute_local_atomic_batch(d,"INSERT INTO t VALUES(?,?,?,?)",&[Value::Unsigned(id),Value::Integer(id as i64),Value::Text("မြန်မာ".into()),Value::Blob(vec![(id as u8);n])],|_|Ok(())).unwrap();
 }
 assert_eq!(d.check().unwrap(),(1,4));
}
#[test]
fn legacy_compatibility_exact_copy_and_password_archive(){
 let dir=tempfile::tempdir().unwrap();let old=dir.path().join("old");let new=dir.path().join("new");let archive=dir.path().join("archive");let restored=dir.path().join("restored");
 let mut d=RelDb::create_encrypted(&old,4096,b"x",None).unwrap();seed(&mut d);
 let anchor=d.capture_rollback_anchor().unwrap();
 compact::compact_relational_copy(&mut d,&new,Some((b"y",None))).unwrap();
 assert_eq!(d.capture_rollback_anchor().unwrap(),anchor);drop(d);
 assert!(RelDb::open_encrypted(&new,b"y",None).is_err());
 let mut d=RelDb::open_compact_encrypted(&new,b"y",None).unwrap();assert_eq!(d.stats().unwrap().format_version,7);
 assert_eq!(d.get("t",4).unwrap().unwrap().values[2],Value::Blob(vec![4;40000]));
 sql::execute_local_atomic_batch(&mut d,"UPDATE t SET n=7 WHERE id=2; DELETE FROM t WHERE id=1; INSERT INTO t VALUES(5,5,'new',X'00')",&[],|_|Ok(())).unwrap();
 assert_eq!(d.check().unwrap(),(1,4));backup::relational(&mut d,&archive,b"archive",None).unwrap();drop(d);
 backup::restore_encrypted(&archive,&restored,b"archive",None,b"z",None).unwrap();let mut d=RelDb::open_compact_encrypted(&restored,b"z",None).unwrap();assert_eq!(d.check().unwrap(),(1,4));
 assert_eq!(d.get("t",2).unwrap().unwrap().values[0],Value::Integer(7));
}
#[cfg(feature="pq-identity")]
#[test]
fn pq_compact_copy_and_no_downgrade(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("pq");let next=d.path().join("copy");
 let owner=atomdb::pq_dek_envelope::OwnerKemKey::generate().unwrap();let other=atomdb::pq_dek_envelope::OwnerKemKey::generate().unwrap();
 let mut db=RelDb::create_pq_only(&p,4096,owner.public_key()).unwrap();seed(&mut db);let a=db.capture_rollback_anchor().unwrap();
 assert!(atomdb::encryption::copy_relational(&mut db,d.path().join("bad"),b"pw",None).is_err());
 let rep=compact::pq_only_compact_relational(&mut db,&next,&other).unwrap();assert_ne!(rep.anchor.identity(),a.identity());assert_eq!(db.capture_rollback_anchor().unwrap(),a);drop(db);
 assert!(RelDb::open_pq_only_anchored(&next,&other,&rep.anchor).is_err());
 let mut db=RelDb::open_compact_pq_only_anchored(&next,&other,&rep.anchor).unwrap();assert_eq!(db.check().unwrap(),(1,4));
 assert!(compact::compact_relational_copy(&mut db,d.path().join("bad2"),Some((b"x",None))).is_err());
 let raw=d.path().join("raw");let mut raw=atomdb::Db::create_pq_only(&raw,4096,owner.public_key()).unwrap();raw.put(4,b"x").unwrap();
 assert!(atomdb::packed_raw::copy_to_compact(&mut raw,d.path().join("bad3"),Some((b"x",None))).is_err());
 assert!(atomdb::encryption::copy_raw(&mut raw,d.path().join("bad4"),b"x",None).is_err());
}
#[test]
fn compact_page_sizes_exact_private_mutations(){
 for ps in [4096,8192,65536] {
  let dir=tempfile::tempdir().unwrap();let p=dir.path().join("db");
  let mut d=RelDb::create_compact(&p,ps).unwrap();seed(&mut d);
  sql::execute_local_atomic_batch(&mut d,"INSERT INTO t VALUES(9,9,'new',X'01'); UPDATE t SET n=11 WHERE id=9; DELETE FROM t WHERE id=77; UPDATE t SET n=12 WHERE id=9; DELETE FROM t WHERE id=9",&[],|_|Ok(())).unwrap();
  assert_eq!(d.check().unwrap(),(1,4));drop(d);assert!(RelDb::open(&p).is_err());
  let mut d=RelDb::open_compact(&p).unwrap();assert_eq!(d.check().unwrap(),(1,4));assert_eq!(d.get("t",4).unwrap().unwrap().values[2],Value::Blob(vec![4;40000]));
 }
}
