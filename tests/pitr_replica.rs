#![cfg(unix)]
use atomdb::{Db,journal::JournalDb,pitr::{self,PitrCheckpoint},relational::{RelDb,Value}};
use std::{fs,path::Path};
const KEY:&[u8;32]=&[0x74;32];const PW:&[u8]=b"disposable primary fixture";const OUT:&[u8]=b"disposable replica destination";
const BUDGET:u64=128*1024*1024;
fn committed(d:&Path,key:u64,value:Option<&[u8]>){let mut db=Db::open_encrypted(d,OUT,None).unwrap();assert_eq!(db.get(key).unwrap().as_deref(),value);}
fn copy_archive(a:&Path,b:&Path){
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create(b).unwrap();
    for e in fs::read_dir(a).unwrap(){let e=e.unwrap();if e.file_type().unwrap().is_file(){fs::copy(e.path(),b.join(e.file_name())).unwrap();}}
}
fn cp(db:&JournalDb)->PitrCheckpoint{pitr::raw_checkpoint(db).unwrap()}
#[test]
fn live_bootstrap_incremental_replica_and_exact_independent_restore(){
    let d=tempfile::tempdir().unwrap();let source=d.path().join("source");let arc=d.path().join("archive");let replica=d.path().join("replica");
    let base_bundle=d.path().join("base.bundle");let delta=d.path().join("delta.bundle");let last=d.path().join("last.bundle");
    let mut db=JournalDb::create(&source,4096,PW,None).unwrap();db.put(1,b"base").unwrap();let base=pitr::create_raw_archive(&mut db,&arc,KEY).unwrap();
    assert!(pitr::export_archive_bundle(&arc,&base_bundle,KEY,None,base,BUDGET).is_err()); // live lock held
    let before=fs::read(&source).unwrap();let pack=pitr::export_raw_archive_bundle(&db,&base_bundle,None,base,BUDGET).unwrap();
    assert_eq!(pack.segments,1);assert_eq!(pack.bundle_bytes,fs::metadata(&base_bundle).unwrap().len());assert_eq!(fs::read(&source).unwrap(),before);
    assert_eq!(pitr::import_archive_bundle(&replica,&base_bundle,KEY,None,base,BUDGET).unwrap(),pack);
    assert!(pitr::import_archive_bundle(&replica,&base_bundle,KEY,None,base,BUDGET).is_err());
    db.put(2,"မြန်မာ".as_bytes()).unwrap();let first=cp(&db);
    db.write(|t|{t.put(1,b"changed")?;t.put(u64::MAX,&vec![0x42;2_200_000])?;Ok(())}).unwrap();let middle=cp(&db);
    assert_eq!(pitr::raw_archive_checkpoint_at(&db,first.generation).unwrap(),first);
    assert!(pitr::raw_archive_checkpoint_at(&db,middle.generation+1).is_err());
    let pack=pitr::export_raw_archive_bundle(&db,&delta,Some(base),middle,BUDGET).unwrap();assert_eq!(pack.segments,2);assert_eq!(pack.previous,Some(base));
    assert_eq!(pitr::import_archive_bundle(&replica,&delta,KEY,Some(base),middle,BUDGET).unwrap(),pack);
    assert!(pitr::import_archive_bundle(&replica,&delta,KEY,Some(base),middle,BUDGET).is_err());
    db.delete(1).unwrap();let head=cp(&db);drop(db);
    let before=fs::read(&source).unwrap();
    assert_eq!(pitr::archive_checkpoint_at(&arc,KEY,head,first.generation).unwrap(),first);
    assert!(pitr::export_archive_bundle(&arc,&last,KEY,Some(middle),head,256).is_err());assert!(!last.exists());
    pitr::export_archive_bundle(&arc,&last,KEY,Some(middle),head,BUDGET).unwrap();
    assert!(pitr::export_archive_bundle(&arc,&last,KEY,Some(middle),head,BUDGET).is_err());
    assert!(pitr::export_archive_bundle(&arc,arc.join("invalid"),KEY,Some(middle),head,BUDGET).is_err());
    pitr::import_archive_bundle(&replica,&last,KEY,Some(middle),head,BUDGET).unwrap();
    assert_eq!(pitr::inspect(&replica,KEY,Some(head)).unwrap().head,head);
    assert!(pitr::open_raw_database(&source,PW,None,&replica,KEY,Some(head)).is_err());
    let db=pitr::open_raw_database(&source,PW,None,&arc,KEY,Some(head)).unwrap();drop(db);
    let marker=replica.join("REPLICA.MARKER");
    let authentic=fs::read(&marker).unwrap();let mut bad=authentic.clone();bad[150]^=1;fs::write(&marker,&bad).unwrap();
    assert!(pitr::inspect(&replica,KEY,Some(head)).is_err());fs::write(&marker,&authentic).unwrap();
    assert_eq!(fs::read(&source).unwrap(),before);
    // Remove primary paths from the recovery process's expected locations
    // without modifying contents: the verified replica is independently usable.
    fs::rename(&source,d.path().join("offline-source")).unwrap();fs::rename(&arc,d.path().join("offline-archive")).unwrap();
    for (point,val) in [(base,Some(b"base".as_slice())),(first,Some(b"base".as_slice())),(middle,Some(b"changed".as_slice())),(head,None)]{
        let out=d.path().join(format!("restore-{}",point.generation));
        let r=pitr::recover(&replica,&out,point.generation,KEY,Some(head),OUT,None).unwrap();
        assert_eq!(r.selected,point);committed(&out,1,val);
        if point.generation>=middle.generation{let mut read=Db::open_encrypted(&out,OUT,None).unwrap();assert_eq!(read.get(u64::MAX).unwrap().unwrap(),vec![0x42;2_200_000]);}
    }
}
#[test]
fn wrong_pin_fork_tamper_truncation_and_budget_never_publish(){
    let d=tempfile::tempdir().unwrap();let source=d.path().join("source");let arc=d.path().join("archive");let rep=d.path().join("replica");
    let mut db=JournalDb::create(&source,4096,PW,None).unwrap();db.put(1,b"base").unwrap();let base=pitr::create_raw_archive(&mut db,&arc,KEY).unwrap();
    let boot=d.path().join("boot");pitr::export_raw_archive_bundle(&db,&boot,None,base,BUDGET).unwrap();drop(db);
    pitr::import_archive_bundle(&rep,&boot,KEY,None,base,BUDGET).unwrap();
    let fork=d.path().join("fork");let fork_arc=d.path().join("fork-arc");fs::copy(&source,&fork).unwrap();
    fs::copy(atomdb::journal::pitr_association_path(&source).unwrap(),atomdb::journal::pitr_association_path(&fork).unwrap()).unwrap();copy_archive(&arc,&fork_arc);
    let mut db=pitr::open_raw_database(&source,PW,None,&arc,KEY,Some(base)).unwrap();
    db.put(2,b"legitimate").unwrap();db.put(3,b"second").unwrap();let head=cp(&db);
    let legitimate=d.path().join("legitimate");pitr::export_raw_archive_bundle(&db,&legitimate,Some(base),head,BUDGET).unwrap();drop(db);
    let mut f=pitr::open_raw_database(&fork,PW,None,&fork_arc,KEY,Some(base)).unwrap();f.put(2,b"fork").unwrap();f.put(3,b"fork 2").unwrap();let fork_head=cp(&f);assert_ne!(fork_head,head);
    let fork_bundle=d.path().join("fork-bundle");pitr::export_raw_archive_bundle(&f,&fork_bundle,Some(base),fork_head,BUDGET).unwrap();drop(f);
    assert!(pitr::import_archive_bundle(&rep,&fork_bundle,KEY,Some(base),head,BUDGET).is_err());
    // Forging the untrusted bundle header to the legitimate checkpoint must
    // still fail against the independently authenticated terminal segment.
    let mut forged=fs::read(&fork_bundle).unwrap();forged[144..256].copy_from_slice(&head.to_bytes());fs::write(&fork_bundle,&forged).unwrap();
    assert!(pitr::import_archive_bundle(&rep,&fork_bundle,KEY,Some(base),head,BUDGET).is_err());
    assert!(pitr::import_archive_bundle(&arc,&legitimate,KEY,Some(base),head,BUDGET).is_err());
    let good=fs::read(&legitimate).unwrap();
    let mut tampered=good.clone();let end=tampered.len()-1;tampered[end]^=1;
    let mut trailing=good.clone();trailing.push(1);
    let mut huge=good.clone();huge[256..264].copy_from_slice(&u64::MAX.to_be_bytes());
    for (i,bytes) in [tampered,trailing,good[..good.len()-1].to_vec(),huge].into_iter().enumerate(){
        let invalid=d.path().join(format!("bad-{i}"));fs::write(&invalid,bytes).unwrap();
        // Bundle files contain encrypted data, still must have private mode.
        use std::os::unix::fs::PermissionsExt;fs::set_permissions(&invalid,fs::Permissions::from_mode(0o600)).unwrap();
        assert!(pitr::import_archive_bundle(&rep,&invalid,KEY,Some(base),head,BUDGET).is_err());
        assert_eq!(pitr::inspect(&rep,KEY,Some(base)).unwrap().head,base);
    }
    assert!(pitr::import_archive_bundle(&rep,&legitimate,&[0x99;32],Some(base),head,BUDGET).is_err());
    assert!(pitr::import_archive_bundle(&rep,&legitimate,KEY,Some(base),head,256).is_err());
    let mut wrong=base;wrong.segment_digest[0]^=1;
    assert!(pitr::import_archive_bundle(&rep,&legitimate,KEY,Some(wrong),head,BUDGET).is_err());
    assert_eq!(pitr::inspect(&rep,KEY,Some(base)).unwrap().head,base);
    pitr::import_archive_bundle(&rep,&legitimate,KEY,Some(base),head,BUDGET).unwrap();
    assert_eq!(pitr::inspect(&rep,KEY,Some(head)).unwrap().head,head);
}
#[test]
fn live_relational_replica_preserves_historical_constraints_and_indexes(){
    let d=tempfile::tempdir().unwrap();let source=d.path().join("rel");let arc=d.path().join("archive");let replica=d.path().join("replica");let bundle=d.path().join("bundle");
    let mut db=RelDb::create_encrypted_journaled(&source,4096,PW,None).unwrap();
    atomdb::sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT); CREATE UNIQUE INDEX ix ON t(v); INSERT INTO t VALUES(1,'old')",|_|Ok(())).unwrap();
    let base=pitr::create_relational_archive(&mut db,&arc,KEY).unwrap();
    atomdb::sql::execute_script(&mut db,"INSERT INTO t VALUES(2,'မြန်မာ'); ALTER TABLE t ADD COLUMN extra TEXT DEFAULT 'x'",|_|Ok(())).unwrap();
    let target=pitr::relational_checkpoint(&db).unwrap();
    let report=pitr::export_relational_archive_bundle(&db,&bundle,None,target,BUDGET).unwrap();assert!(report.segments>=2);
    let before=fs::read(&source).unwrap();pitr::import_archive_bundle(&replica,&bundle,KEY,None,target,BUDGET).unwrap();
    assert_eq!(fs::read(&source).unwrap(),before);drop(db);
    let out=d.path().join("recovered");pitr::recover(&replica,&out,target.generation,KEY,Some(target),OUT,None).unwrap();
    let mut rel=RelDb::open_encrypted(&out,OUT,None).unwrap();assert_eq!(rel.check().unwrap(),(1,2));
    assert_eq!(rel.get("t",2).unwrap().unwrap().values,vec![Value::Text("မြန်မာ".into()),Value::Text("x".into())]);
    assert!(atomdb::sql::execute_script(&mut rel,"INSERT INTO t VALUES(3,'old','x')",|_|Ok(())).is_err());
    let old=d.path().join("old");pitr::recover(&replica,&old,base.generation,KEY,Some(target),OUT,None).unwrap();
    let mut rel=RelDb::open_encrypted(&old,OUT,None).unwrap();assert_eq!(rel.check().unwrap(),(1,1));assert_eq!(rel.get("t",1).unwrap().unwrap().values,vec![Value::Text("old".into())]);
}
