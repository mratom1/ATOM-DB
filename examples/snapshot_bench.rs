use atomdb::{Db,snapshot::SharedDb};
use std::{sync::mpsc,thread,time::Instant};
fn main(){
    let n:u64=std::env::args().nth(1).expect("records").parse().unwrap();
    assert!(n>=2000);
    let d=tempfile::tempdir().unwrap();let p=d.path().join("snapshot.atomdb");
    let mut db=Db::create_encrypted(&p,4096,b"fixture only",None).unwrap();
    let mut tx=db.transaction().unwrap();
    tx.bulk_load_sorted((0..n).map(|k|{let mut v=[0u8;64];v[..8].copy_from_slice(&k.to_le_bytes());Ok((k,v))})).unwrap();
    tx.commit().unwrap();let owner=SharedDb::new(db).unwrap();
    let before=owner.stats().unwrap();let old=owner.snapshot().unwrap();
    let (ready_tx,ready_rx)=mpsc::channel();let (done_tx,done_rx)=mpsc::channel();
    let writer=owner.clone();
    let w=thread::spawn(move||{
        ready_rx.recv().unwrap();let t=Instant::now();
        writer.write(|tx|{
            for k in 0..1000{tx.put(k,&[8;64])?;}
            for k in 1000..2000{tx.delete(k)?;}
            tx.put(n,&[9;64])?;Ok(())
        }).unwrap();
        let elapsed=t.elapsed().as_secs_f64();done_tx.send(elapsed).unwrap();
    });
    let t=Instant::now();
    let mut seen=0;let mut write_s=0.;
    old.scan(0,u64::MAX,|k,v|{
        if seen==0{ready_tx.send(()).unwrap();write_s=done_rx.recv().unwrap();}
        assert_eq!(k,seen);assert_eq!(v.len(),64);assert_eq!(&v[..8],&k.to_le_bytes());
        assert!(v[8..].iter().all(|b|*b==0));seen+=1;Ok(true)
    }).unwrap();
    let scan_s=t.elapsed().as_secs_f64();w.join().unwrap();assert_eq!(seen,n);
    let current=owner.snapshot().unwrap();assert_eq!(current.record_count(),n-999);
    let t=Instant::now();let mut verified=0;
    current.scan(0,u64::MAX,|k,v|{
        if k<1000{assert_eq!(v,[8;64]);}
        else if k==n{assert_eq!(v,[9;64]);}
        else{assert!(k>=2000);assert_eq!(&v[..8],&k.to_le_bytes());assert!(v[8..].iter().all(|b|*b==0));}
        verified+=1;Ok(true)
    }).unwrap();
    let current_s=t.elapsed().as_secs_f64();assert_eq!(verified,n-999);
    assert_eq!(owner.check().unwrap(),n-999);let after=owner.stats().unwrap();
    println!("initial={n} old_generation={} new_generation={} old_exact={seen} new_exact={verified} writer_commit_s={write_s:.6} old_scan_with_writer_s={scan_s:.6} new_scan_s={current_s:.6} physical_before={} physical_after={} snapshot_batch_rows=256 snapshot_batch_value_limit=16777216",old.generation(),current.generation(),before.physical_file_bytes,after.physical_file_bytes);
}
