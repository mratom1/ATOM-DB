use atomdb::{Db,backup,compact,relational::RelDb,rollback_anchor::RollbackAnchor,sql};
use std::{fs,path::Path,process::Command};
const PW:&[u8]=b"fixture source password";
const KEY:[u8;32]=[11;32];
const DEST:&[u8]=b"fixture rotated password";
const DEST_KEY:[u8;32]=[23;32];
const FRAME:usize=4136;
const BASE:usize=4096+2*FRAME;

#[test]
fn exact_snapshot_rollback_stale_and_wrong_identity_rejected(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("original.atomdb");
    let mut db=Db::create_encrypted(&p,4096,PW,Some(&KEY)).unwrap();
    db.put(1,b"first").unwrap();let old=db.capture_rollback_anchor().unwrap();
    assert_eq!(old.generation(),1);drop(db);let old_file=fs::read(&p).unwrap();
    let mut db=Db::open_encrypted_anchored(&p,PW,Some(&KEY),&old).unwrap();
    db.put(1,b"second").unwrap();db.put(2,b"more").unwrap();
    let fresh=db.capture_rollback_anchor().unwrap();assert_eq!(fresh.generation(),3);
    assert!(db.verify_rollback_anchor(&old).is_err());drop(db);
    let current=fs::read(&p).unwrap();
    assert!(Db::open_encrypted_anchored(&p,PW,Some(&KEY),&old).is_err());
    assert!(Db::open_encrypted_anchored(&p,b"wrong",Some(&KEY),&fresh).is_err());
    fs::write(&p,&old_file).unwrap();
    assert_eq!(Db::open_encrypted(&p,PW,Some(&KEY)).unwrap().get(1).unwrap().unwrap(),b"first");
    assert!(Db::open_encrypted_anchored(&p,PW,Some(&KEY),&fresh).is_err());
    // Restoring an old anchor as well defeats external-trust protection.
    drop(Db::open_encrypted_anchored(&p,PW,Some(&KEY),&old).unwrap());
    fs::write(&p,&current).unwrap();
    let mut db=Db::open_encrypted_anchored(&p,PW,Some(&KEY),&fresh).unwrap();
    assert_eq!(db.get(1).unwrap().unwrap(),b"second");drop(db);
    let other=d.path().join("other.atomdb");
    let mut db=Db::create_encrypted(&other,4096,PW,Some(&KEY)).unwrap();
    db.put(1,b"first").unwrap();db.put(1,b"second").unwrap();db.put(2,b"more").unwrap();
    assert!(db.verify_rollback_anchor(&fresh).is_err());
    assert_ne!(db.capture_rollback_anchor().unwrap().identity(),fresh.identity());
}

#[test]
fn serialization_missing_tampered_and_tail_boundaries(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("raw.atomdb");
    let mut db=Db::create_encrypted(&p,4096,PW,None).unwrap();
    let empty=db.capture_rollback_anchor().unwrap();assert_eq!(empty.physical_bytes(),BASE as u64);
    db.put(1,&vec![9;9000]).unwrap();let a=db.capture_rollback_anchor().unwrap();
    assert_eq!(RollbackAnchor::from_bytes(&a.to_bytes()).unwrap(),a);
    assert_eq!(RollbackAnchor::from_hex(&a.to_hex()).unwrap(),a);
    assert!(RollbackAnchor::from_hex("").is_err());assert!(RollbackAnchor::from_bytes(&a.to_bytes()[..111]).is_err());
    let mut b=a.to_bytes();b[111]^=1;
    let modified=RollbackAnchor::from_bytes(&b).unwrap();assert!(db.verify_rollback_anchor(&modified).is_err());
    drop(db);let af=d.path().join("anchor.txt");
    assert!(RollbackAnchor::read_hex_file(&af).is_err());
    fs::write(&af,format!("{}\n",a.to_hex())).unwrap();assert_eq!(RollbackAnchor::read_hex_file(&af).unwrap(),a);
    fs::write(&af,"x".repeat(10000)).unwrap();assert!(RollbackAnchor::read_hex_file(&af).is_err());
    let initial=fs::read(&p).unwrap();assert_eq!(initial.len()as u64,a.physical_bytes());
    let mut appended=initial.clone();appended.extend_from_slice(&vec![0x42;FRAME+99]);fs::write(&p,&appended).unwrap();
    drop(Db::open_encrypted_anchored(&p,PW,None,&a).unwrap());assert_eq!(fs::read(&p).unwrap(),appended);
    let mut truncated=initial.clone();truncated.pop();fs::write(&p,&truncated).unwrap();
    assert!(Db::open_encrypted_anchored(&p,PW,None,&a).is_err());
    let mut tampered=initial.clone();tampered[4096+24+99]^=1;fs::write(&p,&tampered).unwrap();
    assert!(Db::open_encrypted_anchored(&p,PW,None,&a).is_err());
    let plain=d.path().join("plain.atomdb");let mut db=Db::create(&plain,4096).unwrap();assert!(db.capture_rollback_anchor().is_err());assert!(db.verify_rollback_anchor(&a).is_err());
}

