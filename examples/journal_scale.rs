//! Durable encrypted journal benchmark, actual local filesystem. Synthetic
//! 64-byte rows. Uses a disposable new file; validates every byte after reopen.
use atomdb::{Db,Error,Result,journal::{JournalDb,sidecar_path}};
use std::time::Instant;
fn payload(id:u64,updated:bool)->[u8;64]{
    let mut b=[0;64];b[..8].copy_from_slice(&id.to_le_bytes());b[8]=u8::from(updated);b
}
fn main()->Result<()>{
    let n:u64=std::env::args().nth(1).ok_or(Error::Invalid("records required"))?.parse().map_err(|_|Error::Invalid("record count"))?;
    if n<1000{return Err(Error::Invalid("minimum 1000 records"));}
    let dir=tempfile::tempdir()?;
    let path=dir.path().join("journal-scale.atomdb");
    let mut pw=zeroize::Zeroizing::new([0u8;32]);
    getrandom::getrandom(&mut *pw).map_err(|_|Error::Invalid("secure RNG unavailable"))?;
    let start=Instant::now();let mut db=JournalDb::create(&path,4096,&*pw,None)?;
    let create=start.elapsed().as_secs_f64();
    let start=Instant::now();
    db.write(|tx|{let count=tx.bulk_load_sorted((0..n).map(|k|Ok((k,payload(k,false)))))?;assert_eq!(count,n);Ok(())})?;
    let insert=start.elapsed().as_secs_f64();
    let step=n/1000;
    let start=Instant::now();
    db.write(|tx|{for i in 0..1000{let k=i*step;tx.put(k,&payload(k,true))?;}Ok(())})?;
    let update=start.elapsed().as_secs_f64();
    let stats=db.stats()?;drop(db);assert!(!sidecar_path(&path)?.exists());
    let start=Instant::now();let mut db=Db::open_encrypted(&path,&*pw,None)?;
    let open=start.elapsed().as_secs_f64();
    let mut samples=Vec::with_capacity(10_000);
    let mut rng=0x49a7_ef99_1823_6accu64;
    let is_update=|k|k%step==0 && k/step<1000;
    for _ in 0..10_000{
        rng^=rng<<13;rng^=rng>>7;rng^=rng<<17;let k=rng%n;
        let t=Instant::now();let v=db.get(k)?.ok_or(Error::Corrupt("missing row"))?;
        samples.push(t.elapsed().as_nanos());assert_eq!(v,payload(k,is_update(k)));
    }
    samples.sort_unstable();let p=|q:usize|samples[(samples.len()*q).div_ceil(100)-1] as f64/1000.;
    let start=Instant::now();let mut expected=0;
    let count=db.verify_each(|k,v|{if k!=expected||v!=payload(k,is_update(k)){return Err(Error::Corrupt("exact row mismatch"));}expected+=1;Ok(())})?;
    assert_eq!(count,n);let verify=start.elapsed().as_secs_f64();
    println!("records={n} count_verified={count} record_bytes=64 encryption=true journal=true commits=2 update_count=1000 create_s={create:.6} sorted_bulk_commit_s={insert:.6} update_commit_s={update:.6} reopen_s={open:.6} physical_bytes={} lookup_p50_us={:.3} lookup_p95_us={:.3} lookup_p99_us={:.3} lookup_max_us={:.3} verify_all_s={verify:.6}",stats.physical_file_bytes,p(50),p(95),p(99),p(100));
    Ok(())
}
