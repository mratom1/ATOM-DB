use atomdb::{Db,resource::ResourceProfile,relational::RelDb,dense::{DenseDb,import_fixed_file}};
use std::io::Write;
#[test]
fn profiles_really_bound_cache_and_switch_without_data_changes(){
    let d=tempfile::tempdir().unwrap();
    let path=d.path().join("data.atomdb");
    let mut db=Db::create(&path,4096).unwrap();
    let mut tx=db.transaction().unwrap();tx.bulk_load_sorted((0..100_000u64).map(|k|Ok((k,[7;64])))).unwrap();tx.commit().unwrap();
    let profiles=[ResourceProfile::Mobile,ResourceProfile::Desktop,ResourceProfile::Server,ResourceProfile::HighPerformance,ResourceProfile::EnterpriseCluster];
    for p in profiles{
        p.configure_raw(&mut db).unwrap();
        let l=p.limits();
        for n in 0..5000u64{let k=(n*9781)%100_000;assert_eq!(db.get(k).unwrap().unwrap(),[7;64]);}
        assert!(db.stats().unwrap().cached_pages*4096<=l.read_cache_bytes);
        let flag=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));assert!(p.query_control(Some(flag)).unwrap().check().is_err());
        #[cfg(feature="server")]assert!(p.server_options().max_connections*p.server_options().max_value_bytes<=128*1024*1024);
    }
    assert_eq!(db.check().unwrap(),100_000);
    let mut rel=RelDb::create(d.path().join("r.atomdb"),4096).unwrap();
    ResourceProfile::Mobile.configure_relational(&mut rel).unwrap();
    assert!(ResourceProfile::parse("nonsense").is_err());
}
#[test]
fn fixed_file_import_verified_atomic_and_never_overwrites(){
    let d=tempfile::tempdir().unwrap();let src=d.path().join("data.raw");let dest=d.path().join("dense.atomdb");
    let mut f=std::fs::File::create(&src).unwrap();let n=30_000u64;
    for k in 0..n {f.write_all(&k.to_le_bytes()).unwrap();}
    drop(f);let before=std::fs::read(&src).unwrap();let start=u64::MAX-n+1;
    let stats=import_fixed_file(&src,&dest,4096,8,start,b"fixture password",Some(&[5;32])).unwrap();
    assert_eq!(stats.record_count,n);
    let mut db=DenseDb::open_encrypted(&dest,b"fixture password",Some(&[5;32])).unwrap();
    ResourceProfile::Mobile.configure_dense(&mut db).unwrap();
    for k in [start,start+1,u64::MAX]{assert_eq!(db.get(k).unwrap().unwrap(),(k-start).to_le_bytes());}
    drop(db);
    let old=std::fs::read(&dest).unwrap();
    assert!(import_fixed_file(&src,&dest,4096,8,start,b"fixture password",None).is_err());
    assert_eq!(old,std::fs::read(&dest).unwrap());assert_eq!(before,std::fs::read(&src).unwrap());
    let bad=d.path().join("bad.atomdb");
    assert!(import_fixed_file(&src,&bad,4096,7,0,b"fixture password",None).is_err());
    assert!(!bad.exists());
    assert!(import_fixed_file(&src,&bad,4096,8,u64::MAX,b"fixture password",None).is_err());
    assert!(!bad.exists());
}
