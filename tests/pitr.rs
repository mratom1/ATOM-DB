#![cfg(unix)]
use atomdb::{Db,Error,journal::JournalDb,pitr::{self,PitrCheckpoint},relational::{RelDb,Row,TableInfo,Value},sql};
use std::{fs,path::Path,os::unix::fs::DirBuilderExt};

const KEY:&[u8;32]=&[0x7c;32];
const DB_PW:&[u8]=b"fixture native database secret";
const DEST_PW:&[u8]=b"fixture new PITR destination secret";
const DEST_KEY:&[u8;32]=&[0x2d;32];

fn copy_dir(source:&Path,destination:&Path){
    fs::DirBuilder::new().mode(0o700).create(destination).unwrap();
    for e in fs::read_dir(source).unwrap(){let e=e.unwrap();fs::copy(e.path(),destination.join(e.file_name())).unwrap();}
}
fn raw_value(db:&mut Db,key:u64,expected:Option<&[u8]>){assert_eq!(db.get(key).unwrap().as_deref(),expected);}

#[test]
fn raw_archive_independent_recovery_multiple_generations_tamper_fork_and_persistent_association(){
    let d=tempfile::tempdir().unwrap();let source=d.path().join("source");let archive=d.path().join("archive");
    let huge=b"ARCHIVE-SECRET-BLOB-ONLY-INSIDE-AEAD-CHUNKS".repeat(40_000);
    let mut w=JournalDb::create(&source,4096,DB_PW,None).unwrap();
    w.write(|t|{t.put(1,b"base-value")?;t.put(2,&huge)?;t.put(3,b"delete-me")?;Ok(())}).unwrap();
    let base=pitr::create_raw_archive(&mut w,&archive,KEY).unwrap();assert_eq!(base.generation,1);
    assert_eq!(PitrCheckpoint::from_bytes(&base.to_bytes()).unwrap(),base);
    let mut bad_cp=base.to_bytes();bad_cp[0]^=1;assert!(PitrCheckpoint::from_bytes(&bad_cp).is_err());
    assert_eq!(pitr::raw_checkpoint(&w).unwrap(),base);
    assert!(pitr::inspect(&archive,KEY,None).is_err(),"archive lock must exclude competing inspector while attached");
    drop(w);
    let fork_source=d.path().join("fork-source");fs::copy(&source,&fork_source).unwrap();
    fs::copy(atomdb::journal::pitr_association_path(&source).unwrap(),atomdb::journal::pitr_association_path(&fork_source).unwrap()).unwrap();
    let fork_archive=d.path().join("fork-archive");copy_dir(&archive,&fork_archive);
    let older=d.path().join("older");copy_dir(&archive,&older);
    assert!(JournalDb::open(&source,DB_PW,None).is_err());
    assert!(Db::open_encrypted(&source,DB_PW,None).is_err());
    let mut w=pitr::open_raw_database(&source,DB_PW,None,&archive,KEY,Some(base)).unwrap();
    assert_eq!(pitr::raw_checkpoint(&w).unwrap(),base);
    w.write(|t|{t.put(1,b"main-value")?;t.delete(3)?;t.put(4,b"new fourth")?;Ok(())}).unwrap();
    let main=pitr::raw_checkpoint(&w).unwrap();assert_eq!(main.generation,2);
    let main_pages=w.stats().unwrap().page_count;
    // A closure error may leave uncommitted physical pages; it must not append
    // an archive segment or advance logical generation.
    assert!(w.write(|t|{t.put(99,&huge)?;Err::<(),_>(Error::Invalid("rollback fixture"))}).is_err());
    assert_eq!(pitr::raw_checkpoint(&w).unwrap(),main);assert!(w.get(99).unwrap().is_none());
    w.write(|t|{t.delete(2)?;t.put(5,b"fifth")?;Ok(())}).unwrap();
    let head=pitr::raw_checkpoint(&w).unwrap();assert_eq!(head.generation,3);drop(w);
    let info=pitr::inspect(&archive,KEY,Some(main)).unwrap();
    assert_eq!((info.base_generation,info.head,info.segments),(base.generation,head,3));
    assert!(pitr::inspect(&archive,&[0x19;32],None).is_err());
    assert_eq!(pitr::inspect(&older,KEY,None).unwrap().head,base);
    assert!(pitr::inspect(&older,KEY,Some(head)).is_err());
    // Same native database ID/generation on a different genuine COW branch.
    let mut f=pitr::open_raw_database(&fork_source,DB_PW,None,&fork_archive,KEY,Some(base)).unwrap();
    f.write(|t|{t.put(1,b"fork-value")?;t.delete(3)?;t.put(4,b"new fourth")?;Ok(())}).unwrap();
    let fork=pitr::raw_checkpoint(&f).unwrap();assert_eq!(fork.generation,main.generation);
    assert_eq!(f.stats().unwrap().page_count,main_pages);
    assert_ne!(fork.segment_digest,main.segment_digest);drop(f);
    assert!(pitr::inspect(&fork_archive,KEY,Some(main)).is_err());
    // A mismatched archive and normal modern writer are denied.
    assert!(pitr::open_raw_database(&fork_source,DB_PW,None,&archive,KEY,None).is_err());
    assert!(JournalDb::open(&source,DB_PW,None).is_err());
    let marker=atomdb::journal::pitr_association_path(&source).unwrap();
    let authentic_marker=fs::read(&marker).unwrap();
    let mut corrupted=authentic_marker.clone();corrupted[90]^=1;fs::write(&marker,&corrupted).unwrap();
    assert!(pitr::open_raw_database(&source,DB_PW,None,&archive,KEY,None).is_err());
    assert!(Db::open_encrypted(&source,DB_PW,None).is_err());
    fs::write(&marker,&authentic_marker).unwrap();
    // A deliberate unaffiliated file copy is outside this sidecar guard.
    let manual=d.path().join("manual-copy");fs::copy(&source,&manual).unwrap();
    let mut legacy=JournalDb::open(&manual,DB_PW,None).unwrap();legacy.put(6,b"outside archive").unwrap();drop(legacy);
    assert!(pitr::open_raw_database(&manual,DB_PW,None,&archive,KEY,Some(head)).is_err());
    let archive_alias=d.path().join("archive-alias");std::os::unix::fs::symlink(&archive,&archive_alias).unwrap();
    for destination in [archive.join("forbidden"),archive_alias.join("forbidden")]{
        assert!(pitr::recover(&archive,&destination,head.generation,KEY,None,DEST_PW,None).is_err());assert!(!destination.exists());
    }
    let source_bytes=fs::read(&source).unwrap();let held=d.path().join("source-offline");
    fs::rename(&source,&held).unwrap();assert!(!source.exists());
    fs::rename(&marker,atomdb::journal::pitr_association_path(&held).unwrap()).unwrap();
    for (cp,n) in [(base,3),(main,3),(head,3)]{
        let dest=d.path().join(format!("restore-{}",cp.generation));
        let report=pitr::recover(&archive,&dest,cp.generation,KEY,Some(head),DEST_PW,Some(DEST_KEY)).unwrap();
        assert_eq!(report.selected,cp);assert_eq!(report.archive_head,head);assert_eq!(report.records,n);assert_eq!(report.tables,0);
        assert_ne!(report.destination_identity,cp.database_identity);assert!(Db::open_encrypted(&dest,DB_PW,None).is_err());
        let mut db=Db::open_encrypted(&dest,DEST_PW,Some(DEST_KEY)).unwrap();assert_eq!(db.stats().unwrap().generation,cp.generation);assert_eq!(db.check().unwrap(),n);
        match cp.generation{
            1=>{raw_value(&mut db,1,Some(b"base-value"));raw_value(&mut db,2,Some(&huge));raw_value(&mut db,3,Some(b"delete-me"));raw_value(&mut db,4,None);},
            2=>{raw_value(&mut db,1,Some(b"main-value"));raw_value(&mut db,2,Some(&huge));raw_value(&mut db,3,None);raw_value(&mut db,4,Some(b"new fourth"));},
            3=>{raw_value(&mut db,1,Some(b"main-value"));raw_value(&mut db,2,None);raw_value(&mut db,4,Some(b"new fourth"));raw_value(&mut db,5,Some(b"fifth"));},
            _=>panic!("unexpected generation"),
        }
        raw_value(&mut db,99,None);raw_value(&mut db,6,None);drop(db);
        let before=fs::read(&dest).unwrap();assert!(pitr::recover(&archive,&dest,cp.generation,KEY,Some(head),DEST_PW,Some(DEST_KEY)).is_err());assert_eq!(fs::read(&dest).unwrap(),before);
    }
    assert_eq!(fs::read(&held).unwrap(),source_bytes);
    assert!(pitr::recover(&archive,d.path().join("unavailable"),4,KEY,Some(head),DEST_PW,None).is_err());
    assert!(!d.path().join("unavailable").exists());
    // MAC corruption, truncation and gaps fail even without trusted checkpoint.
    for mode in ["tampered","truncated","gap"]{
        let copy=d.path().join(mode);copy_dir(&archive,&copy);
        let target=copy.join(format!("generation-{:020}.pitr",main.generation));
        match mode{
            "tampered"=>{let mut b=fs::read(&target).unwrap();b[250]^=1;fs::write(&target,&b).unwrap();},
            "truncated"=>fs::write(&target,b"truncated fixture").unwrap(),
            _=>fs::remove_file(&target).unwrap(),
        }
        assert!(pitr::inspect(&copy,KEY,None).is_err());
        let dest=d.path().join(format!("denied-{mode}"));assert!(pitr::recover(&copy,&dest,base.generation,KEY,None,DEST_PW,None).is_err());assert!(!dest.exists());
    }
    let archive_bytes=fs::read(archive.join("base.pitr")).unwrap();
    assert!(!archive_bytes.windows(40).any(|b|b==&huge[..40]));
}
#[test]
fn empty_base_and_deleted_last_row_are_authentic_and_recoverable(){
    let d=tempfile::tempdir().unwrap();let path=d.path().join("source");let archive=d.path().join("archive");
    let mut raw=JournalDb::create(&path,4096,DB_PW,None).unwrap();let zero=pitr::create_raw_archive(&mut raw,&archive,KEY).unwrap();assert_eq!(zero.generation,0);
    raw.put(9,b"one").unwrap();let one=pitr::raw_checkpoint(&raw).unwrap();let pages=raw.stats().unwrap().page_count;
    assert!(raw.delete(9).unwrap());let two=pitr::raw_checkpoint(&raw).unwrap();assert_eq!(two.generation,2);
    assert!(raw.stats().unwrap().page_count>=pages);drop(raw);
    assert_eq!(pitr::inspect(&archive,KEY,Some(zero)).unwrap().segments,3);
    for (point,value,count) in [(zero,None,0),(one,Some(&b"one"[..]),1),(two,None,0)]{
        let dest=d.path().join(format!("g{}",point.generation));let r=pitr::recover(&archive,&dest,point.generation,KEY,Some(two),DEST_PW,None).unwrap();
        assert_eq!(r.records,count);let mut db=Db::open_encrypted(&dest,DEST_PW,None).unwrap();raw_value(&mut db,9,value);assert_eq!(db.check().unwrap(),count);
    }
}

