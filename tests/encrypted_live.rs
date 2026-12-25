use atomdb::{Db, relational::RelDb, sql, backup, encryption};
use std::{fs, path::Path, process::Command};
const PW:&[u8]=b"fixture-password";
const KEY:[u8;32]=[67;32];
const PAGE_BASE:usize=4096+2*(4096+40);
const FRAME:usize=4096+40;
fn marker()->&'static [u8]{b"UNIQUE PRIVATE DATABASE RECORD IN UTF-8"}
fn has_marker(path:&Path)->bool{fs::read(path).unwrap().windows(marker().len()).any(|x|x==marker())}

#[test]
fn encrypted_raw_crud_reopen_and_bounds(){
    let dir=tempfile::tempdir().unwrap();
    let p=dir.path().join("private.atomdb");
    let mut db=Db::create_encrypted(&p,4096,PW,Some(&KEY)).unwrap();
    assert!(db.stats().unwrap().encrypted);
    db.put(1,marker()).unwrap();
    let large=vec![42;100_000];
    db.put(2,&large).unwrap();
    db.put(3,"မြန်မာ".as_bytes()).unwrap();
    db.delete(3).unwrap();
    db.put(1,b"updated").unwrap();
    assert_eq!(db.check().unwrap(),2);
    let st=db.stats().unwrap();
    assert!(st.physical_file_bytes>st.file_bytes);
    drop(db);
    assert!(!has_marker(&p));
    assert!(Db::open(&p).is_err()); // no downgrade
    assert!(Db::open_encrypted(&p,b"wrong",Some(&KEY)).is_err());
    assert!(Db::open_encrypted(&p,PW,None).is_err());
    assert!(Db::open_encrypted(&p,PW,Some(&[68;32])).is_err());
    let mut db=Db::open_encrypted(&p,PW,Some(&KEY)).unwrap();
    assert_eq!(db.get(1).unwrap().unwrap(),b"updated");
    assert_eq!(db.get(2).unwrap().unwrap(),large);
    assert_eq!(db.get(3).unwrap(),None);
    assert!(atomdb::compact::copy_to_new(&mut db,dir.path().join("copy.atomdb")).is_err());
    assert!(atomdb::record_stream::export(&mut db,std::io::sink()).is_err());
}
#[test]
fn encrypted_relational_sql_and_page_sizes(){
    let dir=tempfile::tempdir().unwrap();
    for ps in [8192,16384,32768,65536]{
        let p=dir.path().join(format!("rel-{ps}.atomdb"));
        let mut db=RelDb::create_encrypted(&p,ps,PW,None).unwrap();
        sql::execute_script(&mut db,"CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT); INSERT INTO notes VALUES (1,'မြန်မာ');", |_|Ok(())).unwrap();
        assert_eq!(db.check().unwrap(),(1,1));
        drop(db);
        assert!(Db::open_encrypted(&p,PW,None).is_err());
        let mut db=RelDb::open_encrypted(&p,PW,None).unwrap();
        assert_eq!(db.stats().unwrap().page_size,ps);
        assert_eq!(db.check().unwrap(),(1,1));
    }
}
#[test]
fn envelope_header_page_tamper_swap_and_truncation_fail_closed(){
    let dir=tempfile::tempdir().unwrap();
    let p=dir.path().join("private.atomdb");
    let q=dir.path().join("copy.atomdb");
    let mut db=Db::create_encrypted(&p,4096,PW,None).unwrap();
    db.put(1,marker()).unwrap();
    let last=db.stats().unwrap().page_count as usize-1;
    drop(db);
    let original=fs::read(&p).unwrap();
    let page=PAGE_BASE+last*FRAME;
    for offset in [12,16,32,72,4095,4096,4096+40,4096+FRAME, page,page+24,page+FRAME-1]{
        let mut damaged=original.clone();damaged[offset]^=1;
        fs::write(&q,&damaged).unwrap();
        match Db::open_encrypted(&q,PW,None){
            Err(_)=>{},
            Ok(mut d)=>assert!(d.check().is_err(),"tamper at {offset}")
        }
    }
    fs::write(&q,&original[..original.len()-1]).unwrap();
    assert!(Db::open_encrypted(&q,PW,None).is_err());
    let mut swapped=original.clone();
    swapped[4096..4096+FRAME].copy_from_slice(&original[4096+FRAME..PAGE_BASE]);
    fs::write(&q,&swapped).unwrap();
    assert!(Db::open_encrypted(&q,PW,None).is_err());
    // Same password independently created file cannot donate authenticated pages.
    let other=dir.path().join("other.atomdb");
    let mut other_db=Db::create_encrypted(&other,4096,PW,None).unwrap();
    other_db.put(1,b"different").unwrap();drop(other_db);
    let other_bytes=fs::read(other).unwrap();
    let mut replaced=original.clone();
    replaced[page..page+FRAME].copy_from_slice(&other_bytes[PAGE_BASE..PAGE_BASE+FRAME]);
    fs::write(&q,&replaced).unwrap();
    assert!(Db::open_encrypted(&q,PW,None).is_err());
    // Whole authenticated old file replay is deliberately not claimed to be detected.
}
#[test]
fn aborted_page_reuse_uses_new_nonce_and_preserves_committed_state(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("live.atomdb");
    let mut db=Db::create_encrypted(&p,4096,PW,None).unwrap();
    db.put(1,b"before").unwrap();
    let start=db.stats().unwrap().page_count as usize;
    {
        let mut t=db.transaction().unwrap();
        t.put(2,&vec![9;100_000]).unwrap();
        t.rollback();
    }
    assert_eq!(db.get(2).unwrap(),None);
    let off=PAGE_BASE+start*FRAME;
    drop(db);
    let a=fs::read(&p).unwrap()[off..off+24].to_vec();
    let mut db=Db::open_encrypted(&p,PW,None).unwrap();
    db.put(2,&vec![9;100_000]).unwrap();
    drop(db);
    let b=fs::read(&p).unwrap()[off..off+24].to_vec();
    assert_ne!(a,b);
    let mut db=Db::open_encrypted(&p,PW,None).unwrap();
    assert_eq!(db.get(1).unwrap().unwrap(),b"before");
    assert_eq!(db.get(2).unwrap().unwrap(),vec![9;100_000]);
}
#[test]
fn encrypted_snapshot_migration_rekey_backup_and_encrypted_restore(){
    let dir=tempfile::tempdir().unwrap();
    let plain=dir.path().join("plain.atomdb");
    let migrated=dir.path().join("enc.atomdb");
    let rekeyed=dir.path().join("rekey.atomdb");
    let archive=dir.path().join("backup.atomenc");
    let restored=dir.path().join("restored.atomdb");
    let mut db=Db::create(&plain,4096).unwrap();
    db.put(1,marker()).unwrap();
    drop(db);
    let old=fs::read(&plain).unwrap();
    let mut db=Db::open(&plain).unwrap();
    assert_eq!(encryption::copy_raw(&mut db,&migrated,PW,Some(&KEY)).unwrap().records,1);
    assert!(encryption::copy_raw(&mut db,&migrated,PW,Some(&KEY)).is_err());
    drop(db);
    assert_eq!(fs::read(&plain).unwrap(),old);
    let mut enc=Db::open_encrypted(&migrated,PW,Some(&KEY)).unwrap();
    assert_eq!(enc.get(1).unwrap().unwrap(),marker());
    encryption::copy_raw(&mut enc,&rekeyed,b"new credential",None).unwrap();
    assert!(Db::open_encrypted(&rekeyed,PW,Some(&KEY)).is_err());
    let mut rk=Db::open_encrypted(&rekeyed,b"new credential",None).unwrap();
    assert_eq!(rk.get(1).unwrap().unwrap(),marker());
    backup::raw(&mut rk,&archive,b"archive credential",Some(&KEY)).unwrap();
    assert!(backup::restore(&archive,&restored,b"archive credential",Some(&KEY)).is_err());
    assert!(!restored.exists());
    assert!(backup::restore_encrypted(&archive,&restored,b"wrong",Some(&KEY),PW,None).is_err());
    assert!(!restored.exists());
    backup::restore_encrypted(&archive,&restored,b"archive credential",Some(&KEY),PW,None).unwrap();
    let mut r=Db::open_encrypted(&restored,PW,None).unwrap();
    assert_eq!(r.get(1).unwrap().unwrap(),marker());
    drop(r);
    drop(rk);
    drop(enc);
    for path in [&migrated,&rekeyed,&archive,&restored] { assert!(!has_marker(path)); }
}
#[test]
fn encrypted_relational_backup_restore(){
    let dir=tempfile::tempdir().unwrap();let source=dir.path().join("plain.atomdb");
    let enc=dir.path().join("private.atomdb");let archive=dir.path().join("backup.atomenc");let restore=dir.path().join("restored.atomdb");
    let mut db=RelDb::create(&source,8192).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE words (id INTEGER PRIMARY KEY, body TEXT); INSERT INTO words VALUES (1,'မြန်မာ');", |_|Ok(())).unwrap();
    encryption::copy_relational(&mut db,&enc,PW,None).unwrap();
    let mut e=RelDb::open_encrypted(&enc,PW,None).unwrap();
    backup::relational(&mut e,&archive,b"backup",None).unwrap();
    backup::restore_encrypted(&archive,&restore,b"backup",None,PW,Some(&KEY)).unwrap();
    let mut r=RelDb::open_encrypted(&restore,PW,Some(&KEY)).unwrap();
    assert_eq!(r.check().unwrap(),(1,1));
    assert_eq!(r.get("words",1).unwrap(),db.get("words",1).unwrap());
}
#[test]
fn encrypted_crash_preserves_committed_snapshot(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("private.atomdb");
    let mut db=Db::create_encrypted(&p,4096,PW,None).unwrap();
    db.put(1,b"durable").unwrap();drop(db);
    let status=Command::new(std::env::current_exe().unwrap()).args(["--ignored","--exact","encrypted_crash_child"]).env("ATOMDB_ENC_CRASH",&p).status().unwrap();
    assert!(!status.success());
    let mut db=Db::open_encrypted(&p,PW,None).unwrap();
    assert_eq!(db.get(1).unwrap().unwrap(),b"durable");
    assert_eq!(db.get(2).unwrap(),None);
}
#[test]
#[ignore="child abort helper"]
fn encrypted_crash_child(){
    let p=std::env::var_os("ATOMDB_ENC_CRASH").unwrap();
    let mut db=Db::open_encrypted(p,PW,None).unwrap();
    let mut t=db.transaction().unwrap();
    t.put(2,&vec![1;150_000]).unwrap();
    std::process::abort();
}

#[cfg(windows)]
#[test]
fn windows_encrypted_lock_rejects_external_write(){
    use std::io::{Seek,SeekFrom,Write};
    let dir=tempfile::tempdir().unwrap();
    let p=dir.path().join("private.atomdb");
    let mut db=Db::create_encrypted(&p,4096,PW,None).unwrap();
    db.put(1,marker()).unwrap();
    if let Ok(mut outsider)=fs::OpenOptions::new().write(true).open(&p){
        outsider.seek(SeekFrom::Start(PAGE_BASE as u64)).unwrap();
        assert!(outsider.write_all(b"tamper").is_err());
    }
    assert_eq!(db.get(1).unwrap().unwrap(),marker());
    drop(db);
    let mut data=fs::read(&p).unwrap();
    data[PAGE_BASE]^=1;
    fs::write(&p,&data).unwrap();
    assert!(Db::open_encrypted(&p,PW,None).is_err());
}
