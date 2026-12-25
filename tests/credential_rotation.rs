use atomdb::{Db,compact,relational::{RelDb,Value},rotation,snapshot::SharedDb,sql};
use std::fs;
const OLD:&[u8]=b"fixture old password";
const NEW:&[u8]=b"fixture new password";
const DEST:&[u8]=b"fixture destination";
const KEY:[u8;32]=[33;32];
const NEW_KEY:[u8;32]=[55;32];

#[test]
fn live_raw_rewrap_does_not_change_data_frames_and_requires_new_anchor(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("raw.atomdb");
    let mut db=Db::create_encrypted_rotatable(&p,4096,OLD,Some(&KEY)).unwrap();
    db.put(1,"မြန်မာ".as_bytes()).unwrap();
    db.put(2,&vec![4;20000]).unwrap();
    let before_anchor=db.capture_rollback_anchor().unwrap();
    let data_gen=db.stats().unwrap().generation;drop(db);
    let before=fs::read(&p).unwrap();
    assert_eq!(&before[..8],b"ATOMENC2");
    assert!(Db::open(&p).is_err());
    let mut db=Db::open_encrypted(&p,OLD,Some(&KEY)).unwrap();
    let initial=db.credential_status().unwrap().unwrap();assert_eq!(initial.generation,0);assert!(initial.redundant);
    assert!(db.rotate_credentials(b"",None).is_err());assert_eq!(db.get(2).unwrap().unwrap(),vec![4;20000]);
    let result=db.rotate_credentials(NEW,Some(&NEW_KEY)).unwrap();
    assert_eq!(result.generation,1);assert!(result.redundant);
    assert_eq!(db.stats().unwrap().generation,data_gen);
    assert_eq!(db.get(2).unwrap().unwrap(),vec![4;20000]);
    assert!(db.verify_rollback_anchor(&before_anchor).is_err());
    let after_anchor=db.capture_rollback_anchor().unwrap();
    assert_eq!(after_anchor.identity(),before_anchor.identity());
    drop(db);let after=fs::read(&p).unwrap();
    assert_ne!(&after[..4096],&before[..4096]);
    assert_eq!(&after[4096..],&before[4096..]); // no data/superblock rewrite
    for slot in [0,2048]{
        assert_eq!(&before[slot+16..slot+32],&after[slot+16..slot+32]);
        assert_ne!(&before[slot+40..slot+80],&after[slot+40..slot+80]);
        assert_ne!(&before[slot+128..slot+152],&after[slot+128..slot+152]);
    }
    assert!(Db::open_encrypted(&p,OLD,Some(&KEY)).is_err());
    assert!(Db::open_encrypted(&p,NEW,Some(&KEY)).is_err());
    assert!(Db::open_encrypted(&p,NEW,None).is_err());
    let mut db=Db::open_encrypted_anchored(&p,NEW,Some(&NEW_KEY),&after_anchor).unwrap();
    assert_eq!(db.get(1).unwrap().unwrap(),"မြန်မာ".as_bytes());
    assert_eq!(db.check().unwrap(),2);drop(db);
    // Old copied credential wrapper still exposes unchanged data key. This
    // demonstrates why rewrap is not full data-key rotation or secure erase.
    let mut replay=after.clone();replay[..4096].copy_from_slice(&before[..4096]);fs::write(&p,&replay).unwrap();
    let mut old=Db::open_encrypted(&p,OLD,Some(&KEY)).unwrap();assert_eq!(old.check().unwrap(),2);drop(old);
    assert!(Db::open_encrypted_anchored(&p,OLD,Some(&KEY),&after_anchor).is_err());
    fs::write(&p,&after).unwrap();
    let mut db=Db::open_encrypted(&p,NEW,Some(&NEW_KEY)).unwrap();
    let remove_key=db.rotate_credentials(DEST,None).unwrap();assert_eq!(remove_key.generation,2);drop(db);
    assert!(Db::open_encrypted(&p,NEW,Some(&NEW_KEY)).is_err());
    assert_eq!(Db::open_encrypted(&p,DEST,None).unwrap().check().unwrap(),2);
}

