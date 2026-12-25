use atomdb::{Db, backup, relational::RelDb, sql::execute_script};
use std::{fs, io::Write};

const PW: &[u8] = b"fixture-only-password";
const KEY: [u8;32] = [73;32];

#[test]
fn authenticated_raw_roundtrip_and_credential_failure() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("source.atomdb");
    let out = dir.path().join("backup.atomenc");
    let restored = dir.path().join("restored.atomdb");
    let mut db = Db::create(&src,4096).unwrap();
    let mut data = vec![0; 1_300_000];
    for (i,a) in data.iter_mut().enumerate() { *a = (i % 251) as u8; }
    db.put(42,&data).unwrap();
    db.put(99,b"not plaintext in archive -- unique marker").unwrap();
    let report = backup::raw(&mut db,&out,PW,Some(&KEY)).unwrap();
    assert_eq!(report.records,2);
    assert_eq!(backup::verify(&out,PW,Some(&KEY)).unwrap(),(1,report.database_bytes));
    assert!(!fs::read(&out).unwrap().windows(41).any(|w|w==b"not plaintext in archive -- unique marker"));
    assert!(backup::restore(&out,&restored,b"wrong",Some(&KEY)).is_err());
    assert!(!restored.exists());
    assert!(backup::restore(&out,&restored,PW,Some(&[45;32])).is_err());
    assert!(!restored.exists());
    assert!(backup::restore(&out,&restored,PW,None).is_err());
    assert!(!restored.exists());
    let got = backup::restore(&out,&restored,PW,Some(&KEY)).unwrap();
    assert_eq!(got.database_bytes,report.database_bytes);
    let mut r = Db::open(&restored).unwrap();
    assert_eq!(r.get(42).unwrap().unwrap(),data);
    assert_eq!(r.get(99).unwrap().unwrap(),b"not plaintext in archive -- unique marker");
    assert!(backup::restore(&out,&restored,PW,Some(&KEY)).is_err());
    assert!(backup::raw(&mut db,&out,PW,Some(&KEY)).is_err());
    assert_eq!(r.check().unwrap(),2);
}

#[test]
fn authentication_detects_header_ciphertext_tag_truncation_and_trailing_data() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("source.atomdb");
    let out = dir.path().join("backup.atomenc");
    let restore = dir.path().join("restored.atomdb");
    let altered = dir.path().join("altered.atomenc");
    let mut db = Db::create(&src,4096).unwrap();
    db.put(1,b"data").unwrap();
    backup::raw(&mut db,&out,PW,None).unwrap();
    let pristine = fs::read(&out).unwrap();
    for offset in [8, 12, 28, 52, pristine.len()-1] {
        let mut damaged=pristine.clone(); damaged[offset]^=1;
        fs::write(&altered,damaged).unwrap();
        assert!(backup::restore(&altered,&restore,PW,None).is_err(),"offset {offset}");
        assert!(!restore.exists());
    }
    fs::write(&altered,&pristine[..pristine.len()-1]).unwrap();
    assert!(backup::restore(&altered,&restore,PW,None).is_err());
    fs::write(&altered,&pristine).unwrap();
    fs::OpenOptions::new().append(true).open(&altered).unwrap().write_all(b"!").unwrap();
    assert!(backup::restore(&altered,&restore,PW,None).is_err());
    assert!(!restore.exists());
    let second = dir.path().join("another.atomenc");
    backup::raw(&mut db,&second,PW,None).unwrap();
    assert_ne!(&fs::read(second).unwrap()[12..44],&pristine[12..44]);
}

#[test]
fn relational_roundtrip_and_committed_only_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let src=dir.path().join("source.atomdb");
    let archive=dir.path().join("backup.atomenc");
    let restored=dir.path().join("restored.atomdb");
    {
        let mut db=RelDb::create(&src,4096).unwrap();
        execute_script(&mut db,"CREATE TABLE notes (id INTEGER PRIMARY KEY, text TEXT NOT NULL); INSERT INTO notes VALUES (1, 'မြန်မာ');", |_|Ok(())).unwrap();
    }
    fs::OpenOptions::new().append(true).open(&src).unwrap().write_all(b"uncommitted tail").unwrap();
    let mut db=RelDb::open(&src).unwrap();
    let rep=backup::relational(&mut db,&archive,PW,None).unwrap();
    assert_eq!(rep.records,1);
    assert_eq!(db.stats().unwrap().file_bytes,rep.database_bytes+16);
    backup::restore(&archive,&restored,PW,None).unwrap();
    let mut r=RelDb::open(&restored).unwrap();
    assert_eq!(r.check().unwrap(),(1,1));
    assert_eq!(db.get("notes",1).unwrap(),r.get("notes",1).unwrap());
}

#[test]
fn degraded_headers_not_silently_backed_up() {
    let dir=tempfile::tempdir().unwrap();
    let src=dir.path().join("src.atomdb");
    let dst=dir.path().join("out.atomenc");
    {
        let mut db=Db::create(&src,4096).unwrap();
        db.put(1,b"a").unwrap();
    }
    let mut bytes=fs::read(&src).unwrap();
    bytes[10]^=1;
    fs::write(&src,&bytes).unwrap();
    let mut db=Db::open(&src).unwrap();
    assert!(db.stats().unwrap().header_degraded);
    assert!(backup::raw(&mut db,&dst,PW,None).is_err());
    assert!(!dst.exists());
}
