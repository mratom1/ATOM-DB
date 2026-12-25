use atomdb::{Db, compact, relational::{RelDb, Column, Row, Schema, Type, Value}};
use std::{collections::BTreeMap, fs};
const OLD:&[u8]=b"old disposable credential";
const NEW:&[u8]=b"new disposable credential";
const OLD_KEY:[u8;32]=[21;32];
const NEW_KEY:[u8;32]=[31;32];
const SECRET:&[u8]=b"private-record-marker-never-written-as-plaintext";
#[test]
fn raw_churn_compacts_and_rekeys_without_source_change(){
    let dir=tempfile::tempdir().unwrap();
    let src=dir.path().join("src.atomdb");
    let dest=dir.path().join("compacted.atomdb");
    let mut expect=BTreeMap::new();
    let mut db=Db::create_encrypted(&src,4096,OLD,Some(&OLD_KEY)).unwrap();
    let mut tx=db.transaction().unwrap();
    for i in 0..800u64 {
        let mut data=SECRET.to_vec();data.extend_from_slice(&i.to_le_bytes());
        if i%17==0{data.resize(7000,3);}
        tx.put(i,&data).unwrap();expect.insert(i,data);
    }
    tx.commit().unwrap();
    for round in 0..4{
        let mut tx=db.transaction().unwrap();
        for i in 0..600u64{
            if i%7==0{tx.delete(i).unwrap();expect.remove(&i);}
            else{
                let mut data=SECRET.to_vec();data.extend_from_slice(&[round;8]);
                if i%19==0{data.resize(8192,round);}
                tx.put(i,&data).unwrap();expect.insert(i,data);
            }
        }
        tx.commit().unwrap();
    }
    drop(db);
    let before=fs::read(&src).unwrap();
    let mut db=Db::open_encrypted(&src,OLD,Some(&OLD_KEY)).unwrap();
    let report=compact::encrypted_raw(&mut db,&dest,NEW,Some(&NEW_KEY)).unwrap();
    assert_eq!(report.records,expect.len() as u64);
    assert_eq!(report.tables,0);
    assert!(report.destination_physical_bytes<report.source_physical_bytes);
    assert!(compact::encrypted_raw(&mut db,&src,NEW,None).is_err());
    assert!(compact::encrypted_raw(&mut db,&dest,NEW,None).is_err());
    drop(db);
    assert_eq!(fs::read(&src).unwrap(),before);
    let after=fs::read(&dest).unwrap();
    assert_eq!(after.len() as u64,report.destination_physical_bytes);
    assert_eq!(&after[..8],b"ATOMENC1");
    assert_ne!(&before[16..48],&after[16..48]); // fresh salt and identity
    assert!(!after.windows(SECRET.len()).any(|x|x==SECRET));
    assert!(Db::open(&dest).is_err());
    assert!(Db::open_encrypted(&dest,OLD,Some(&OLD_KEY)).is_err());
    assert!(Db::open_encrypted(&dest,NEW,None).is_err());
    let mut new=Db::open_encrypted(&dest,NEW,Some(&NEW_KEY)).unwrap();
    assert_eq!(new.cursor().unwrap().map(Result::unwrap).collect::<BTreeMap<_,_>>(),expect);
    assert_eq!(new.check().unwrap(),expect.len() as u64);
    // Repeated destination attempt could not mutate result.
    drop(new);
    assert_eq!(fs::read(&dest).unwrap(),after);
}
fn schema()->Schema{
    Schema{columns:vec![
        Column{name:"integer_value".into(),data_type:Type::Integer,nullable:false},
        Column{name:"unsigned_value".into(),data_type:Type::Unsigned,nullable:false},
        Column{name:"real_value".into(),data_type:Type::Real,nullable:false},
        Column{name:"flag".into(),data_type:Type::Boolean,nullable:false},
        Column{name:"word".into(),data_type:Type::Text,nullable:true},
        Column{name:"payload".into(),data_type:Type::Blob,nullable:true},
    ]}
}
fn row(id:u64,round:u8)->Row{
    Row{id,values:vec![
        Value::Integer(i64::MIN+id as i64),Value::Unsigned(u64::MAX-id),Value::Real(if id==0{-0.0}else{id as f64/7.}),
        Value::Boolean(id%2==0),
        if id%3==0{Value::Null}else{Value::Text(format!("မြန်မာ {id} {round}"))},
        if id%5==0{Value::Null}else{Value::Blob(vec![round; if id%4==0{9000}else{13}])},
    ]}
}
#[test]
fn relational_preserves_all_table_ids_schemas_rows_empty_tables_and_types(){
    let dir=tempfile::tempdir().unwrap();
    let src=dir.path().join("rel.atomdb");
    let dest=dir.path().join("packed.atomdb");
    let mut db=RelDb::create_encrypted(&src,8192,OLD,Some(&OLD_KEY)).unwrap();
    let mut tx=db.transaction().unwrap();
    let a=tx.create_table("FIRST",schema()).unwrap();
    let b=tx.create_table("second",schema()).unwrap();
    let c=tx.create_table("empty",schema()).unwrap();
    tx.bulk_insert_sorted("first",(0..120).map(|i|Ok(row(i,1)))).unwrap();
    tx.bulk_insert_sorted("second",(0..85).map(|i|Ok(row(i,2)))).unwrap();
    tx.commit().unwrap();
    let mut tx=db.transaction().unwrap();
    for i in 0..70 {
        if i%3==0{tx.delete("first",i).unwrap();}
        else{tx.update("first",row(i,3)).unwrap();}
    }
    for i in 0..50{tx.update("second",row(i,4)).unwrap();}
    tx.commit().unwrap();
    let expected=db.check().unwrap();
    let mut tables=Vec::new();db.list_tables(|t|{tables.push((t.id,t.name.clone(),t.schema.clone(),t.rows));Ok(true)}).unwrap();
    let mut expected_data=BTreeMap::new();
    for (_,name,_,_) in &tables {
        let mut rows=Vec::new();
        db.scan(name,0,u64::MAX,|r|{rows.push(r);Ok(true)}).unwrap();
        expected_data.insert(name.clone(),rows);
    }
    drop(db);
    let original=fs::read(&src).unwrap();
    let mut db=RelDb::open_encrypted(&src,OLD,Some(&OLD_KEY)).unwrap();
    let rep=compact::encrypted_relational(&mut db,&dest,NEW,Some(&NEW_KEY)).unwrap();
    assert_eq!((rep.tables,rep.records),expected);
    assert!(rep.destination_physical_bytes<rep.source_physical_bytes);
    assert!(compact::encrypted_relational(&mut db,&dest,NEW,None).is_err());
    drop(db);
    assert_eq!(fs::read(&src).unwrap(),original);
    assert_eq!(&fs::read(&dest).unwrap()[..8],b"ATOMENC1");
    let mut out=RelDb::open_encrypted(&dest,NEW,Some(&NEW_KEY)).unwrap();
    assert_eq!(out.check().unwrap(),expected);
    assert_eq!(out.table("first").unwrap().id,a);
    assert_eq!(out.table("second").unwrap().id,b);
    assert_eq!(out.table("empty").unwrap().id,c);
    for (id,name,sch,n) in tables {
        let t=out.table(&name).unwrap();
        assert_eq!((t.id,t.schema,t.rows),(id,sch,n));
        let mut rows=Vec::new();
        out.scan(&name,0,u64::MAX,|r|{rows.push(r);Ok(true)}).unwrap();
        assert_eq!(rows,expected_data[&name]);
        if name!="empty" && rows.first().is_some_and(|r|r.id==0){
            assert!(matches!(rows[0].values[2],Value::Real(x) if x.is_sign_negative()));
        }
    }
}
#[test]
fn empty_sources_existing_destination_and_plaintext_guard(){
    let dir=tempfile::tempdir().unwrap();
    let src=dir.path().join("empty.atomdb");
    let dest=dir.path().join("out.atomdb");
    let mut db=Db::create_encrypted(&src,65536,OLD,None).unwrap();
    let occupied=dir.path().join("existing.atomdb");fs::write(&occupied,b"preserve me").unwrap();
    assert!(compact::encrypted_raw(&mut db,&occupied,NEW,None).is_err());
    assert_eq!(fs::read(&occupied).unwrap(),b"preserve me");
    let report=compact::encrypted_raw(&mut db,&dest,NEW,None).unwrap();
    assert_eq!(report.records,0);
    assert_eq!(Db::open_encrypted(&dest,NEW,None).unwrap().check().unwrap(),0);
    let e=dir.path().join("empty-rel.atomdb");
    let r=dir.path().join("out-rel.atomdb");
    let mut db=RelDb::create_encrypted(&e,16384,OLD,None).unwrap();
    let report=compact::encrypted_relational(&mut db,&r,NEW,None).unwrap();
    assert_eq!((report.tables,report.records),(0,0));
    assert_eq!(RelDb::open_encrypted(&r,NEW,None).unwrap().check().unwrap(),(0,0));
    let p=dir.path().join("plain.atomdb");
    let target=dir.path().join("no.atomdb");
    let mut plain=Db::create(&p,4096).unwrap();
    assert!(compact::encrypted_raw(&mut plain,&target,NEW,None).is_err());
    assert!(!target.exists());
}
#[test]
fn corrupt_reachable_blob_refuses_output_and_leaves_no_stage(){
    let dir=tempfile::tempdir().unwrap();
    let src=dir.path().join("src.atomdb");
    let dest=dir.path().join("out.atomdb");
    let mut db=Db::create_encrypted(&src,4096,OLD,None).unwrap();
    db.put(1,&vec![11;10000]).unwrap();
    drop(db);
    // First physical data page is a reachable overflow page; root is a later page.
    let mut bytes=fs::read(&src).unwrap();bytes[12368+24+100]^=1;fs::write(&src,&bytes).unwrap();
    let mut db=Db::open_encrypted(&src,OLD,None).unwrap();
    assert!(compact::encrypted_raw(&mut db,&dest,NEW,None).is_err());
    assert!(!dest.exists());
    drop(db);
    assert_eq!(fs::read(&src).unwrap(),bytes);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(),1);
}
