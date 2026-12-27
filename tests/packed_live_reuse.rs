use atomdb::{packed_raw::CompactRawDb,packed_reuse::ReusePolicy,Result};
use std::{collections::BTreeMap,fs::OpenOptions,io::{Seek,SeekFrom,Write},process::Command};

fn policy()->ReusePolicy{ReusePolicy{bitmap_bytes:2*1024*1024,free_page_limit:32768,refresh_growth_pages:32}}
fn value(k:u64,round:u8)->Vec<u8>{
    let mut v=vec![round;if k%29==0 {4101}else if k%11==0 {0}else{64}];
    if v.len()>=8{v[..8].copy_from_slice(&k.to_le_bytes());}v
}
fn verify(db:&mut CompactRawDb,expected:&BTreeMap<u64,Vec<u8>>)->Result<()>{
    assert_eq!(db.verify_each(|k,v|{assert_eq!(expected.get(&k).unwrap(),v);Ok(())})?,expected.len() as u64);
    Ok(())
}
#[test]
fn automatic_reuse_exact_update_delete_rollback_and_reopen()->Result<()>{
    let tmp=tempfile::tempdir()?;
    for enc in [false,true]{
        let path=tmp.path().join(format!("{enc}.atomdb"));let pw=b"synthetic reuse password";
        let mut db=if enc{CompactRawDb::create_compressed_encrypted(&path,4096,pw,None)?}else{CompactRawDb::create(&path,4096)?};
        let mut expected=BTreeMap::new();
        let mut t=db.transaction()?;
        for k in 0..3000u64{let v=value(k,0);t.put(k,&v)?;expected.insert(k,v);}
        t.commit()?;
        db.enable_page_reuse(policy())?;
        for round in 1..=10u8{
            let mut t=db.transaction()?;
            for i in 0..300u64{
                let k=(i*53+round as u64*17)%3000;
                let v=value(k,round);
                t.put(k,&v)?;assert_eq!(t.get(k)?,Some(v.clone()));
                expected.insert(k,v);
                let d=3000+u64::from(round)*1000+i;
                t.put(d,b"temporary")?;assert!(t.delete(d)?);
            }
            t.commit()?;
            verify(&mut db,&expected)?;
        }
        assert!(db.reuse_stats().reused_allocations>0);
        assert!(db.reuse_stats().refreshes>1);
        let committed=db.stats()?.generation;
        db.configure_buffers(4096*4,4096)?;
        let mut t=db.transaction()?;
        for k in 0..600u64 {t.put(k,b"rollback")?;assert_eq!(t.get(k)?,Some(b"rollback".to_vec()));}
        drop(t);
        assert_eq!(db.stats()?.generation,committed);
        verify(&mut db,&expected)?;
        // Reopen automatically derives a fresh pool, not a persisted stale free list.
        drop(db);
        let mut db=if enc{CompactRawDb::open_compressed_encrypted(&path,pw,None)?}else{CompactRawDb::open(&path)?};
        db.enable_page_reuse(policy())?;
        let mut t=db.transaction()?;t.put(u64::MAX,b"last")?;t.commit()?;expected.insert(u64::MAX,b"last".to_vec());
        verify(&mut db,&expected)?;
    }
    Ok(())
}
#[test]
fn old_superblock_remains_exact_after_reuse()->Result<()>{
    let d=tempfile::tempdir()?;let path=d.path().join("fallback.atomdb");
    let mut db=CompactRawDb::create_compressed(&path,4096)?;
    let mut t=db.transaction()?;t.bulk_load_sorted((0..10000u64).map(|k|Ok((k,value(k,0)))))?;t.commit()?;
    db.enable_page_reuse(policy())?;
    for round in 1..=6u8 {
        let mut t=db.transaction()?;for k in 0..600u64{t.put(k,&value(k,round))?;}t.commit()?;
    }
    assert!(db.reuse_stats().reused_allocations>0);
    let latest=db.stats()?.generation;drop(db);
    // Corrupt newest plain header only; older root must remain exact.
    let mut f=OpenOptions::new().read(true).write(true).open(&path)?;
    f.seek(SeekFrom::Start((latest%2)*4096))?;f.write_all(b"bad magic")?;f.sync_all()?;drop(f);
    let mut db=CompactRawDb::open_compressed(&path)?;
    assert!(db.stats()?.header_degraded);
    assert_eq!(db.stats()?.generation,latest-1);
    assert_eq!(db.verify_each(|k,v|{assert_eq!(v,value(k,if k<600{5}else{0}));Ok(())})?,10000);
    assert!(db.enable_page_reuse(policy()).is_err());
    Ok(())
}
#[test]
fn budget_limit_falls_back_to_append_without_data_loss()->Result<()>{
    let d=tempfile::tempdir()?;let p=d.path().join("limited.atomdb");let mut db=CompactRawDb::create(&p,4096)?;
    let mut t=db.transaction()?;t.bulk_load_sorted((0..10000u64).map(|k|Ok((k,value(k,0)))))?;t.commit()?;
    db.enable_page_reuse(ReusePolicy{bitmap_bytes:2,free_page_limit:1,refresh_growth_pages:1})?;
    assert!(db.reuse_stats().bitmap_limited);
    let mut t=db.transaction()?;t.put(1,b"safe")?;t.commit()?;
    assert_eq!(db.get(1)?,Some(b"safe".to_vec()));assert_eq!(db.check()?,10000);
    assert_eq!(db.reuse_stats().reused_allocations,0);
    Ok(())
}
#[test]
#[ignore="intentional child process abort before header publication"]
fn reuse_abort_child(){
    let Some(path)=std::env::var_os("ATOM_REUSE_ABORT_DB") else{return;};
    let mut db=CompactRawDb::open_compressed_encrypted(path,b"crash fixture",None).unwrap();
    db.enable_page_reuse(policy()).unwrap();
    assert!(db.reuse_stats().available>0);
    db.configure_buffers(4096*2,4096).unwrap();
    let mut t=db.transaction().unwrap();
    for k in 0..400u64{t.put(k,b"uncommitted change").unwrap();}
    // Dirty budget = one page forces actual physical data writes, but never publishes a header.
    std::fs::write(std::env::var_os("ATOM_REUSE_ABORT_MARKER").unwrap(),b"staged and written").unwrap();
    std::process::abort();
}
#[test]
fn process_abort_before_reused_page_commit_preserves_both_committed_roots()->Result<()>{
    let d=tempfile::tempdir()?;let p=d.path().join("crash.atomdb");
    let mut db=CompactRawDb::create_compressed_encrypted(&p,4096,b"crash fixture",None)?;
    let mut t=db.transaction()?;t.bulk_load_sorted((0..5000u64).map(|k|Ok((k,value(k,0)))))?;t.commit()?;
    for round in 1..=4u8{
        let mut t=db.transaction()?;for k in 0..400u64{t.put(k,&value(k,round))?;}t.commit()?;
    }
    db.enable_page_reuse(policy())?;assert!(db.reuse_stats().available>0);
    let committed=db.stats()?.generation;drop(db);
    let before=std::fs::read(&p)?;
    let marker=d.path().join("abort-marker");
    let status=Command::new(std::env::current_exe()?).args(["--ignored","--exact","reuse_abort_child","--nocapture"])
        .env("ATOM_REUSE_ABORT_DB",&p).env("ATOM_REUSE_ABORT_MARKER",&marker).current_dir(d.path()).status()?;
    assert!(!status.success());
    assert_eq!(std::fs::read(marker)?,b"staged and written");
    #[cfg(unix)] { use std::os::unix::process::ExitStatusExt; assert_eq!(status.signal(),Some(6)); }
    let after=std::fs::read(&p)?;
    let page_base=4096+2*(4096+40); // ATOMENC1 envelope and both authenticated superblocks
    assert_eq!(&after[..page_base],&before[..page_base]);
    assert_ne!(&after[page_base..before.len()],&before[page_base..]); // actual reuse of an older physical frame
    let mut db=CompactRawDb::open_compressed_encrypted(&p,b"crash fixture",None)?;
    assert_eq!(db.stats()?.generation,committed);
    assert_eq!(db.verify_each(|k,v|{assert_eq!(v,value(k,if k<400{4}else{0}));Ok(())})?,5000);
    db.enable_page_reuse(policy())?;
    let mut t=db.transaction()?;t.put(0,b"after crash")?;t.commit()?;
    assert_eq!(db.get(0)?,Some(b"after crash".to_vec()));
    assert_eq!(db.check()?,5000);Ok(())
}

