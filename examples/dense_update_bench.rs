use atomdb::{dense::DenseDb,Result};
use std::{path::PathBuf,time::Instant,collections::BTreeSet};
fn value(k:u64)->[u8;8]{(k.rotate_left(17)^0xa7d3_619e_9e32_706b).to_le_bytes()}
fn changed(k:u64)->[u8;8]{(u64::from_le_bytes(value(k))^0xffff_ffff_ffff_ffff).to_le_bytes()}
fn main()->Result<()>{
    let mut args=std::env::args().skip(1);let n:u64=args.next().unwrap().parse().unwrap();let dir=PathBuf::from(args.next().unwrap());let updates:u64=args.next().unwrap_or("1000".into()).parse().unwrap();
    assert!(n>=updates&&updates>0&&updates<=100_000);
    let temp=tempfile::tempdir_in(dir)?;let path=temp.path().join("dense.atomdb");let pw=b"synthetic dense update benchmark";
    let start=Instant::now();let mut db=DenseDb::build_encrypted(&path,65536,8,pw,None,(0..n).map(|k|Ok((k,value(k)))))?;
    let build=start.elapsed().as_secs_f64();let before=db.stats()?;
    // Deterministic distinct 1000 keys spread across the entire dataset.
    let edited:BTreeSet<u64>=(0..updates).map(|i|((i as u128*n as u128)/updates as u128)as u64).collect();
    let start=Instant::now();let wrote=db.overwrite_many(edited.iter().map(|&k|Ok((k,changed(k)))))?;
    assert_eq!(wrote,updates);let update_s=start.elapsed().as_secs_f64();
    let after=db.stats()?;assert_eq!(after.record_count,n);drop(db);
    let mut db=DenseDb::open_encrypted(&path,pw,None)?;let t=Instant::now();let mut i=0;
    // Avoid a log(n) search per row in the billion-record exact replay.
    let mut keys=edited.iter().copied().peekable();
    let checked=db.verify_each(|k,v|{assert_eq!(k,i);let is_changed=keys.peek()==Some(&k);if is_changed{keys.next();}assert_eq!(v,if is_changed{changed(k)}else{value(k)});i+=1;Ok(())})?;
    assert_eq!(checked,n);assert_eq!(i,n);assert_eq!(keys.next(),None);
    println!("dense_overwrite records={n} updated={wrote} build_s={build:.6} update_s={update_s:.6} before_bytes={} after_bytes={} delta_bytes={} exact_verified={checked} verify_s={:.6} encryption=on durable_commit=on",before.physical_file_bytes,after.physical_file_bytes,after.physical_file_bytes-before.physical_file_bytes,t.elapsed().as_secs_f64());
    drop(db);temp.close()?;Ok(())
}
