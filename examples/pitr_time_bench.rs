//! Exact recorded-time PITR benchmark. Disposable fixture only.
//! cargo run --release --example pitr_time_bench -- 1000000 [temp-parent]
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
    let root=if let Some(p)=args.next(){tempfile::tempdir_in(PathBuf::from(p))?}else{tempfile::tempdir()?};
    let source=root.path().join("native");let archive=root.path().join("archive");
    let updates=(n/100).max(10);
    fn value(id:u64,changed:bool)->[u8;32]{
        let mut v=[0;32];v[..8].copy_from_slice(&id.to_le_bytes());
        v[8..16].copy_from_slice(&id.wrapping_mul(0x9e3779b97f4a7c15).to_le_bytes());
        v[16..24].copy_from_slice(&(!id).to_le_bytes());
        v[24..].copy_from_slice(if changed{b"updated!"}else{b"original"});v
    }
    fn exact(db:&mut Db,n:u64,updated:u64)->atomdb::Result<()>{
        let mut count=0;for entry in db.cursor()?{let (k,v)=entry?;if k!=count||v!=value(k,k<updated){return Err(atomdb::Error::Corrupt("timed benchmark value mismatch"));}count+=1;}
        if count!=n||db.check()?!=n{return Err(atomdb::Error::Corrupt("timed benchmark count mismatch"));}Ok(())
    }
    let mut db=JournalDb::create(&source,4096,PW,None)?;
    let base=pitr::create_raw_archive(&mut db,&archive,KEY)?;
    let start=Instant::now();db.write(|t|t.bulk_load_sorted((0..n).map(|k|Ok((k,value(k,false))))))?;
    let bulk_s=start.elapsed().as_secs_f64();let bulk=pitr::raw_checkpoint(&db)?;drop(db);
    let bulk_info=pitr::inspect(&archive,KEY,Some(bulk))?;
    let target=bulk_info.head_recorded_ms.ok_or("missing timed archive observation")?;
    // Avoid a same-millisecond tie on fast hardware; the tie semantics are
    // separately verified by deterministic unit tests.
    std::thread::sleep(Duration::from_millis(3));
    let mut db=pitr::open_raw_database(&source,PW,None,&archive,KEY,Some(bulk))?;
    let start=Instant::now();db.write(|t|{for k in 0..updates{t.put(k,&value(k,true))?;}Ok(())})?;
    let update_s=start.elapsed().as_secs_f64();let head=pitr::raw_checkpoint(&db)?;let source_bytes=db.stats()?.physical_file_bytes;drop(db);
    let start=Instant::now();let selected=pitr::select_recorded_time(&archive,KEY,Some(head),target)?;
    let select_s=start.elapsed().as_secs_f64();
    assert_eq!(selected.selected,bulk);assert!(target<selected.head_recorded_ms);
    let start=Instant::now();let old=root.path().join("old");let r=pitr::recover_recorded_time(&archive,&old,target,KEY,Some(head),OUT,None)?;
    let recover_s=start.elapsed().as_secs_f64();assert_eq!(r.selected,bulk);
    let start=Instant::now();let mut restored=Db::open_encrypted(&old,OUT,None)?;exact(&mut restored,n,0)?;let check_s=start.elapsed().as_secs_f64();drop(restored);
    let start=Instant::now();let latest=root.path().join("latest");let r=pitr::recover_recorded_time(&archive,&latest,selected.head_recorded_ms,KEY,Some(head),OUT,None)?;
    let latest_recover_s=start.elapsed().as_secs_f64();assert_eq!(r.selected,head);
    let start=Instant::now();let mut restored=Db::open_encrypted(&latest,OUT,None)?;exact(&mut restored,n,updates)?;let latest_check_s=start.elapsed().as_secs_f64();drop(restored);
    let info=pitr::inspect(&archive,KEY,Some(base))?;
    println!("{{\"records\":{n},\"updated_records\":{updates},\"value_bytes\":32,\"page_size\":4096,\"source_physical_bytes\":{source_bytes},\"archive_bytes\":{},\"recorded_time_select_s\":{select_s:.6},\"bulk_journal_archive_s\":{bulk_s:.6},\"update_journal_archive_s\":{update_s:.6},\"prior_time_recover_s\":{recover_s:.6},\"prior_exact_check_s\":{check_s:.6},\"head_time_recover_s\":{latest_recover_s:.6},\"head_exact_check_s\":{latest_check_s:.6},\"exact\":true}}",info.archive_bytes);
    Ok(())
}
#[cfg(not(unix))]
fn main(){eprintln!("PITR archive requires Unix directory durability");std::process::exit(1);}