#[test]
fn same_location_authenticated_aborted_frame_replay_detected(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("raw.atomdb");
    let mut db=Db::create_encrypted(&p,4096,PW,None).unwrap();db.put(1,b"base").unwrap();
    let first=db.capture_rollback_anchor().unwrap();db.configure_buffers(0,4096).unwrap();
    let mut tx=db.transaction().unwrap();tx.put(2,&vec![0x41;20000]).unwrap();tx.rollback();
    db.verify_rollback_anchor(&first).unwrap();drop(db);
    let aborted=fs::read(&p).unwrap();let start=first.physical_bytes()as usize;
    assert!(aborted.len()>=start+FRAME);
    let mut db=Db::open_encrypted_anchored(&p,PW,None,&first).unwrap();
    db.put(2,&vec![0x42;20000]).unwrap();let anchor=db.capture_rollback_anchor().unwrap();drop(db);
    let good=fs::read(&p).unwrap();
    let mut replay=good.clone();replay[start..start+FRAME].copy_from_slice(&aborted[start..start+FRAME]);
    fs::write(&p,&replay).unwrap();
    // Same identity, page ID and AEAD tag from another authenticated write.
    // Existing unanchored checks cannot prove freshness of this exact frame.
    let mut unanchored=Db::open_encrypted(&p,PW,None).unwrap();
    assert_eq!(unanchored.check().unwrap(),2);
    assert_ne!(unanchored.get(2).unwrap().unwrap(),vec![0x42;20000]);drop(unanchored);
    assert!(Db::open_encrypted_anchored(&p,PW,None,&anchor).is_err());
    fs::write(&p,&good).unwrap();
    let mut fixed=Db::open_encrypted_anchored(&p,PW,None,&anchor).unwrap();
    assert_eq!(fixed.get(2).unwrap().unwrap(),vec![0x42;20000]);
}

#[test]
fn relational_fresh_identity_backup_restore_rekey_preserve_rows_and_require_new_anchor(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("rel.atomdb");
    let mut db=RelDb::create_encrypted(&p,8192,PW,Some(&KEY)).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE words (id UNSIGNED PRIMARY KEY, word TEXT); INSERT INTO words VALUES (1,'မြန်မာ'), (2,'မြန်မာ'); CREATE INDEX ix_word ON words(word);",|_|Ok(())).unwrap();
    let a=db.capture_rollback_anchor().unwrap();
    let archive=d.path().join("archive.atombak");let restored=d.path().join("restored.atomdb");let packed=d.path().join("packed.atomdb");
    backup::relational(&mut db,&archive,DEST,None).unwrap();
    compact::encrypted_relational(&mut db,&packed,DEST,Some(&DEST_KEY)).unwrap();
    db.verify_rollback_anchor(&a).unwrap();drop(db);
    backup::restore_encrypted(&archive,&restored,DEST,None,DEST,Some(&DEST_KEY)).unwrap();
    for out in [&restored,&packed]{
        assert!(RelDb::open_encrypted_anchored(out,DEST,Some(&DEST_KEY),&a).is_err());
        let mut dest=RelDb::open_encrypted(out,DEST,Some(&DEST_KEY)).unwrap();
        let next=dest.capture_rollback_anchor().unwrap();assert_ne!(next.identity(),a.identity());
        assert_eq!(dest.check().unwrap(),(1,2));drop(dest);
        drop(RelDb::open_encrypted_anchored(out,DEST,Some(&DEST_KEY),&next).unwrap());
    }
    assert!(RelDb::open_encrypted_anchored(&p,PW,Some(&KEY),&a).is_ok());
    assert!(Db::open_encrypted_anchored(&p,PW,Some(&KEY),&a).is_err());
}

#[test]
fn anchor_crash_before_and_after_commit_fail_closed(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("raw.atomdb");
    let mut db=Db::create_encrypted(&p,4096,PW,None).unwrap();db.put(1,b"base").unwrap();
    let a=db.capture_rollback_anchor().unwrap();drop(db);
    for mode in ["before","after"]{
        let rc=Command::new(std::env::current_exe().unwrap()).args(["--exact","anchor_abort_child","--ignored"]).env("ATOMDB_ANCHOR_ABORT_PATH",&p).env("ATOMDB_ANCHOR_ABORT_MODE",mode).current_dir(d.path()).status().unwrap();
        assert!(!rc.success());
        if mode=="before"{
            let mut db=Db::open_encrypted_anchored(&p,PW,None,&a).unwrap();assert!(db.get(2).unwrap().is_none());
        }else{
            assert!(Db::open_encrypted_anchored(&p,PW,None,&a).is_err());
            let mut db=Db::open_encrypted(&p,PW,None).unwrap();assert_eq!(db.get(2).unwrap().unwrap(),vec![7;20000]);
        }
    }
}

#[test]
#[ignore="child process intentionally aborts"]
fn anchor_abort_child(){
    let p=std::env::var_os("ATOMDB_ANCHOR_ABORT_PATH").unwrap();
    let mode=std::env::var("ATOMDB_ANCHOR_ABORT_MODE").unwrap();
    let mut db=Db::open_encrypted(Path::new(&p),PW,None).unwrap();
    db.configure_buffers(0,4096).unwrap();let mut tx=db.transaction().unwrap();
    tx.put(2,&vec![7;20000]).unwrap();
    if mode=="after"{tx.commit().unwrap();}
    std::process::abort();
}
