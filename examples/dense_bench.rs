use atomdb::{Db,dense::DenseDb,Result};
use std::{path::PathBuf,time::Instant};
fn value(k:u64)->[u8;8]{(k.rotate_left(17)^0xa7d3_619e_9e32_706b).to_le_bytes()}
fn main()->Result<()> {
    let mut a=std::env::args().skip(1);
    let n:u64=a.next().expect("record count").parse().expect("integer count");
    assert!(n>0);
    let dir=PathBuf::from(a.next().expect("scratch directory"));let mode=a.next().unwrap_or("dense".into());
    let t=tempfile::tempdir_in(dir)?;let path=t.path().join("data.atomdb");
    let rows=||(0..n).map(|k|Ok((k,value(k))));
    let password=b"ephemeral synthetic benchmark only";
    let start=Instant::now();
    let mut dense=None;let mut raw=None;
    if mode=="dense"{dense=Some(DenseDb::build_encrypted(&path,65536,8,password,None,rows())?);}
    else{let mut db=Db::create_encrypted(&path,65536,password,None)?;let mut tx=db.transaction()?;tx.bulk_load_sorted(rows())?;tx.commit()?;raw=Some(db);}
    let load=start.elapsed().as_secs_f64();
    let bytes=if let Some(db)=&dense{db.stats()?.physical_file_bytes}else{raw.as_ref().unwrap().stats()?.physical_file_bytes};
    drop(dense);drop(raw);
    let open=Instant::now();
    let mut dense=None;let mut raw=None;
    if mode=="dense"{dense=Some(DenseDb::open_encrypted(&path,password,None)?);}else{raw=Some(Db::open_encrypted(&path,password,None)?);}
    let open=open.elapsed().as_secs_f64();
    let mut seq=0;let start=Instant::now();
    let verify=|k,v:&[u8]|{assert_eq!(k,seq);assert_eq!(v,value(k));seq+=1;Ok(())};
    let checked=if let Some(db)=&mut dense{db.verify_each(verify)?}else{raw.as_mut().unwrap().verify_each(verify)?};
    assert_eq!(checked,n);assert_eq!(seq,n);let verify_s=start.elapsed().as_secs_f64();
    let mut timings=Vec::with_capacity(10000);let mut rng=0x2147b9d0c4d48e3fu64;
    for _ in 0..10000{rng^=rng<<13;rng^=rng>>7;rng^=rng<<17;let k=rng%n;let t=Instant::now();
        let row=if let Some(db)=&mut dense{db.get(k)?}else{raw.as_mut().unwrap().get(k)?};
        timings.push(t.elapsed().as_nanos());assert_eq!(row.unwrap(),value(k));}
    timings.sort_unstable();
    println!("mode={mode} records={n} width=8 page_size=65536 encryption=on durable_commit=on load_s={load:.6} records_per_s={:.0} bytes={bytes} open_s={open:.6} verify_s={verify_s:.6} exact_verified={checked} p50_us={:.3} p95_us={:.3} p99_us={:.3} max_us={:.3}",n as f64/load,timings[4999] as f64/1000.,timings[9499] as f64/1000.,timings[9899] as f64/1000.,timings[9999] as f64/1000.);
    drop(dense);drop(raw);t.close()?;Ok(())
}
