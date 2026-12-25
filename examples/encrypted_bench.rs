//! Synthetic paired benchmark, disposable databases, same durability and data.
use atomdb::{Db, Error, Result};
use std::{path::Path,time::Instant};
fn run(path:&Path, n:u64, encrypted:bool,password:&[u8])->Result<()>{
    let start=Instant::now();
    let mut db=if encrypted{Db::create_encrypted(path,4096,password,None)?}else{Db::create(path,4096)?};
    let create=start.elapsed().as_secs_f64();
    let start=Instant::now();
    let mut tx=db.transaction()?;
    tx.bulk_load_sorted((0..n).map(|i|{
        let mut v=[0u8;64];v[..8].copy_from_slice(&i.to_le_bytes());Ok((i,v))
    }))?;
    tx.commit()?;
    let insert=start.elapsed().as_secs_f64();
    let st=db.stats()?;
    drop(db);
    let start=Instant::now();
    let mut db=if encrypted{Db::open_encrypted(path,password,None)?}else{Db::open(path)?};
    let open=start.elapsed().as_secs_f64();
    let mut samples=Vec::with_capacity(10000);
    let mut seed=0x6f15ab2345c369e7u64;
    for _ in 0..10_000{
        seed^=seed<<13;seed^=seed>>7;seed^=seed<<17;
        let id=seed%n;
        let t=Instant::now();
        let got=db.get(id)?.ok_or(Error::Corrupt("missing benchmark key"))?;
        samples.push(t.elapsed().as_nanos());
        if got.len()!=64||got[..8]!=id.to_le_bytes()||got[8..].iter().any(|&x|x!=0){return Err(Error::Corrupt("benchmark value mismatch"));}
    }
    samples.sort_unstable();
    let pct=|p:usize|samples[(samples.len()*p).div_ceil(100)-1] as f64/1000.;
    let start=Instant::now();
    let mut expected=0;
    let verified=db.verify_each(|id,v|{
        if id!=expected||v.len()!=64||v[..8]!=id.to_le_bytes()||v[8..].iter().any(|&x|x!=0){return Err(Error::Corrupt("benchmark full verification mismatch"));}
        expected+=1;Ok(())
    })?;
    let verify=start.elapsed().as_secs_f64();
    if verified!=n{return Err(Error::Corrupt("benchmark row count mismatch"));}
    println!("encrypted={encrypted} records={n} record_bytes=64 page_size=4096 commit_mode=single_sorted_bulk create_s={create:.6} insert_s={insert:.6} insert_per_s={:.2} open_s={open:.6} logical_bytes={} physical_bytes={} lookup_p50_us={:.3} lookup_p95_us={:.3} lookup_p99_us={:.3} lookup_max_us={:.3} verified_records={verified} verify_s={verify:.6}", n as f64/insert,st.file_bytes,st.physical_file_bytes,pct(50),pct(95),pct(99),pct(100));
    Ok(())
}
fn main()->Result<()>{
    let n=std::env::args().nth(1).and_then(|x|x.parse().ok()).unwrap_or(100_000);
    if n==0{return Err(Error::Invalid("positive record count required"));}
    let dir=tempfile::tempdir()?;
    let mut pw=zeroize::Zeroizing::new([0u8;32]);
    getrandom::getrandom(&mut *pw).map_err(|_| Error::Invalid("secure RNG unavailable"))?;
    run(&dir.path().join("plain.atomdb"),n,false,&*pw)?;
    run(&dir.path().join("encrypted.atomdb"),n,true,&*pw)?;
    Ok(())
}
