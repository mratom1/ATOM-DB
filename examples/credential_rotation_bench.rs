use atomdb::Db;
use blake2::{Blake2b512,Digest};
use std::{fs::File,io::{Read,Seek,SeekFrom},path::Path,time::Instant};
fn ciphertext_tail_digest(p:&Path)->[u8;64]{
    let mut f=File::open(p).unwrap();f.seek(SeekFrom::Start(4096)).unwrap();
    let mut h=Blake2b512::new();let mut buf=vec![0;1024*1024];
    loop{let n=f.read(&mut buf).unwrap();if n==0{break;}h.update(&buf[..n]);}
    h.finalize().into()
}
fn main(){
    let n:u64=std::env::args().nth(1).expect("records").parse().unwrap();
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("rotatable.atomdb");
    let old=b"fixture old";let new=b"fixture new";let key=[42u8;32];
    let mut db=Db::create_encrypted_rotatable(&p,4096,old,None).unwrap();
    let mut tx=db.transaction().unwrap();
    tx.bulk_load_sorted((0..n).map(|k|{let mut v=[0u8;64];v[..8].copy_from_slice(&k.to_le_bytes());Ok((k,v))})).unwrap();tx.commit().unwrap();
    let before=db.stats().unwrap();drop(db);
    let digest=ciphertext_tail_digest(&p);
    let mut db=Db::open_encrypted(&p,old,None).unwrap();let t=Instant::now();
    let status=db.rotate_credentials(new,Some(&key)).unwrap();
    let rotate_s=t.elapsed().as_secs_f64();let after=db.stats().unwrap();drop(db);
    assert_eq!(before.generation,after.generation);assert_eq!(before.physical_file_bytes,after.physical_file_bytes);
    assert_eq!(ciphertext_tail_digest(&p),digest);
    assert!(Db::open_encrypted(&p,old,None).is_err());
    let t=Instant::now();let mut db=Db::open_encrypted(&p,new,Some(&key)).unwrap();let reopen_s=t.elapsed().as_secs_f64();
    let t=Instant::now();let mut seen=0;
    db.verify_each(|k,v|{assert_eq!(k,seen);assert_eq!(&v[..8],&k.to_le_bytes());assert_eq!(v.len(),64);assert!(v[8..].iter().all(|x|*x==0));seen+=1;Ok(())}).unwrap();
    let exact_s=t.elapsed().as_secs_f64();assert_eq!(seen,n);
    println!("records={n} physical={} credential_generation={} redundant={} data_generation={} rewrap_s={rotate_s:.6} new_open_s={reopen_s:.6} verified={seen} exact_scan_s={exact_s:.6} post_envelope_ciphertext_identical=true",after.physical_file_bytes,status.generation,status.redundant,after.generation);
}
