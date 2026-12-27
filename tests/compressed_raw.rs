use atomdb::{Db,Result,packed_raw::CompactRawDb};
use std::collections::BTreeMap;
fn data(i:u64)->Vec<u8>{ match i%5{
    0=>vec![42;512],
    1=>b"ATOM DB complete native data ".repeat(16),
    2=>(0..64).map(|j|((i*17+j*113)%251)as u8).collect(),
    3=>vec![99;4000],
    _=>vec![],
}}
#[test]
fn lossless_encrypted_mixed_records_and_crud()->Result<()>{
    let d=tempfile::tempdir()?;let p=d.path().join("compressed.atomdb");let pw=b"synthetic test";
    let mut db=CompactRawDb::create_compressed_encrypted(&p,4096,pw,None)?;
    let mut expected:BTreeMap<u64,Vec<u8>>=(0..3000u64).map(|i|(i*17,data(i))).collect();
    let mut t=db.transaction()?;t.bulk_load_sorted(expected.iter().map(|(&k,v)|Ok((k,v))))?;t.commit()?;
    for (k,v) in &expected{assert_eq!(db.get(*k)?.as_deref(),Some(v.as_slice()));}
    let mut t=db.transaction()?;t.put(13,b"inserted")?;t.delete(0)?;t.put(17,&vec![23;511])?;t.commit()?;
    expected.insert(13,b"inserted".to_vec());expected.remove(&0);expected.insert(17,vec![23;511]);
    let mut t=db.transaction()?;t.put(55,b"abort")?;drop(t);assert_eq!(db.get(55)?,None);
    drop(db);assert!(Db::open_encrypted(&p,pw,None).is_err());assert!(CompactRawDb::open_encrypted(&p,pw,None).is_err());
    let mut db=CompactRawDb::open_compressed_encrypted(&p,pw,None)?;
    assert_eq!(db.verify_each(|k,v|{assert_eq!(v,expected.get(&k).unwrap());Ok(())})?,expected.len() as u64);
    Ok(())
}
#[test]
fn compressed_copy_and_plain_size()->Result<()>{
    let d=tempfile::tempdir()?;let p=d.path().join("raw.atomdb");let target=d.path().join("compressed.atomdb");
    let mut src=Db::create(&p,4096)?;let mut tx=src.transaction()?;
    tx.bulk_load_sorted((0..100000u64).map(|k|{let mut v=[0;64];v[..8].copy_from_slice(&k.to_le_bytes());Ok((k,v))}))?;tx.commit()?;
    drop(src);let before=std::fs::read(&p)?;let mut src=Db::open(&p)?;let r=atomdb::packed_raw::copy_to_compressed(&mut src,&target,None)?;
    assert_eq!(r.records,100000);assert!(r.destination_bytes<r.source_bytes/3);
    assert!(atomdb::packed_raw::copy_to_compressed(&mut src,&target,None).is_err());drop(src);assert_eq!(std::fs::read(&p)?,before);
    let mut db=CompactRawDb::open_compressed(&target)?;
    assert_eq!(db.verify_each(|k,v|{let mut expected=[0;64];expected[..8].copy_from_slice(&k.to_le_bytes());assert_eq!(v,expected);Ok(())})?,100000);
    Ok(())
}