#[test]
fn v1_migration_rotatable_relational_index_and_snapshot_live_rewrap(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("v1.atomdb");let dest=d.path().join("v2.atomdb");
    let mut old=RelDb::create_encrypted(&p,8192,OLD,None).unwrap();
    sql::execute_script(&mut old,"CREATE TABLE words (id UNSIGNED PRIMARY KEY, word TEXT); INSERT INTO words VALUES (1,'မြန်မာ'),(2,'မြန်မာ'); CREATE INDEX ix_word ON words(word);",|_|Ok(())).unwrap();
    assert!(old.credential_status().unwrap().is_none());assert!(old.rotate_credentials(NEW,None).is_err());
    compact::encrypted_relational_rotatable(&mut old,&dest,NEW,None).unwrap();assert_eq!(old.check().unwrap(),(1,2));drop(old);
    let mut new=RelDb::open_encrypted(&dest,NEW,None).unwrap();
    assert_eq!(new.credential_status().unwrap().unwrap().generation,0);
    sql::execute_script(&mut new,"INSERT INTO words VALUES(3,'မြန်မာ')",|_|Ok(())).unwrap();
    let status=new.rotate_credentials(DEST,Some(&NEW_KEY)).unwrap();assert_eq!(status.generation,1);
    let mut ids=vec![];
    new.scan_text_eq("words","word",&Value::Text("မြန်မာ".into()),|r|{ids.push(r.id);Ok(true)}).unwrap();
    assert_eq!(ids,vec![1,2,3]);drop(new);
    assert!(RelDb::open_encrypted(&dest,NEW,None).is_err());
    assert_eq!(RelDb::open_encrypted(&dest,DEST,Some(&NEW_KEY)).unwrap().check().unwrap(),(1,3));
    assert_eq!(RelDb::open_encrypted(&p,OLD,None).unwrap().check().unwrap(),(1,2));
    let raw=d.path().join("shared.atomdb");
    let db=SharedDb::new(Db::create_encrypted_rotatable(&raw,4096,OLD,None).unwrap()).unwrap();
    db.put(1,b"before").unwrap();let snap=db.snapshot().unwrap();
    db.rotate_credentials(NEW,None).unwrap();db.put(1,b"after").unwrap();
    assert_eq!(snap.get(1).unwrap().unwrap(),b"before");assert_eq!(db.get(1).unwrap().unwrap(),b"after");
    drop(snap);drop(db);assert!(Db::open_encrypted(&raw,OLD,None).is_err());
    assert_eq!(Db::open_encrypted(&raw,NEW,None).unwrap().get(1).unwrap().unwrap(),b"after");
}

#[test]
fn explicit_torn_slot_recovery_is_read_only_new_identity(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("torn.atomdb");let out=d.path().join("recovered.atomdb");
    let mut db=Db::create_encrypted_rotatable(&p,4096,OLD,None).unwrap();
    db.put(1,b"secret fixture").unwrap();let data=db.stats().unwrap().generation;
    db.rotate_credentials(NEW,None).unwrap();drop(db);
    let mut torn=fs::read(&p).unwrap();torn[100]^=1;fs::write(&p,&torn).unwrap();
    assert!(Db::open_encrypted(&p,NEW,None).is_err());
    assert!(Db::open_encrypted(&p,OLD,None).is_err());
    let slots=rotation::inspect_slots(&p,NEW,None).unwrap();
    assert!(slots[0].is_none());assert_eq!(slots[1].unwrap().generation,1);
    assert!(rotation::recover_raw(&p,&out,0,1,data,NEW,None,DEST,None).is_err());assert!(!out.exists());
    assert!(rotation::recover_raw(&p,&out,1,0,data,NEW,None,DEST,None).is_err());assert!(!out.exists());
    let r=rotation::recover_raw(&p,&out,1,1,data,NEW,None,DEST,None).unwrap();
    assert!(r.possible_later_loss);assert_eq!(r.copy.records,1);
    let mut db=Db::open_encrypted(&out,DEST,None).unwrap();
    assert_eq!(db.credential_status().unwrap().unwrap().generation,0);
    assert_eq!(db.get(1).unwrap().unwrap(),b"secret fixture");drop(db);
    let fresh=fs::read(&out).unwrap();assert_ne!(&fresh[16..32],&torn[16..32]);
    assert!(rotation::recover_raw(&p,&out,1,1,data,NEW,None,DEST,None).is_err());
    assert!(rotation::recover_raw(&p,&p,1,1,data,NEW,None,DEST,None).is_err());
    assert_eq!(fs::read(&p).unwrap(),torn);
}

