//! Reproducible raw COW archive benchmark. Creates isolated fixture files in
//! a private temp dir under the caller-selected directory (or system temp).
//! Run with cargo run --release --example pitr_bench -- 100000 [temp-parent].
#[cfg(unix)]
fn main()->Result<(),Box<dyn std::error::Error>>{
    use atomdb::{Db,journal::JournalDb,pitr};
    use std::{path::PathBuf,time::{Duration,Instant}};
    const PW:&[u8]=b"benchmark independent native password";
    const OUT:&[u8]=b"benchmark independent recovered password";
    const KEY:&[u8;32]=&[0x9c;32];
    let mut args=std::env::args().skip(1);
    let n=args.next().as_deref().unwrap_or("100000").parse::<u64>()?;
    if !(100..=100_000_000).contains(&n){return Err("records must be in 100..=100000000".into());}
    let updates=(n/100).max(10);let batch=updates.div_ceil(10);
    let root=if let Some(p)=args.next(){tempfile::tempdir_in(PathBuf::from(p))?}else{tempfile::tempdir()?};
    fn value(key:u64,updated:bool)->[u8;32]{
        let mut v=[0u8;32];v[..8].copy_from_slice(&key.to_le_bytes());v[8..16].copy_from_slice(&key.wrapping_mul(0x9e3779b97f4a7c15).to_le_bytes());
        v[16..24].copy_from_slice(&(!key).to_le_bytes());v[24..].copy_from_slice(if updated{b"updated!"}else{b"original"});v
    }
    fn exact(db:&mut Db,n:u64,updated:u64)->atomdb::Result<()>{
        let mut count=0u64;
        for item in db.cursor()?{let (id,data)=item?;if id!=count||data!=value(id,id<updated){return Err(atomdb::Error::Corrupt("benchmark exact value mismatch"));}count+=1;}
        if count!=n||db.check()?!=n{return Err(atomdb::Error::Corrupt("benchmark exact count mismatch"));}Ok(())
    }
    let baseline_path=root.path().join("baseline");let source=root.path().join("archived");
    let archive=root.path().join("archive");let baseline_seconds;let baseline_bytes;let baseline_check;
    {
        let mut db=JournalDb::create(&baseline_path,4096,PW,None)?;
        let start=Instant::now();db.write(|tx|{tx.bulk_load_sorted((0..n).map(|i|Ok((i,value(i,false)))))})?;
        for lo in (0..updates).step_by(batch as usize){db.write(|tx|{for i in lo..updates.min(lo+batch){tx.put(i,&value(i,true))?;}Ok(())})?;}
        baseline_seconds=start.elapsed().as_secs_f64();baseline_bytes=db.stats()?.physical_file_bytes;drop(db);
        let start=Instant::now();let mut read=Db::open_encrypted(&baseline_path,PW,None)?;exact(&mut read,n,updates)?;baseline_check=start.elapsed().as_secs_f64();
    }
    let (base,after_bulk,head,archived_seconds,archived_bytes,init_seconds);
    {
        let mut db=JournalDb::create(&source,4096,PW,None)?;
        let start=Instant::now();base=pitr::create_raw_archive(&mut db,&archive,KEY)?;init_seconds=start.elapsed().as_secs_f64();
        let start=Instant::now();db.write(|tx|{tx.bulk_load_sorted((0..n).map(|i|Ok((i,value(i,false)))))})?;
        after_bulk=pitr::raw_checkpoint(&db)?;
        for lo in (0..updates).step_by(batch as usize){db.write(|tx|{for i in lo..updates.min(lo+batch){tx.put(i,&value(i,true))?;}Ok(())})?;}
        archived_seconds=start.elapsed().as_secs_f64();head=pitr::raw_checkpoint(&db)?;archived_bytes=db.stats()?.physical_file_bytes;drop(db);
    }
    let start=Instant::now();let info=pitr::inspect(&archive,KEY,Some(base))?;let inspect_seconds=start.elapsed().as_secs_f64();
    let start=Instant::now();let reopened=pitr::open_raw_database(&source,PW,None,&archive,KEY,Some(head))?;assert_eq!(pitr::raw_checkpoint(&reopened)?,head);let attach_seconds=start.elapsed().as_secs_f64();drop(reopened);
    let restore=|name:&str,g:u64,changed:u64|->Result<(Duration,Duration),Box<dyn std::error::Error>>{
        let out=root.path().join(name);let start=Instant::now();pitr::recover(&archive,&out,g,KEY,Some(head),OUT,None)?;let recovery=start.elapsed();
        let start=Instant::now();let mut db=Db::open_encrypted(&out,OUT,None)?;exact(&mut db,n,changed)?;Ok((recovery,start.elapsed()))
    };
    let (old_recover,old_check)=restore("older",after_bulk.generation,0)?;
    let (head_recover,head_check)=restore("latest",head.generation,updates)?;
    println!("{{\"records\":{n},\"updated_records\":{updates},\"page_size\":4096,\"value_bytes\":32,\"segments\":{},\"baseline_journal_write_s\":{baseline_seconds:.6},\"baseline_exact_check_s\":{baseline_check:.6},\"baseline_source_physical_bytes\":{baseline_bytes},\"archive_init_s\":{init_seconds:.6},\"archived_journal_write_s\":{archived_seconds:.6},\"archived_source_physical_bytes\":{archived_bytes},\"archive_bytes\":{},\"archive_inspect_s\":{inspect_seconds:.6},\"archive_reattach_exact_prefix_s\":{attach_seconds:.6},\"prior_generation_recover_s\":{:.6},\"prior_generation_exact_check_s\":{:.6},\"head_generation_recover_s\":{:.6},\"head_generation_exact_check_s\":{:.6},\"exact\":true}}",
        info.segments,info.archive_bytes,old_recover.as_secs_f64(),old_check.as_secs_f64(),head_recover.as_secs_f64(),head_check.as_secs_f64());
    Ok(())
}
#[cfg(not(unix))]
fn main(){eprintln!("PITR archive requires Unix directory durability");std::process::exit(1);}