#[test]
fn corrupt_prior_reachable_page_blocks_reuse_while_latest_is_readable()->Result<()>{
    use std::io::Read;
    let d=tempfile::tempdir()?;let p=d.path().join("old-corrupt.atomdb");
    let mut db=CompactRawDb::create(&p,4096)?;
    let mut t=db.transaction()?;t.bulk_load_sorted((0..1000u64).map(|k|Ok((k,value(k,0)))))?;t.commit()?;
    let mut t=db.transaction()?;t.put(0,b"latest")?;t.commit()?;
    let g=db.stats()?.generation;drop(db);
    let mut f=OpenOptions::new().read(true).write(true).open(&p)?;
    let mut b=[0u8;8];
    f.seek(SeekFrom::Start(((g-1)%2)*4096+24))?;f.read_exact(&mut b)?;
    let older_root=u64::from_le_bytes(b);assert!(older_root>0);
    let offset=8192+(older_root-1)*4096+100;
    f.seek(SeekFrom::Start(offset))?;let mut x=[0];f.read_exact(&mut x)?;
    f.seek(SeekFrom::Start(offset))?;f.write_all(&[x[0]^1])?;f.sync_all()?;drop(f);
    let before=std::fs::read(&p)?;
    let mut db=CompactRawDb::open(&p)?;
    assert_eq!(db.get(0)?,Some(b"latest".to_vec()));
    assert!(db.enable_page_reuse(policy()).is_err());
    assert!(db.transaction().is_err()); // fail closed on damaged prior reachability
    drop(db);assert_eq!(std::fs::read(&p)?,before);
    Ok(())
}

