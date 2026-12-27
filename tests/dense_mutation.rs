use atomdb::dense::DenseDb;
#[test]
fn dense_atomic_overwrites_and_rollback_after_forced_flush(){
    let d=tempfile::tempdir().unwrap();let path=d.path().join("dense.atomdb");
    let n=100_000;let base=u64::MAX-n+1;
    let mut db=DenseDb::build_encrypted(&path,4096,8,b"fixture only",None,(0..n).map(|k|Ok((base+k,k.to_le_bytes())))).unwrap();
    db.configure_buffers(4096,4096).unwrap(); // force every edit to materialize
    let old=db.stats().unwrap().generation;
    let bad=db.overwrite_many([Ok((base,[9;8])),Ok((base+500,[9;8])),Ok((base-1,[9;8]))]);
    assert!(bad.is_err());assert_eq!(db.stats().unwrap().generation,old);
    assert_eq!(db.get(base).unwrap().unwrap(),0u64.to_le_bytes());
    drop(db);
    let mut db=DenseDb::open_encrypted(&path,b"fixture only",None).unwrap();
    assert_eq!(db.get(base+500).unwrap().unwrap(),500u64.to_le_bytes());
    assert!(db.overwrite_many([Ok((base,[0u8;7]))]).is_err());
    db.configure_buffers(4096,2*4096).unwrap();
    let targets=[base,base+1,base+500,base+32767,u64::MAX];
    assert_eq!(db.overwrite_many(targets.into_iter().map(|k|Ok((k,[7;8])))).unwrap(),5);
    drop(db);
    let mut db=DenseDb::open_encrypted(&path,b"fixture only",None).unwrap();
    let mut count=0;
    assert_eq!(db.verify_each(|k,v|{assert_eq!(k,base+count);if targets.contains(&k){assert_eq!(v,[7;8]);}else{assert_eq!(v,count.to_le_bytes());}count+=1;Ok(())}).unwrap(),n);
    assert_eq!(db.stats().unwrap().record_count,n);
}
