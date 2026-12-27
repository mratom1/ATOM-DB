use atomdb::{packed_raw::CompactRawDb,Db,Error,Result};
use std::collections::BTreeMap;
#[test]
fn variable_records_large_gaps_overflow_crud_and_rollback()->Result<()>{
    let t=tempfile::tempdir()?;let path=t.path().join("packed.atomdb");
    let mut db=CompactRawDb::create(&path,4096)?;
    let mut expected=BTreeMap::new();
    {
        let mut tx=db.transaction()?;
        for i in 0..2000u64{
            let key=i*3124123123;
            let v=vec![(i%251) as u8;if i%31==0{6000}else{(i%513) as usize}];
            tx.put(key,&v)?;expected.insert(key,v);
        }
        tx.put(u64::MAX,b"max")?;expected.insert(u64::MAX,b"max".to_vec());
        tx.commit()?;
    }
    let mut tx=db.transaction()?;
    for i in 0..1000u64{let key=i*3124123123; if i%2==0{tx.delete(key)?;expected.remove(&key);}else{tx.put(key,b"edited")?;expected.insert(key,b"edited".to_vec());}}
    tx.commit()?;
    let mut tx=db.transaction()?;tx.put(123,b"rollback")?;drop(tx);
    assert_eq!(db.get(123)?,None);drop(db);
    assert!(Db::open(&path).is_err());
    let mut db=CompactRawDb::open(&path)?;
    assert_eq!(db.verify_each(|k,v|{assert_eq!(expected.get(&k).unwrap(),v);assert_eq!(v,expected[&k]);Ok(())})?,expected.len() as u64);
    for (k,v) in expected {assert_eq!(db.get(k)?,Some(v));}Ok(())
}
#[test]
fn encrypted_bulk_and_mode_isolation()->Result<()>{
    let t=tempfile::tempdir()?;let path=t.path().join("encrypted.atomdb");
    let password=b"synthetic test credential";let key=[13;32];
    let mut db=CompactRawDb::create_encrypted(&path,4096,password,Some(&key))?;
    db.configure_buffers(4096*2,4096*2)?;
    let mut tx=db.transaction()?;tx.bulk_load_sorted((0..10000u64).map(|i|Ok((i*2,i.to_le_bytes()))))?;tx.commit()?;
    assert_eq!(db.get(10)?,Some(5u64.to_le_bytes().to_vec()));
    let mut tx=db.transaction()?;tx.put(3,b"new")?;tx.delete(10)?;tx.commit()?;
    drop(db);assert!(Db::open_encrypted(&path,password,Some(&key)).is_err());
    assert!(CompactRawDb::open_encrypted(&path,password,None).is_err());
    let mut db=CompactRawDb::open_encrypted(&path,password,Some(&key))?;
    assert_eq!(db.get(3)?,Some(b"new".to_vec()));assert_eq!(db.get(10)?,None);
    assert_eq!(db.check()?,10000);Ok(())
}
#[test]
fn sparse_and_zero_length_bulk_boundaries()->Result<()>{
    let t=tempfile::tempdir()?;let path=t.path().join("packed.atomdb");let mut db=CompactRawDb::create(&path,65536)?;
    let mut tx=db.transaction()?;tx.bulk_load_sorted((0..30000u64).map(|i|Ok((i*100000000000u64,[]))))?;tx.commit()?;
    let mut tx=db.transaction()?;tx.put(u64::MAX,b"x")?;tx.put(1,b"x")?;tx.commit()?;
    assert_eq!(db.get(1)?,Some(b"x".to_vec()));assert_eq!(db.check()?,30002);
    let mut tx=db.transaction()?;let r=tx.bulk_load_sorted([Ok((0,b"x"))]);assert!(matches!(r,Err(Error::Invalid(_))));drop(tx);Ok(())
}
#[test]
fn verified_non_destructive_copy()->Result<()>{
    let t=tempfile::tempdir()?;let source=t.path().join("legacy.atomdb");let target=t.path().join("packed.atomdb");
    let pw=b"legacy encrypted synthetic";
    let mut db=Db::create_encrypted(&source,4096,pw,None)?;
    let mut tx=db.transaction()?;tx.bulk_load_sorted((0..20000u64).map(|i|Ok((i,vec![i as u8;64]))))?;tx.commit()?;
    drop(db);let before=std::fs::read(&source)?;let mut db=Db::open_encrypted(&source,pw,None)?;
    assert!(atomdb::packed_raw::copy_to_compact(&mut db,&target,None).is_err());
    let r=atomdb::packed_raw::copy_to_compact(&mut db,&target,Some((pw,None)))?;
    assert_eq!(r.records,20000);assert!(r.destination_bytes<r.source_bytes);
    assert!(atomdb::packed_raw::copy_to_compact(&mut db,&target,Some((pw,None))).is_err());drop(db);assert_eq!(std::fs::read(&source)?,before);
    let mut packed=CompactRawDb::open_encrypted(&target,pw,None)?;
    assert_eq!(packed.verify_each(|k,v|{assert_eq!(v,vec![k as u8;64]);Ok(())})?,20000);
    Ok(())
}