#[test]
fn rotatable_backup_restore_journal_compatibility_and_raw_v1_migration(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("legacy.atomdb");let v2=d.path().join("rotatable.atomdb");
    let mut old=Db::create_encrypted(&p,4096,OLD,None).unwrap();old.put(1,b"legacy").unwrap();
    assert!(old.rotate_credentials(NEW,None).is_err());
    let orphan=atomdb::journal::sidecar_path(&v2).unwrap();
    fs::write(&orphan,b"orphaned intent fixture").unwrap();
    assert!(compact::encrypted_raw_rotatable(&mut old,&v2,NEW,Some(&KEY)).is_err());
    assert!(!v2.exists());assert_eq!(fs::read(&orphan).unwrap(),b"orphaned intent fixture");
    fs::remove_file(&orphan).unwrap();
    compact::encrypted_raw_rotatable(&mut old,&v2,NEW,Some(&KEY)).unwrap();
    assert_eq!(old.check().unwrap(),1);drop(old);
    let mut db=Db::open_encrypted(&v2,NEW,Some(&KEY)).unwrap();
    db.rotate_credentials(DEST,None).unwrap();drop(db);
    #[cfg(unix)]{
        let mut writer=atomdb::journal::JournalDb::open(&v2,DEST,None).unwrap();
        writer.put(2,b"journaled").unwrap();assert_eq!(writer.check().unwrap(),2);drop(writer);
        assert!(!atomdb::journal::sidecar_path(&v2).unwrap().exists());
    }
    let mut db=Db::open_encrypted(&v2,DEST,None).unwrap();
    assert_eq!(db.get(1).unwrap().unwrap(),b"legacy");
    let count=db.check().unwrap();
    let backup=d.path().join("archive.atombak");let restored=d.path().join("restored.atomdb");
    atomdb::backup::raw(&mut db,&backup,OLD,Some(&KEY)).unwrap();
    atomdb::backup::restore_encrypted(&backup,&restored,OLD,Some(&KEY),NEW,None).unwrap();
    assert_eq!(db.check().unwrap(),count);let mut restored=Db::open_encrypted(&restored,NEW,None).unwrap();
    assert_eq!(restored.check().unwrap(),count);assert_eq!(restored.get(1).unwrap().unwrap(),b"legacy");
    assert_eq!(restored.credential_status().unwrap(),None); // legacy restore default unchanged
}


#[test]
fn explicit_relational_slot_salvage_preserves_indexes(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("torn-rel.atomdb");let out=d.path().join("recovered-rel.atomdb");
    let mut db=RelDb::create_encrypted_rotatable(&p,8192,OLD,None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE words (id UNSIGNED PRIMARY KEY, word TEXT); INSERT INTO words VALUES(1,'မြန်မာ'),(2,'မြန်မာ'); CREATE INDEX ix_word ON words(word);",|_|Ok(())).unwrap();
    let generation=db.stats().unwrap().generation;db.rotate_credentials(NEW,None).unwrap();drop(db);
    let mut torn=fs::read(&p).unwrap();torn[2048+2033]^=1;fs::write(&p,&torn).unwrap();
    assert!(RelDb::open_encrypted(&p,NEW,None).is_err());
    let candidates=rotation::inspect_slots(&p,NEW,None).unwrap();
    assert_eq!(candidates[0].unwrap().mode,2);assert!(candidates[1].is_none());
    assert!(rotation::recover_raw(&p,&out,0,1,generation,NEW,None,DEST,None).is_err());assert!(!out.exists());
    let r=rotation::recover_relational(&p,&out,0,1,generation,NEW,None,DEST,None).unwrap();
    assert_eq!(r.copy.tables,1);assert_eq!(r.copy.records,2);
    let mut db=RelDb::open_encrypted(&out,DEST,None).unwrap();let mut found=vec![];
    db.scan_text_eq("words","word",&Value::Text("မြန်မာ".into()),|row|{found.push(row.id);Ok(true)}).unwrap();
    assert_eq!(found,vec![1,2]);assert_eq!(db.check().unwrap(),(1,2));drop(db);
    assert_eq!(fs::read(&p).unwrap(),torn);
}
