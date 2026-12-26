//! Reproducible same-hardware COW point transaction comparison; no fake retries.
//! At each barrier all workers capture same generation, then attempt disjoint
//! updates. Whole-generation mode rejects valid disjoint writes; point mode
//! accepts them. Both count failures and verify data after close/reopen.
use atomdb::{Db,Result,Error,snapshot::{SharedDb,PointLimits,PointCommit}};
use std::{path::Path, sync::{Arc,Barrier},thread,time::Instant};
const WORKERS:u64=8;
const WAVES:u64=100;
const BATCH:u64=16;
fn run(path:&Path,records:u64,point:bool)->Result<()>{
    let mut db=Db::create_encrypted(path,4096,b"disposable benchmark secret",None)?;
    let t=Instant::now();let mut bulk=db.transaction()?;
    bulk.bulk_load_sorted((0..records).map(|k|{
        let mut value=[0u8;64];value[..8].copy_from_slice(&k.to_le_bytes());Ok((k,value))
    }))?;bulk.commit()?;let insert=t.elapsed().as_secs_f64();
    let db=SharedDb::new(db)?;
    let ready=Arc::new(Barrier::new((WORKERS+1) as usize));let complete=Arc::new(Barrier::new((WORKERS+1) as usize));let mut ts=vec![];
    let t=Instant::now();
    for worker in 0..WORKERS {
        let s=db.clone();let ready=ready.clone();let complete=complete.clone();
        ts.push(thread::spawn(move||->Result<Vec<u64>>{
            let mut accepted=vec![];
            for wave in 0..WAVES{
                let first=(wave*WORKERS+worker)*BATCH;
                let change=|k:u64|{let mut v=[0u8;64];v[..8].copy_from_slice(&k.to_le_bytes());v[8]=1;v};
                let success=if point{
                    let mut tx=s.begin_points(PointLimits::default())?;
                    for i in 0..BATCH{let k=first+i;let old=tx.get(k)?.ok_or(Error::Corrupt("missing record"))?;if old[8]!=0{return Err(Error::Corrupt("unexpected original value"));}tx.put(k,&change(k))?;}
                    ready.wait();matches!(tx.commit()?,PointCommit::Committed{..})
                }else{
                    let tx=s.snapshot()?;
                    for i in 0..BATCH{let k=first+i;let old=tx.get(k)?.ok_or(Error::Corrupt("missing record"))?;if old[8]!=0{return Err(Error::Corrupt("unexpected original value"));}}
                    ready.wait();tx.commit_if_current(|t|{for i in 0..BATCH{let k=first+i;t.put(k,&change(k))?;}Ok(())})?.is_some()
                };
                if success{accepted.push(first);}
                complete.wait();
            }
            Ok(accepted)
        }));
    }
    for _ in 0..WAVES{ready.wait();complete.wait();}
    let elapsed=t.elapsed().as_secs_f64();
    let mut accepted=std::collections::BTreeSet::new();
    for t in ts{for k in t.join().map_err(|_|Error::Corrupt("worker failed"))??{accepted.insert(k);}}
    let stats=db.stats()?;drop(db);let mut reopened=Db::open_encrypted(path,b"disposable benchmark secret",None)?;
    let verify=Instant::now();let mut seen=0u64;
    reopened.scan(0,u64::MAX,|k,b|{
        if k!=seen||b.len()!=64||b[..8]!=k.to_le_bytes()||b[8]!=u8::from(accepted.contains(&(k/BATCH*BATCH)))||b[9..].iter().any(|v|*v!=0){
            return Err(Error::Corrupt("point benchmark exact verify mismatch"));
        }seen+=1;Ok(true)
    })?;
    if seen!=records||reopened.check()?!=records{return Err(Error::Corrupt("point benchmark count"));}
    let good=accepted.len() as u64;let attempts=WAVES*WORKERS;
    if good!=if point{attempts}else{WAVES}{return Err(Error::Corrupt("unexpected conflict count"));}
    println!("mode={} records={records} workers={WORKERS} waves={WAVES} batch={BATCH} attempts={attempts} committed={good} conflicts={} updated_rows={} insert_s={insert:.6} elapsed_s={elapsed:.6} verify_s={:.6} physical_bytes={}",if point{"points"}else{"whole-generation"},attempts-good,good*BATCH,verify.elapsed().as_secs_f64(),stats.physical_file_bytes);
    Ok(())
}
fn main()->Result<()>{
    let dir=tempfile::tempdir()?;let records=std::env::args().nth(1).map(|v|v.parse::<u64>()).transpose().map_err(|_|Error::Invalid("records"))?.unwrap_or(100_000);
    if !(WORKERS*WAVES*BATCH..=10_000_000).contains(&records){return Err(Error::Invalid("records outside benchmark range"));}
    run(&dir.path().join("baseline.atomdb"),records,false)?;
    run(&dir.path().join("points.atomdb"),records,true)
}
