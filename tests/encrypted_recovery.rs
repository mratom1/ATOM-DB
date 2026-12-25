use atomdb::{Db, relational::RelDb, recovery::{self,DatabaseMode,HeaderStatus}, sql};
use std::{fs,path::Path};
const PW:&[u8]=b"source test credential";
const DEST:&[u8]=b"destination test credential";
const KEY:[u8;32]=[22;32];
const DEST_KEY:[u8;32]=[33;32];
const ENVELOPE:usize=4096;
const FRAME:usize=4136;
const PAGE_BASE:usize=ENVELOPE+2*FRAME;
fn raw_two(p:&Path){
    let mut db=Db::create_encrypted(p,4096,PW,Some(&KEY)).unwrap();
    db.put(1,b"first").unwrap();assert_eq!(db.stats().unwrap().generation,1);
    db.put(2,b"second").unwrap();assert_eq!(db.stats().unwrap().generation,2);
}
fn damage_slot(p:&Path,slot:usize)->Vec<u8>{
    let mut bytes=fs::read(p).unwrap();bytes[ENVELOPE+slot*FRAME+24+100]^=1;fs::write(p,&bytes).unwrap();bytes
}
#[test]
fn damaged_latest_requires_explicit_older_selection_and_never_mutates_source(){
    let dir=tempfile::tempdir().unwrap();
    let p=dir.path().join("damaged.atomdb");let out=dir.path().join("recovered.atomdb");
    raw_two(&p);
    let damaged=damage_slot(&p,0);
    assert!(Db::open_encrypted(&p,PW,Some(&KEY)).is_err());
    let report=recovery::inspect(&p,DatabaseMode::Raw,PW,Some(&KEY)).unwrap();
    assert_eq!(report.headers[0].status,HeaderStatus::UnreadableOrUnauthenticated);
    assert_eq!(report.headers[0].generation,None);
    assert_eq!(report.headers[1].status,HeaderStatus::Candidate);
    assert_eq!(report.headers[1].generation,Some(1));
    assert!(recovery::raw(&p,&out,2,PW,Some(&KEY),DEST,Some(&DEST_KEY)).is_err());
    assert!(!out.exists());
    let report=recovery::raw(&p,&out,1,PW,Some(&KEY),DEST,Some(&DEST_KEY)).unwrap();
    assert_eq!(report.selected_generation,1);
    assert!(report.possible_later_commit_loss);
    assert_eq!(report.copy.records,1);
    assert_eq!(fs::read(&p).unwrap(),damaged);
    assert!(Db::open_encrypted(&out,PW,Some(&KEY)).is_err());
    let mut db=Db::open_encrypted(&out,DEST,Some(&DEST_KEY)).unwrap();
    assert_eq!(db.get(1).unwrap().unwrap(),b"first");
    assert!(db.get(2).unwrap().is_none());
    drop(db);
    let before=fs::read(&out).unwrap();
    assert_ne!(&before[16..48],&damaged[16..48]); // independent salt, identity
    assert!(recovery::raw(&p,&out,1,PW,Some(&KEY),DEST,None).is_err());
    assert!(recovery::raw(&p,&p,1,PW,Some(&KEY),DEST,None).is_err());
    assert_eq!(fs::read(&out).unwrap(),before);
    assert_eq!(fs::read(&p).unwrap(),damaged);
}
#[test]
fn damaged_older_header_allows_selected_latest_generation(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("damaged.atomdb");let out=dir.path().join("latest.atomdb");
    raw_two(&p);
    let damaged=damage_slot(&p,1);
    assert!(Db::open_encrypted(&p,PW,Some(&KEY)).is_err());
    assert!(recovery::inspect(&p,DatabaseMode::Raw,b"wrong",Some(&KEY)).is_err());
    assert!(recovery::inspect(&p,DatabaseMode::Raw,PW,None).is_err());
    assert!(recovery::inspect(&p,DatabaseMode::Relational,PW,Some(&KEY)).is_err());
    let report=recovery::raw(&p,&out,2,PW,Some(&KEY),DEST,None).unwrap();
    assert_eq!(report.selected_generation,2);assert!(report.possible_later_commit_loss);
    assert_eq!(report.copy.records,2);
    let mut db=Db::open_encrypted(&out,DEST,None).unwrap();
    assert_eq!(db.get(1).unwrap().unwrap(),b"first");
    assert_eq!(db.get(2).unwrap().unwrap(),b"second");
    drop(db);assert_eq!(fs::read(&p).unwrap(),damaged);
}
#[test]
fn healthy_headers_never_select_older_generation_implicitly(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("healthy.atomdb");let old=dir.path().join("old.atomdb");let latest=dir.path().join("latest.atomdb");
    raw_two(&p);let before=fs::read(&p).unwrap();
    let inspect=recovery::inspect(&p,DatabaseMode::Raw,PW,Some(&KEY)).unwrap();
    assert_eq!(inspect.headers[0].generation,Some(2));
    assert_eq!(inspect.headers[1].generation,Some(1));
    assert!(inspect.headers.iter().all(|h|h.status==HeaderStatus::Candidate));
    let report=recovery::raw(&p,&old,1,PW,Some(&KEY),DEST,None).unwrap();
    assert!(report.possible_later_commit_loss);assert_eq!(report.copy.records,1);
    let report=recovery::raw(&p,&latest,2,PW,Some(&KEY),DEST,None).unwrap();
    assert!(!report.possible_later_commit_loss);assert_eq!(report.copy.records,2);
    assert_eq!(fs::read(&p).unwrap(),before);
    // Read-only inspection still requires the same exclusive lock.
    let db=Db::open_encrypted(&p,PW,Some(&KEY)).unwrap();
    assert!(recovery::inspect(&p,DatabaseMode::Raw,PW,Some(&KEY)).is_err());drop(db);
}
#[test]
fn truncated_committed_page_excludes_latest_and_empty_single_slot_can_recover(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("truncated.atomdb");let out=dir.path().join("old.atomdb");
    raw_two(&p);
    let mut original=fs::read(&p).unwrap();original.pop();fs::write(&p,&original).unwrap();
    assert!(Db::open_encrypted(&p,PW,Some(&KEY)).is_err());
    let inspection=recovery::inspect(&p,DatabaseMode::Raw,PW,Some(&KEY)).unwrap();
    assert_eq!(inspection.headers[0].generation,Some(2));assert_eq!(inspection.headers[0].status,HeaderStatus::TruncatedCommittedData);
    assert_eq!(inspection.headers[1].status,HeaderStatus::Candidate);
    assert!(recovery::raw(&p,&out,2,PW,Some(&KEY),DEST,None).is_err());
    recovery::raw(&p,&out,1,PW,Some(&KEY),DEST,None).unwrap();
    assert_eq!(Db::open_encrypted(&out,DEST,None).unwrap().check().unwrap(),1);
    assert_eq!(fs::read(&p).unwrap(),original);
    let empty=dir.path().join("empty.atomdb");let recovered=dir.path().join("recovered-empty.atomdb");
    drop(Db::create_encrypted(&empty,4096,PW,None).unwrap());
    let mut bytes=fs::read(&empty).unwrap();bytes.truncate(ENVELOPE+FRAME);fs::write(&empty,&bytes).unwrap();
    assert!(Db::open_encrypted(&empty,PW,None).is_err());
    let inspect=recovery::inspect(&empty,DatabaseMode::Raw,PW,None).unwrap();
    assert_eq!(inspect.headers[0].generation,Some(0));assert_eq!(inspect.headers[0].status,HeaderStatus::Candidate);
    assert_eq!(inspect.headers[1].status,HeaderStatus::UnreadableOrUnauthenticated);
    let report=recovery::raw(&empty,&recovered,0,PW,None,DEST,None).unwrap();
    assert_eq!(report.copy.records,0);assert!(report.possible_later_commit_loss);
    assert_eq!(Db::open_encrypted(&recovered,DEST,None).unwrap().check().unwrap(),0);
    assert_eq!(fs::read(&empty).unwrap(),bytes);
}
#[test]
fn metadata_candidate_with_reachable_authentication_failure_cannot_recover(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("damaged.atomdb");let out=dir.path().join("no.atomdb");
    let mut db=Db::create_encrypted(&p,4096,PW,None).unwrap();
    db.put(1,&vec![5;10000]).unwrap();drop(db);
    let mut bytes=fs::read(&p).unwrap();bytes[PAGE_BASE+24+99]^=1;fs::write(&p,&bytes).unwrap();
    let inspect=recovery::inspect(&p,DatabaseMode::Raw,PW,None).unwrap();
    assert_eq!(inspect.headers[1].status,HeaderStatus::Candidate);
    assert!(recovery::raw(&p,&out,1,PW,None,DEST,None).is_err());
    assert!(!out.exists());assert_eq!(fs::read(&p).unwrap(),bytes);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(),1);
}
#[test]
fn relational_recovery_preserves_selected_catalog_tables_schema_and_rows(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("rel.atomdb");let out=dir.path().join("rel-recovery.atomdb");
    let mut db=RelDb::create_encrypted(&p,8192,PW,Some(&KEY)).unwrap();
    sql::execute_script(&mut db,"BEGIN; CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL); CREATE TABLE empty (id INTEGER PRIMARY KEY, label TEXT); INSERT INTO notes VALUES (1,'မြန်မာ'); COMMIT;",|_|Ok(())).unwrap();
    let notes=db.table("notes").unwrap();let empty=db.table("empty").unwrap();let row=db.get("notes",1).unwrap();
    assert_eq!(db.stats().unwrap().generation,1);
    sql::execute_script(&mut db,"BEGIN; UPDATE notes SET body='changed' WHERE id=1; CREATE TABLE later (id INTEGER PRIMARY KEY, x TEXT); COMMIT;",|_|Ok(())).unwrap();
    assert_eq!(db.stats().unwrap().generation,2);drop(db);
    let damaged=damage_slot(&p,0);
    assert!(RelDb::open_encrypted(&p,PW,Some(&KEY)).is_err());
    let report=recovery::relational(&p,&out,1,PW,Some(&KEY),DEST,Some(&DEST_KEY)).unwrap();
    assert_eq!((report.copy.tables,report.copy.records),(2,1));assert!(report.possible_later_commit_loss);
    let mut db=RelDb::open_encrypted(&out,DEST,Some(&DEST_KEY)).unwrap();
    assert_eq!(db.check().unwrap(),(2,1));
    let n=db.table("notes").unwrap();let e=db.table("empty").unwrap();
    assert_eq!((n.id,n.name,n.schema,n.rows),(notes.id,notes.name,notes.schema,notes.rows));
    assert_eq!((e.id,e.name,e.schema,e.rows),(empty.id,empty.name,empty.schema,empty.rows));
    assert_eq!(db.get("notes",1).unwrap(),row);
    assert!(db.table("later").is_err());drop(db);
    assert_eq!(fs::read(&p).unwrap(),damaged);
}
