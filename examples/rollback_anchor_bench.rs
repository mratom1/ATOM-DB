use atomdb::Db;
use std::time::Instant;
fn main(){
    let n:u64=std::env::args().nth(1).expect("record count").parse().unwrap();
    let d=tempfile::tempdir().unwrap();let p=d.path().join("bench.atomdb");
    let pw=b"disposable fixture only";
    let mut db=Db::create_encrypted(&p,4096,pw,None).unwrap();
    let t=Instant::now();
    let mut tx=db.transaction().unwrap();
    tx.bulk_load_sorted((0..n).map(|k|{let mut value=[0u8;64];value[..8].copy_from_slice(&k.to_le_bytes());Ok((k,value))})).unwrap();
    tx.commit().unwrap();let insert=t.elapsed().as_secs_f64();
    let t=Instant::now();let a=db.capture_rollback_anchor().unwrap();let capture=t.elapsed().as_secs_f64();
    drop(db);let t=Instant::now();
    let mut db=Db::open_encrypted_anchored(&p,pw,None,&a).unwrap();
    let verify=t.elapsed().as_secs_f64();
    let mut seen=0;
    let t=Instant::now();
    db.verify_each(|k,v|{assert_eq!(k,seen);assert_eq!(v.len(),64);assert_eq!(&v[..8],&k.to_le_bytes());assert!(v[8..].iter().all(|x|*x==0));seen+=1;Ok(())}).unwrap();
    let exact=t.elapsed().as_secs_f64();assert_eq!(seen,n);
    println!("records={n} generation={} physical_committed={} insert_s={insert:.6} capture_check_hash_s={capture:.6} anchored_open_hash_check_s={verify:.6} exact_rows={seen} exact_scan_s={exact:.6}",a.generation(),a.physical_bytes());
}