#[test]
fn retired_pages_wait_for_next_durable_generation_and_never_promote_on_rollback()->Result<()>{
    let d=tempfile::tempdir()?;let p=d.path().join("quarantine.atomdb");
    let mut db=CompactRawDb::create_compressed(&p,4096)?;
    let mut t=db.transaction()?;t.bulk_load_sorted((0..2048u64).map(|k|Ok((k,[0u8;64]))))?;t.commit()?;
    db.enable_page_reuse(ReusePolicy{bitmap_bytes:1024*1024,free_page_limit:10000,refresh_growth_pages:u64::MAX})?;
    assert_eq!(db.reuse_stats().available,0);
    let mut t=db.transaction()?;for k in 0..1000u64{t.put(k,&[1;64])?;}t.commit()?;
    assert_eq!(db.reuse_stats().promoted_after_commit,0);assert_eq!(db.reuse_stats().available,0);
    let mut t=db.transaction()?;for k in 0..1000u64{t.put(k,&[2;64])?;}drop(t);
    assert_eq!(db.reuse_stats().promoted_after_commit,0);assert_eq!(db.reuse_stats().available,0);
    assert_eq!(db.get(0)?,Some(vec![1;64]));
    let mut t=db.transaction()?;for k in 0..1000u64{t.put(k,&[2;64])?;}t.commit()?;
    assert!(db.reuse_stats().promoted_after_commit>0);
    assert_eq!(db.reuse_stats().reused_allocations,0);
    let mut t=db.transaction()?;for k in 0..1000u64{t.put(k,&[3;64])?;}t.commit()?;
    assert!(db.reuse_stats().reused_allocations>0);
    assert_eq!(db.reuse_stats().refreshes,1);
    assert_eq!(db.verify_each(|k,v|{assert_eq!(v,&[if k<1000{3}else{0};64]);Ok(())})?,2048);
    let latest=db.stats()?.generation;drop(db);
    // The prior generation must survive even with incremental promotion.
    let mut f=OpenOptions::new().read(true).write(true).open(&p)?;
    f.seek(SeekFrom::Start((latest%2)*4096))?;f.write_all(b"bad magic")?;f.sync_all()?;drop(f);
    let mut db=CompactRawDb::open_compressed(&p)?;
    assert_eq!(db.stats()?.generation,latest-1);
    assert_eq!(db.verify_each(|k,v|{assert_eq!(v,&[if k<1000{2}else{0};64]);Ok(())})?,2048);
    Ok(())
}

#[test]
fn refresh_does_not_double_allocate_retired_private_intermediate_pages()->Result<()>{
    let d=tempfile::tempdir()?;let p=d.path().join("retired-intermediate.atomdb");
    let mut db=CompactRawDb::create_compressed(&p,4096)?;
    let mut t=db.transaction()?;t.bulk_load_sorted((0..2000u64).map(|k|Ok((k,[0u8;64]))))?;t.commit()?;
    db.enable_page_reuse(ReusePolicy{bitmap_bytes:1024*1024,free_page_limit:10000,refresh_growth_pages:1})?;
    db.configure_buffers(4096*2,4096)?;
    for round in 1..=3u8{
        let mut t=db.transaction()?;
        // Each edit forces private tree materialization, so many physical IDs
        // enter quarantine without ever being referenced by either committed root.
        for i in 0..200u64{t.put(i,&[round;64])?;}
        t.commit()?;
        assert_eq!(db.verify_each(|k,v|{assert_eq!(v,&[if k<200{round}else{0};64]);Ok(())})?,2000);
    }
    assert!(db.reuse_stats().refreshes>1);
    assert!(db.reuse_stats().promoted_after_commit>0);
    assert!(db.reuse_stats().reused_allocations>0);
    let latest=db.stats()?.generation;drop(db);
    let mut f=OpenOptions::new().read(true).write(true).open(&p)?;
    f.seek(SeekFrom::Start((latest%2)*4096))?;f.write_all(b"bad magic")?;f.sync_all()?;drop(f);
    let mut db=CompactRawDb::open_compressed(&p)?;
    assert_eq!(db.stats()?.generation,latest-1);
    assert_eq!(db.verify_each(|k,v|{assert_eq!(v,&[if k<200{2}else{0};64]);Ok(())})?,2000);
    Ok(())
}
