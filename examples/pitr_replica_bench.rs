//! Authenticated archive shipping benchmark; genuine encrypted primary,
//! independent replica, incremental immutable suffix, exact recovered rows.
#[cfg(unix)]
fn main()->Result<(),Box<dyn std::error::Error>>{
    use atomdb::{Db,journal::JournalDb,pitr};
    use std::{path::PathBuf,time::Instant};
    const PW:&[u8]=b"disposable replica benchmark primary password";
    const OUT:&[u8]=b"disposable replica benchmark recovery password";
    const KEY:&[u8;32]=&[0x7f;32];const LIMIT:u64=32*1024*1024*1024;
    let mut args=std::env::args().skip(1);let n=args.next().as_deref().unwrap_or("100000").parse::<u64>()?;
    if !(100..=100_000_000).contains(&n){return Err("records outside fixture bound".into());}
    let temp=if let Some(p)=args.next(){tempfile::tempdir_in(PathBuf::from(p))?}else{tempfile::tempdir()?};
    let dir=temp.path();let source=dir.join("primary");let archive=dir.join("archive");let replica=dir.join("replica");
    let boot=dir.join("bootstrap.bundle");let suffix=dir.join("suffix.bundle");let updates=n/100;
    fn value(k:u64,changed:bool)->[u8;32]{
        let mut b=[0u8;32];b[..8].copy_from_slice(&k.to_le_bytes());b[8..16].copy_from_slice(&(!k).to_le_bytes());
        b[16..24].copy_from_slice(&k.wrapping_mul(0x9e3779b97f4a7c15).to_le_bytes());b[24..].copy_from_slice(if changed{b"updated!"}else{b"original"});b
    }
    fn exact(db:&mut Db,n:u64,updated:u64)->atomdb::Result<()>{
        let mut seen=0;for item in db.cursor()?{let (k,v)=item?;if k!=seen||v!=value(k,k<updated){return Err(atomdb::Error::Corrupt("replica benchmark exact mismatch"));}seen+=1;}
        if seen!=n||db.check()?!=n{return Err(atomdb::Error::Corrupt("replica benchmark count mismatch"));}Ok(())
    }
    let mut primary=JournalDb::create(&source,4096,PW,None)?;pitr::create_raw_archive(&mut primary,&archive,KEY)?;
    let start=Instant::now();primary.write(|t|t.bulk_load_sorted((0..n).map(|k|Ok((k,value(k,false))))))?;let bulk_s=start.elapsed().as_secs_f64();
    let base=pitr::raw_checkpoint(&primary)?;
    let start=Instant::now();let base_pack=pitr::export_raw_archive_bundle(&primary,&boot,None,base,LIMIT)?;let boot_export_s=start.elapsed().as_secs_f64();
    let start=Instant::now();pitr::import_archive_bundle(&replica,&boot,KEY,None,base,LIMIT)?;let boot_import_s=start.elapsed().as_secs_f64();
    let start=Instant::now();primary.write(|t|{for k in 0..updates{t.put(k,&value(k,true))?;}Ok(())})?;let write_s=start.elapsed().as_secs_f64();
    let head=pitr::raw_checkpoint(&primary)?;
    let start=Instant::now();let delta=pitr::export_raw_archive_bundle(&primary,&suffix,Some(base),head,LIMIT)?;let delta_export_s=start.elapsed().as_secs_f64();
    let start=Instant::now();pitr::import_archive_bundle(&replica,&suffix,KEY,Some(base),head,LIMIT)?;let delta_import_s=start.elapsed().as_secs_f64();
    let source_bytes=primary.stats()?.physical_file_bytes;drop(primary);
    let start=Instant::now();let old=dir.join("old");let r=pitr::recover(&replica,&old,base.generation,KEY,Some(head),OUT,None)?;assert_eq!(r.selected,base);let old_restore_s=start.elapsed().as_secs_f64();
    let start=Instant::now();let mut db=Db::open_encrypted(&old,OUT,None)?;exact(&mut db,n,0)?;let old_check_s=start.elapsed().as_secs_f64();drop(db);
    let start=Instant::now();let latest=dir.join("latest");let r=pitr::recover(&replica,&latest,head.generation,KEY,Some(head),OUT,None)?;assert_eq!(r.selected,head);let latest_restore_s=start.elapsed().as_secs_f64();
    let start=Instant::now();let mut db=Db::open_encrypted(&latest,OUT,None)?;exact(&mut db,n,updates)?;let latest_check_s=start.elapsed().as_secs_f64();
    let info=pitr::inspect(&replica,KEY,Some(head))?;
    println!("{{\"records\":{n},\"updated_records\":{updates},\"value_bytes\":32,\"page_size\":4096,\"source_bytes\":{source_bytes},\"replica_archive_bytes\":{},\"bootstrap_bundle_bytes\":{},\"incremental_bundle_bytes\":{},\"bulk_archive_write_s\":{bulk_s:.6},\"update_write_s\":{write_s:.6},\"bootstrap_export_s\":{boot_export_s:.6},\"bootstrap_import_s\":{boot_import_s:.6},\"incremental_export_s\":{delta_export_s:.6},\"incremental_import_s\":{delta_import_s:.6},\"historical_restore_s\":{old_restore_s:.6},\"historical_exact_check_s\":{old_check_s:.6},\"latest_restore_s\":{latest_restore_s:.6},\"latest_exact_check_s\":{latest_check_s:.6},\"exact\":true}}",info.archive_bytes,base_pack.bundle_bytes,delta.bundle_bytes);
    Ok(())
}
#[cfg(not(unix))]
fn main(){eprintln!("Archive replica shipping requires Unix directory durability");std::process::exit(1);}
