use atomdb::{packed_raw::CompactRawDb,Result};
use std::collections::BTreeMap;

#[test]
fn same_format_copy_preserves_plain_and_encrypted_originals() -> Result<()> {
    let dir=tempfile::tempdir()?;
    let old=b"old test password";let new=b"new test password";let key=[37;32];
    for compressed in [false,true] {
      for encrypted in [false,true] {
        let p=dir.path().join(format!("source-{compressed}-{encrypted}.atomdb"));
        let q=dir.path().join(format!("copy-{compressed}-{encrypted}.atomdb"));
        let mut db=match(compressed,encrypted){
          (false,false)=>CompactRawDb::create(&p,4096)?,
          (false,true)=>CompactRawDb::create_encrypted(&p,4096,old,Some(&key))?,
          (true,false)=>CompactRawDb::create_compressed(&p,4096)?,
          (true,true)=>CompactRawDb::create_compressed_encrypted(&p,4096,old,Some(&key))?,
        };
        let mut expected=BTreeMap::new();
        let mut tx=db.transaction()?;
        for i in 0..3000u64 {let v=vec![i as u8; if i%17==0 {4097}else{64}];tx.put(i,&v)?;expected.insert(i,v);}
        tx.commit()?;
        for round in 0..4u8{
            let mut tx=db.transaction()?;
            for i in 0..3000u64 {
                if round==3&&i%2==0 {assert!(tx.delete(i)?);expected.remove(&i);}
                else {let v=vec![round;64];tx.put(i,&v)?;expected.insert(i,v);}
            }
            tx.commit()?;
        }
        let mut tx=db.transaction()?;tx.put(u64::MAX,b"maximum")?;tx.commit()?;expected.insert(u64::MAX,b"maximum".to_vec());
        drop(db);let before=std::fs::read(&p)?;
        let mut db=match(compressed,encrypted){
          (false,false)=>CompactRawDb::open(&p)?,
          (false,true)=>CompactRawDb::open_encrypted(&p,old,Some(&key))?,
          (true,false)=>CompactRawDb::open_compressed(&p)?,
          (true,true)=>CompactRawDb::open_compressed_encrypted(&p,old,Some(&key))?,
        };
        let src_stats=db.stats()?;
        let cred=encrypted.then_some((&new[..],Some(&key)));
        assert!(db.compact_copy(&p,cred).is_err());
        assert!(db.compact_copy(&q,if encrypted{None}else{Some((&new[..],Some(&key)))}).is_err());
        let r=db.compact_copy(&q,cred)?;
        assert_eq!(r.records,expected.len() as u64);
        assert!(r.destination_bytes<r.source_bytes/2);
        assert!(db.compact_copy(&q,cred).is_err());
        let mut target=match(compressed,encrypted){
            (false,false)=>CompactRawDb::open(&q)?,
            (false,true)=>{assert!(CompactRawDb::open_encrypted(&q,old,Some(&key)).is_err());CompactRawDb::open_encrypted(&q,new,Some(&key))?},
            (true,false)=>CompactRawDb::open_compressed(&q)?,
            (true,true)=>{assert!(CompactRawDb::open_compressed_encrypted(&q,old,Some(&key)).is_err());CompactRawDb::open_compressed_encrypted(&q,new,Some(&key))?},
        };
        let dst_stats=target.stats()?;
        assert_eq!(src_stats.format_version,dst_stats.format_version);
        assert_eq!(src_stats.encrypted,dst_stats.encrypted);
        assert_eq!(target.verify_each(|k,v|{assert_eq!(expected.get(&k).unwrap(),v);Ok(())})?,expected.len() as u64);
        let mut tx=target.transaction()?;tx.put(0,b"new only")?;tx.commit()?;
        assert_eq!(db.get(0)?,None);drop(db);
        assert_eq!(std::fs::read(&p)?,before);
      }
    }
    Ok(())
}
