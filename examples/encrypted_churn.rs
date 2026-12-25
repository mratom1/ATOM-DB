//! Reproduce offline encrypted compaction on churned synthetic fixed-size records.
//! All credentials generated randomly in memory; all files disposable.
use atomdb::{Db, Error, Result};
use std::time::Instant;
fn main()->Result<()>{
    let n=std::env::args().nth(1).and_then(|x|x.parse::<u64>().ok()).unwrap_or(100_000);
    if n==0 || n%2!=0{return Err(Error::Invalid("positive even record count required"));}
    let dir=tempfile::tempdir()?;
    let src=dir.path().join("churn.atomdb");
    let dest=dir.path().join("compacted.atomdb");
    let mut old=zeroize::Zeroizing::new([0u8;32]);
    let mut new=zeroize::Zeroizing::new([0u8;32]);
    getrandom::getrandom(&mut *old).map_err(|_|Error::Invalid("secure RNG unavailable"))?;
    getrandom::getrandom(&mut *new).map_err(|_|Error::Invalid("secure RNG unavailable"))?;
    let mut db=Db::create_encrypted(&src,4096,&*old,None)?;
    let start=Instant::now();
    for round in 0..5u8{
        for first in (0..n).step_by(1000){
            let mut tx=db.transaction()?;
            for key in first..first.saturating_add(1000).min(n){
                if round==4 && key%2==0{tx.delete(key)?;}
                else{
                    let mut v=[round;64];v[..8].copy_from_slice(&key.to_le_bytes());tx.put(key,&v)?;
                }
            }
            tx.commit()?;
        }
    }
    let churn=start.elapsed().as_secs_f64();
    let start=Instant::now();
    let report=atomdb::compact::encrypted_raw(&mut db,&dest,&*new,None)?;
    let compact=start.elapsed().as_secs_f64();
    let start=Instant::now();
    let mut out=Db::open_encrypted(&dest,&*new,None)?;
    let mut key=1u64;
    let checked=out.verify_each(|k,v|{
        if k!=key||v.len()!=64||v[..8]!=k.to_le_bytes()||v[8..].iter().any(|&x|x!=4){
            return Err(Error::Corrupt("encrypted churn value mismatch"));
        }
        key=key.checked_add(2).ok_or(Error::Corrupt("key overflow"))?;
        Ok(())
    })?;
    if checked!=n/2{return Err(Error::Corrupt("encrypted churn count mismatch"));}
    let verify=start.elapsed().as_secs_f64();
    let shrink=(1.-report.destination_physical_bytes as f64/report.source_physical_bytes as f64)*100.;
    println!("inserted_keys={n} rounds=5 records_live={checked} value_bytes=64 page_size=4096 batch=1000 churn_s={churn:.6} compact_s={compact:.6} reopen_and_verify_s={verify:.6} source_physical_bytes={} destination_physical_bytes={} source_logical_bytes={} destination_logical_bytes={} shrink_percent={shrink:.3} verified_records={checked}", report.source_physical_bytes, report.destination_physical_bytes,report.source_logical_bytes,report.destination_logical_bytes);
    Ok(())
}
