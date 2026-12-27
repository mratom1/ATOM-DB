use atomdb::{Db, dense::DenseDb};
use std::io::{Read,Seek,SeekFrom,Write};
#[test]
fn dense_encrypted_roundtrip_and_modes() {
    let dir=tempfile::tempdir().unwrap();
    let p=dir.path().join("dense.atomdb");
    let count=100_003u64;let start=u64::MAX-count+1;
    let mut db=DenseDb::build_encrypted(&p,4096,8,b"dense test",Some(&[4;32]),(start..=u64::MAX).map(|k|Ok((k,k.to_le_bytes())))).unwrap();
    assert_eq!(db.stats().unwrap().record_count,count);
    assert_eq!(db.stats().unwrap().format_version,4);
    assert_eq!(db.get(start-1).unwrap(),None);
    for k in [start,start+100,start+65535,u64::MAX]{assert_eq!(db.get(k).unwrap().unwrap(),k.to_le_bytes());}
    let mut keys=vec![];
    db.scan(start+500,start+505,|k,v|{assert_eq!(v,k.to_le_bytes());keys.push(k);Ok(true)}).unwrap();
    assert_eq!(keys,(start+500..=start+505).collect::<Vec<_>>());
    drop(db);
    assert!(Db::open_encrypted(&p,b"dense test",Some(&[4;32])).is_err());
    assert!(DenseDb::open_encrypted(&p,b"wrong",Some(&[4;32])).is_err());
    let mut db=DenseDb::open_encrypted(&p,b"dense test",Some(&[4;32])).unwrap();
    let mut n=0;
    assert_eq!(db.verify_each(|k,v|{assert_eq!(k,start+n);assert_eq!(v,k.to_le_bytes());n+=1;Ok(())}).unwrap(),count);
    drop(db);
    let mut f=std::fs::OpenOptions::new().read(true).write(true).open(&p).unwrap();
    // Tamper in first encrypted data page body, not the header.
    f.seek(SeekFrom::Start(4096+8192+123)).unwrap();
    let mut b=[0u8];f.read_exact(&mut b).unwrap();b[0]^=1;
    f.seek(SeekFrom::Current(-1)).unwrap();f.write_all(&b).unwrap();f.sync_all().unwrap();drop(f);
    if let Ok(mut db)=DenseDb::open_encrypted(&p,b"dense test",Some(&[4;32])){assert!(db.check().is_err());}
}
#[test]
fn dense_rejects_invalid_rows_and_preserves_existing() {
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("dense.atomdb");
    assert!(DenseDb::build_encrypted(&p,4096,0,b"test",None,std::iter::empty::<atomdb::Result<(u64,[u8;8])>>()).is_err());
    assert!(!p.exists());
    assert!(DenseDb::build_encrypted(&p,4096,8,b"test",None,[Ok((1,[0;8])),Ok((3,[0;8]))]).is_err());
    let mut db=DenseDb::open_encrypted(&p,b"test",None).unwrap();assert_eq!(db.check().unwrap(),0);drop(db);
    let before=std::fs::read(&p).unwrap();
    assert!(DenseDb::build_encrypted(&p,4096,8,b"test",None,[Ok((1,[0;8]))]).is_err());
    assert_eq!(before,std::fs::read(&p).unwrap());
}
