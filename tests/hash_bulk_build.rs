use atomdb::{relational::{RelDb,Row,Schema,Type,Column,Value},sql::{self,Event}};
use std::fs;
fn schema()->Schema{Schema{columns:vec![Column{name:"word".into(),data_type:Type::Text,nullable:true},Column{name:"n".into(),data_type:Type::Unsigned,nullable:false}]}}
#[test]
fn sorted_encrypted_bulk_spill_and_large_posting_chunks_exact(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("build.atomdb");let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
    let n=30_000u64;let hot=9000u64;let mut tx=db.transaction().unwrap();tx.create_table("t",schema()).unwrap();
    tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![Value::Text(if id<hot{"မြန်မာ".into()}else{format!("word-{id}")}),Value::Unsigned(if id<hot{7}else{id})]}))).unwrap();tx.commit().unwrap();
    // >4 MiB accounted pairs and one hash group exceeds 1024-row chunks.
    let mut tx=db.transaction().unwrap();tx.create_index("iw","t","word").unwrap();tx.create_composite_index("ic","t",&["word".into(),"n".into()],false).unwrap();tx.commit().unwrap();
    assert_eq!(db.check().unwrap(),(1,n));
    let mut expected_id=0;db.scan_composite_eq("t","ic",&[Value::Text("မြန်မာ".into()),Value::Unsigned(7)],|r|{assert_eq!(r.id,expected_id);expected_id+=1;Ok(true)}).unwrap();assert_eq!(expected_id,hot);
    expected_id=0;db.scan_text_eq("t","word",&Value::Text("မြန်မာ".into()),|r|{assert_eq!(r.id,expected_id);expected_id+=1;Ok(true)}).unwrap();assert_eq!(expected_id,hot);
    sql::execute_script(&mut db,"DELETE FROM t WHERE id=0; UPDATE t SET n=8 WHERE id=1; REINDEX ic; REINDEX iw;",|_|Ok(())).unwrap();
    let mut count=0;sql::execute_script(&mut db,"SELECT COUNT(*) FROM t WHERE word='မြန်မာ' AND n=7",|e|{if let Event::Row(r)=e{assert_eq!(r,[Value::Unsigned(hot-2)]);count+=1;}Ok(())}).unwrap();assert_eq!(count,1);
    assert_eq!(db.check().unwrap(),(1,n-1));
    drop(db);let mut db=RelDb::open_encrypted(&p,b"fixture",None).unwrap();assert_eq!(db.check().unwrap(),(1,n-1));
}
#[test]
fn failed_sorted_unique_creation_preserves_committed_prefix_generation_and_rows(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("failed.atomdb");let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
    let n=25_000u64;let mut tx=db.transaction().unwrap();tx.create_table("t",schema()).unwrap();
    tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![Value::Text(if id>=n-2{"duplicate".into()}else{format!("key-{id}")}),Value::Unsigned(if id>=n-2{7}else{id})]}))).unwrap();tx.commit().unwrap();
    let generation=db.stats().unwrap().generation;drop(db);let before=fs::read(&p).unwrap();
    let mut db=RelDb::open_encrypted(&p,b"fixture",None).unwrap();
    assert!(sql::execute_script(&mut db,"CREATE UNIQUE INDEX ic ON t(word,n)",|_|Ok(())).is_err());
    assert_eq!(db.stats().unwrap().generation,generation);assert!(db.table("t").unwrap().indexes.is_empty());assert_eq!(db.check().unwrap(),(1,n));
    drop(db);let after=fs::read(&p).unwrap();
    // COW may leave unpublished append-only tail pages after a failed write.
    // Every byte of the prior committed physical image must be identical.
    assert!(after.len()>=before.len());assert_eq!(&after[..before.len()],&before);
    let mut db=RelDb::open_encrypted(&p,b"fixture",None).unwrap();
    assert_eq!(db.stats().unwrap().generation,generation);assert!(db.table("t").unwrap().indexes.is_empty());
    let mut checked=0;db.scan("t",0,u64::MAX,|r|{
        let id=r.id;assert_eq!(id,checked);assert_eq!(r.values,vec![Value::Text(if id>=n-2{"duplicate".into()}else{format!("key-{id}")}),Value::Unsigned(if id>=n-2{7}else{id})]);checked+=1;Ok(true)
    }).unwrap();assert_eq!(checked,n);
}
