//! Durable exact mixed-write workload: initial 1M raw records, then 10,000
//! distinct updates/deletes/inserts; 1000 triplets per commit. No user data.
use atomdb::{Db, Result, packed_raw::CompactRawDb};
use std::{collections::BTreeMap, time::Instant};
const N:u64=1_000_000;
const OPS:u64=10_000;
const STRIDE:u64=104729;
fn value(k:u64,marker:u8)->[u8;64]{
    let mut v=[marker;64];v[..8].copy_from_slice(&k.to_le_bytes());v
}
fn main()->Result<()>{
    let mut args=std::env::args().skip(1);
    let dir=args.next().expect("temp directory");
    let mode=args.next().expect("raw|packed|compressed|compressed-enc");
    let option=args.next();
    let compact_after=option.as_deref()==Some("compact");
    let reuse=option.as_deref()==Some("reuse");
    let temp=tempfile::tempdir_in(dir)?;let p=temp.path().join("mixed.atomdb");
    let pw=b"benchmark only";
    let compressed=mode=="compressed"||mode=="compressed-enc";
    let encrypted=mode=="compressed-enc";
    let packed=mode=="packed"||compressed;
    let mut raw=None;let mut compact=None;
    match mode.as_str(){
        "raw"=>raw=Some(Db::create(&p,4096)?),
        "packed"=>compact=Some(CompactRawDb::create(&p,4096)?),
        "compressed"=>compact=Some(CompactRawDb::create_compressed(&p,4096)?),
        "compressed-enc"=>compact=Some(CompactRawDb::create_compressed_encrypted(&p,4096,pw,None)?),
        _=>panic!("unsupported mode")
    }
    let mut t=if let Some(d)=raw.as_mut(){d.transaction()?}else{compact.as_mut().unwrap().transaction()?};
    t.bulk_load_sorted((0..N).map(|k|Ok((k,value(k,0)))))?;t.commit()?;
    let before=std::fs::metadata(&p)?.len();
    if reuse{compact.as_mut().expect("reuse requires packed or compressed mode").enable_page_reuse(Default::default())?;}
    let mut mutations=BTreeMap::new();let mut samples=Vec::new();
    let start=Instant::now();
    for base in (0..OPS).step_by(1000){
        let mark=Instant::now();
        let mut t=if let Some(d)=raw.as_mut(){d.transaction()?}else{compact.as_mut().unwrap().transaction()?};
        for i in base..base+1000{
            let u=(i*2*STRIDE)%N;let d=((i*2+1)*STRIDE)%N;
            assert!(mutations.insert(u,true).is_none());assert!(mutations.insert(d,false).is_none());
            t.put(u,&value(u,1))?;assert!(t.delete(d)?);t.put(N+i,&value(N+i,2))?;
        }
        t.commit()?;samples.push(mark.elapsed().as_secs_f64()*1000.);
    }
    let elapsed=start.elapsed().as_secs_f64();let after=std::fs::metadata(&p)?.len();
    if reuse{let stats=compact.as_ref().unwrap().reuse_stats();println!("mode={mode} live_reuse_allocations={} free_pool={} refreshes={} promoted_after_commit={} bitmap_limited={}",stats.reused_allocations,stats.available,stats.refreshes,stats.promoted_after_commit,stats.bitmap_limited);assert!(stats.reused_allocations>0);}
    drop(raw);drop(compact);
    let mut i=0u64;
    let mut verify=|k:u64,v:&[u8]|{
        while mutations.get(&i)==Some(&false){i+=1;}
        assert_eq!(k,i);let marker=if k>=N {2}else if mutations.get(&k)==Some(&true){1}else{0};
        assert_eq!(v,value(k,marker));i+=1;Ok(())
    };
    let start=Instant::now();
    let count=if !packed{Db::open(&p)?.verify_each(&mut verify)?}
         else if encrypted{CompactRawDb::open_compressed_encrypted(&p,pw,None)?.verify_each(&mut verify)?}
         else if compressed{CompactRawDb::open_compressed(&p)?.verify_each(&mut verify)?}
         else {CompactRawDb::open(&p)?.verify_each(&mut verify)?};
    assert_eq!(count,N);assert_eq!(i,N+OPS);
    samples.sort_by(f64::total_cmp);
    println!("mode={mode} initial_records={N} exact_verified={count} operations={} before_bytes={before} after_bytes={after} growth_bytes={} mutation_s={elapsed:.6} batch_p50_ms={:.3} batch_p95_ms={:.3} exact_verify_s={:.6}",OPS*3,after-before,samples[4],samples[9],start.elapsed().as_secs_f64());

    if compact_after {
        assert!(packed,"compact option requires packed/compressed mode");
        let q=temp.path().join("compacted.atomdb");
        let mut source=if encrypted{CompactRawDb::open_compressed_encrypted(&p,pw,None)?}
            else if compressed{CompactRawDb::open_compressed(&p)?}else{CompactRawDb::open(&p)?};
        let start=Instant::now();
        let report=source.compact_copy(&q,encrypted.then_some((&pw[..],None)))?;
        let compact_s=start.elapsed().as_secs_f64();
        assert_eq!(report.records,N);assert_eq!(report.source_bytes,after);
        drop(source);
        assert_eq!(std::fs::metadata(&p)?.len(),after);
        i=0;
        let mut verify=|k:u64,v:&[u8]|{
            while mutations.get(&i)==Some(&false){i+=1;}
            assert_eq!(k,i);let marker=if k>=N{2}else if mutations.get(&k)==Some(&true){1}else{0};
            assert_eq!(v,value(k,marker));i+=1;Ok(())
        };
        let mut reopened=if encrypted{CompactRawDb::open_compressed_encrypted(&q,pw,None)?}
            else if compressed{CompactRawDb::open_compressed(&q)?}else{CompactRawDb::open(&q)?};
        let checked=reopened.verify_each(&mut verify)?;
        assert_eq!(checked,N);assert_eq!(i,N+OPS);
        println!("mode={mode} compact_s={compact_s:.6} source_bytes={} compacted_bytes={} reclaimed_bytes={} exact_verified={checked}",report.source_bytes,report.destination_bytes,report.source_bytes.saturating_sub(report.destination_bytes));
    }
    Ok(())
}
