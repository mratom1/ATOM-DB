//! Real encrypted native primary-key range concurrency benchmark.
//! Every worker observes the complete disjoint interval in the captured
//! generation; eight competing attempts per wave, no retries. Both modes
//! verify all values and integrity after close/reopen.
use atomdb::{Db,Error,Result,snapshot::{SharedDb,PointLimits,PointCommit,RangeLimits}};
use std::{path::Path,sync::{Arc,Barrier},thread,time::Instant,collections::BTreeSet};
const WORKERS:u64=8;const WAVES:u64=100;const WIDTH:u64=32;const CHANGES:u64=16;
const PW:&[u8]=b"disposable range benchmark password";
fn value(key:u64,changed:bool)->[u8;64]{let mut v=[0;64];v[..8].copy_from_slice(&key.to_le_bytes());v[8]=u8::from(changed);v}
fn run(path:&Path,records:u64,range_mode:bool)->Result<()>{
    let mut db=Db::create_encrypted(path,4096,PW,None)?;
    let start=Instant::now();let mut t=db.transaction()?;
    t.bulk_load_sorted((0..records).map(|k|Ok((k,value(k,false)))))?;t.commit()?;let bulk=start.elapsed().as_secs_f64();
    let db=SharedDb::new(db)?;let ready=Arc::new(Barrier::new((WORKERS+1)as usize));let finish=Arc::new(Barrier::new((WORKERS+1)as usize));
    let start=Instant::now();let mut threads=vec![];
    for worker in 0..WORKERS{
        let db=db.clone();let ready=ready.clone();let finish=finish.clone();
        threads.push(thread::spawn(move||->Result<Vec<u64>>{
            let mut accepted=vec![];let mut failure=None;
            for wave in 0..WAVES{
                if failure.is_some(){ready.wait();finish.wait();continue;}
                let lo=(wave*WORKERS+worker)*WIDTH;let hi=lo+WIDTH-1;
                let out:Result<bool>=if range_mode{
                    let prepared=(||{
                        let p=PointLimits{max_points:64,max_operations:64,max_write_bytes:8192};
                        let r=RangeLimits{max_ranges:1,max_rows:64,max_read_bytes:8192};
                        let mut t=db.begin_ranges(p,r)?;
                        let rows=t.read_range(lo,hi)?;
                        if rows.len()!=WIDTH as usize||rows.iter().enumerate().any(|(i,(k,v))|*k!=lo+i as u64||v!=&value(*k,false)){
                            return Err(Error::Corrupt("range benchmark snapshot mismatch"));
                        }
                        for k in lo..lo+CHANGES{t.put(k,&value(k,true))?;}
                        Ok(t)
                    })();
                    ready.wait();
                    prepared.and_then(|t|Ok(matches!(t.commit()?,PointCommit::Committed{..})))
                }else{
                    let prepared=(||{
                        let t=db.snapshot()?;let mut count=0;
                        t.scan(lo,hi,|k,v|{
                            if k!=lo+count||v!=value(k,false){return Err(Error::Corrupt("whole-generation benchmark snapshot mismatch"));}
                            count+=1;Ok(true)
                        })?;
                        if count!=WIDTH{return Err(Error::Corrupt("whole-generation benchmark row count"));}
                        Ok(t)
                    })();
                    ready.wait();
                    prepared.and_then(|t|Ok(t.commit_if_current(|tx|{for k in lo..lo+CHANGES{tx.put(k,&value(k,true))?;}Ok(())})?.is_some()))
                };
                match out{Ok(true)=>accepted.push(lo),Ok(false)=>(),Err(e)=>failure=Some(e)}
                finish.wait();
            }
            if let Some(e)=failure{Err(e)}else{Ok(accepted)}
        }));
    }
    for _ in 0..WAVES{ready.wait();finish.wait();}
    let elapsed=start.elapsed().as_secs_f64();let mut accepted=BTreeSet::new();
    for t in threads{for lo in t.join().map_err(|_|Error::Corrupt("range worker panic"))??{accepted.insert(lo);}}
    let stats=db.stats()?;drop(db);let start=Instant::now();let mut db=Db::open_encrypted(path,PW,None)?;let mut seen=0;
    for result in db.cursor()?{
        let(k,b)=result?;let changed=k%WIDTH<CHANGES&&accepted.contains(&(k/WIDTH*WIDTH));
        if k!=seen||b!=value(k,changed){return Err(Error::Corrupt("range benchmark exact value mismatch"));}
        seen+=1;
    }
    if seen!=records||db.check()?!=records{return Err(Error::Corrupt("range benchmark exact record count mismatch"));}
    let successes=accepted.len()as u64;let attempts=WORKERS*WAVES;
    if successes!=if range_mode{attempts}else{WAVES}{return Err(Error::Corrupt("unexpected conflict count"));}
    println!("{{\"mode\":\"{}\",\"records\":{records},\"workers\":{WORKERS},\"waves\":{WAVES},\"range_rows\":{WIDTH},\"attempts\":{attempts},\"committed\":{successes},\"conflicts\":{},\"changed_rows\":{},\"bulk_s\":{bulk:.6},\"update_stage_s\":{elapsed:.6},\"exact_reopen_check_s\":{:.6},\"physical_bytes\":{},\"exact\":true}}",if range_mode{"exact-range"}else{"whole-generation"},attempts-successes,successes*CHANGES,start.elapsed().as_secs_f64(),stats.physical_file_bytes);
    Ok(())
}
fn main()->Result<()>{
    let mut args=std::env::args().skip(1);let records=args.next().map(|v|v.parse::<u64>()).transpose().map_err(|_|Error::Invalid("invalid record count"))?.unwrap_or(100_000);
    if !(WORKERS*WAVES*WIDTH..=10_000_000).contains(&records){return Err(Error::Invalid("record count outside fixture range"));}
    let dir=if let Some(path)=args.next(){tempfile::tempdir_in(path)?}else{tempfile::tempdir()?};
    run(&dir.path().join("baseline.atomdb"),records,false)?;
    run(&dir.path().join("ranges.atomdb"),records,true)
}