fn query(db:&mut RelDb,q:&str)->Vec<Vec<Value>>{
    let mut rows=vec![];sql::execute_prepared(db,q,&[],|e|{if let sql::Event::Row(r)=e{rows.push(r);}Ok(())}).unwrap();rows
}
fn run(db:&mut RelDb,q:&str){sql::execute_script(db,q,|_|Ok(())).unwrap();}
fn capture(db:&mut RelDb)->(Vec<TableInfo>,Vec<(String,Vec<Row>)>){
    let mut tables=Vec::new();db.list_tables(|t|{tables.push(t.clone());Ok(true)}).unwrap();
    let mut rows=Vec::new();for t in &tables{let mut r=Vec::new();db.scan(&t.name,0,u64::MAX,|row|{r.push(row);Ok(true)}).unwrap();rows.push((t.name.clone(),r));}
    (tables,rows)
}
#[test]
fn relational_pitr_preserves_exact_schema_fk_indexes_counters_and_credential_rewrap(){
    let d=tempfile::tempdir().unwrap();let source=d.path().join("rel");let archive=d.path().join("archive");
    // Rotatable native source enables an independent credential/KEK rewrap.
    drop(RelDb::create_encrypted_rotatable(&source,4096,DB_PW,None).unwrap());
    let mut db=RelDb::open_encrypted_journaled(&source,DB_PW,None).unwrap();
    run(&mut db,"CREATE TABLE parent(id UNSIGNED PRIMARY KEY, name TEXT); INSERT INTO parent VALUES(1,'မြန်မာ'); CREATE TABLE child(id UNSIGNED PRIMARY KEY AUTOINCREMENT,pid UNSIGNED DEFAULT 1 REFERENCES parent(id), num INTEGER DEFAULT 7 CHECK(num>=0), label TEXT DEFAULT 'မြန်မာ'); INSERT INTO child(num) VALUES(7),(8); CREATE INDEX ix_fk ON child(pid); CREATE UNIQUE INDEX ix_num ON child(num) INCLUDE(label); CREATE INDEX ix_composite ON child(pid,label); CREATE FULLTEXT INDEX ix_ft ON child(label);");
    let before=pitr::create_relational_archive(&mut db,&archive,KEY).unwrap();let a=capture(&mut db);
    run(&mut db,"ALTER TABLE parent RENAME TO owner; ALTER TABLE child RENAME TO words; ALTER TABLE words RENAME COLUMN label TO title; ALTER TABLE words ADD COLUMN note TEXT NOT NULL DEFAULT 'အသစ်'; UPDATE words SET num=9 WHERE id=1; INSERT INTO words(num,title) VALUES(10,'😀');");
    let middle=pitr::relational_checkpoint(&db).unwrap();let b=capture(&mut db);
    let generation=middle.generation;
    run(&mut db,"BEGIN; INSERT INTO words(num,title) VALUES(11,'rollback'); ROLLBACK;");
    assert_eq!(pitr::relational_checkpoint(&db).unwrap().generation,generation);
    // Archive protects logical pages/metadata under an independent key, so
    // source envelope-only credential rotation does not invalidate the chain.
    let new_pw=b"fixture rewrapped password";
    db.rotate_credentials(new_pw,None).unwrap();assert_eq!(pitr::relational_checkpoint(&db).unwrap(),middle);drop(db);
    assert!(RelDb::open_encrypted_journaled(&source,new_pw,None).is_err());
    let mut db=pitr::open_relational_database(&source,new_pw,None,&archive,KEY,Some(before)).unwrap();
    assert_eq!(pitr::relational_checkpoint(&db).unwrap(),middle);
    assert_eq!(query(&mut db,"SELECT title FROM words WHERE num=10"),vec![vec![Value::Text("😀".into())]]);
    run(&mut db,"DROP TABLE words RESTRICT;");
    let end=pitr::relational_checkpoint(&db).unwrap();let c=capture(&mut db);assert_eq!(db.check().unwrap(),(1,1));drop(db);
    let held=d.path().join("rel-offline");fs::rename(&source,&held).unwrap();
    for (point,expected) in [(before,a),(middle,b),(end,c)]{
        let dest=d.path().join(format!("restore-{}",point.generation));
        let report=pitr::recover(&archive,&dest,point.generation,KEY,Some(end),DEST_PW,Some(DEST_KEY)).unwrap();
        assert_eq!(report.selected,point);assert_eq!(report.format_version,2);
        assert_eq!(report.tables,expected.0.len()as u64);
        let mut r=RelDb::open_encrypted(&dest,DEST_PW,Some(DEST_KEY)).unwrap();assert_eq!(r.stats().unwrap().generation,point.generation);
        assert_eq!(capture(&mut r),expected);
        if point==before{
            assert_eq!(query(&mut r,"SELECT label FROM child WHERE num=7"),vec![vec![Value::Text("မြန်မာ".into())]]);
            assert!(r.table("words").is_err());
            assert!(sql::execute_script(&mut r,"DELETE FROM parent WHERE id=1",|_|Ok(())).is_err());
        }else if point==middle{
            assert_eq!(query(&mut r,"SELECT title,note FROM words WHERE num=10"),vec![vec![Value::Text("😀".into()),Value::Text("အသစ်".into())]]);
            assert_eq!(r.table("words").unwrap().auto_high_water,Some(3));
            assert!(sql::execute_script(&mut r,"INSERT INTO words(pid,num) VALUES(99,11)",|_|Ok(())).is_err());
        }else{
            assert!(r.table("words").is_err());
            assert!(sql::execute_script(&mut r,"CREATE TABLE words(id UNSIGNED PRIMARY KEY,x TEXT)",|_|Ok(())).is_err());
        }
        assert_eq!(r.check().unwrap().1,report.records);
    }
    // Unjournaled handles cannot silently gain archive writer privileges.
    let other=d.path().join("normal");let mut plain_mode=RelDb::create_encrypted(&other,4096,DB_PW,None).unwrap();
    assert!(pitr::create_relational_archive(&mut plain_mode,d.path().join("invalid"),KEY).is_err());
    assert!(plain_mode.stats().is_err());
}
