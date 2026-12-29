#![cfg(feature="pq-identity")]
use atomdb::{Db,relational::{RelDb,Value},sql,pq_dek_envelope::{OwnerKemKey,OwnerDecapsulator,CIPHERTEXT_BYTES,PUBLIC_KEY_BYTES}};
use std::fs;
#[test]
fn mandatory_raw_and_relational_no_password_downgrade(){
    let dir=tempfile::tempdir().unwrap();let path=dir.path().join("raw");
    let owner=OwnerKemKey::generate().unwrap();let other=OwnerKemKey::generate().unwrap();
    let mut db=Db::create_pq_only(&path,4096,owner.public_key()).unwrap();
    db.put(u64::MAX,"မြန်မာ".as_bytes()).unwrap();let initial=db.capture_rollback_anchor().unwrap();
    assert!(db.rotate_credentials(b"not allowed",None).is_err());assert!(db.seal_pq_owner_dek(owner.public_key()).is_err());
    assert_eq!(db.get(u64::MAX).unwrap().unwrap(),"မြန်မာ".as_bytes());drop(db);
    assert_eq!(&fs::read(&path).unwrap()[..8],b"ATOMENC3");
    assert!(Db::open(&path).is_err());assert!(Db::open_encrypted(&path,b"anything",None).is_err());
    assert!(Db::open_pq_only_anchored(&path,&other,&initial).is_err());
    let mut db=Db::open_pq_only_anchored(&path,&owner,&initial).unwrap();
    db.put(2,b"new value").unwrap();let before_rotation=db.capture_rollback_anchor().unwrap();
    let status=db.rotate_pq_owner(other.public_key()).unwrap();assert_eq!(status.generation,1);
    let rotated=db.capture_rollback_anchor().unwrap();drop(db);
    assert!(Db::open_pq_only_anchored(&path,&owner,&rotated).is_err());
    assert!(Db::open_pq_only_anchored(&path,&other,&before_rotation).is_err());
    assert!(Db::open_encrypted(&path,b"anything",None).is_err());
    let mut db=Db::open_pq_only_anchored(&path,&other,&rotated).unwrap();assert_eq!(db.check().unwrap(),2);drop(db);
    let rel=dir.path().join("rel");
    let mut d=RelDb::create_pq_only(&rel,8192,owner.public_key()).unwrap();
    sql::execute_script(&mut d,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, word TEXT); INSERT INTO t VALUES(1,'မြန်မာ'); CREATE INDEX ix ON t(word)",|_|Ok(())).unwrap();
    let anchor=d.capture_rollback_anchor().unwrap();drop(d);
    assert!(RelDb::open_encrypted(&rel,b"pw",None).is_err());
    let mut d=RelDb::open_pq_only_anchored(&rel,&owner,&anchor).unwrap();
    assert_eq!(d.get("t",1).unwrap().unwrap().values[0],Value::Text("မြန်မာ".into()));assert_eq!(d.check().unwrap(),(1,1));
}
#[test]
fn corrupted_pq_only_slots_and_provider_boundary(){
    struct Provider(OwnerKemKey);
    impl OwnerDecapsulator for Provider{
        fn recipient_public_key(&self)->&[u8;PUBLIC_KEY_BYTES]{self.0.public_key()}
        fn decapsulate(&self,ct:&[u8;CIPHERTEXT_BYTES])->atomdb::Result<zeroize::Zeroizing<[u8;32]>>{self.0.decapsulate(ct)}
    }
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("raw");let owner=Provider(OwnerKemKey::generate().unwrap());
    let mut db=Db::create_pq_only(&p,4096,owner.recipient_public_key()).unwrap();db.put(1,b"actual").unwrap();
    let anchor=db.capture_rollback_anchor().unwrap();drop(db);
    let before=fs::read(&p).unwrap();
    for offset in [0,8,16+8,16+40,16+128,1280,1304,2047,2048,4095]{
        let mut bad=before.clone();bad[offset]^=1;let q=dir.path().join(format!("bad{offset}"));fs::write(&q,&bad).unwrap();
        assert!(Db::open_pq_only_anchored(&q,&owner,&anchor).is_err());
        assert!(Db::open_encrypted(&q,b"anything",None).is_err());
    }
    let mut db=Db::open_pq_only_anchored(&p,&owner,&anchor).unwrap();assert_eq!(db.get(1).unwrap().unwrap(),b"actual");
}
#[test]
fn fresh_dek_copy_preserves_pq_only_and_data_without_mutating_source(){
    use atomdb::compact;
    let dir=tempfile::tempdir().unwrap();
    let owner=OwnerKemKey::generate().unwrap();let next=OwnerKemKey::generate().unwrap();
    let src=dir.path().join("raw");let out=dir.path().join("new-raw");
    let mut db=Db::create_pq_only(&src,4096,owner.public_key()).unwrap();
    for i in 0..1000{db.put(i,format!("မြန်မာ-{i}").as_bytes()).unwrap();}
    let old=db.capture_rollback_anchor().unwrap();let before=old.clone();
    assert!(compact::encrypted_raw(&mut db,dir.path().join("downgrade"),b"pw",None).is_err());
    assert!(atomdb::backup::raw(&mut db,dir.path().join("password-archive"),b"pw",None).is_err());
    assert!(!dir.path().join("password-archive").exists());
    let pq=compact::pq_only_raw(&mut db,&out,&next).unwrap();
    assert_eq!(pq.copy.records,1000);assert_ne!(pq.anchor.identity(),old.identity());
    assert_eq!(db.capture_rollback_anchor().unwrap(),before);
    assert!(compact::pq_only_raw(&mut db,&out,&next).is_err());
    drop(db);
    assert!(Db::open_encrypted(&out,b"pw",None).is_err());
    assert!(Db::open_pq_only_anchored(&out,&owner,&pq.anchor).is_err());
    assert!(Db::open_pq_only_anchored(&out,&next,&old).is_err());
    let mut db=Db::open_pq_only_anchored(&out,&next,&pq.anchor).unwrap();
    assert_eq!(db.get(999).unwrap().unwrap(),"မြန်မာ-999".as_bytes());assert_eq!(db.check().unwrap(),1000);drop(db);
    let src=dir.path().join("rel");let out=dir.path().join("new-rel");
    let mut db=RelDb::create_encrypted_rotatable(&src,4096,b"legacy",None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO t VALUES(1,'မြန်မာ'),(2,'🌍'); CREATE INDEX ix ON t(v)",|_|Ok(())).unwrap();
    let before=db.capture_rollback_anchor().unwrap();
    let pq=compact::pq_only_relational(&mut db,&out,&next).unwrap();
    assert_eq!((pq.copy.tables,pq.copy.records),(1,2));
    assert_eq!(db.capture_rollback_anchor().unwrap(),before);drop(db);
    let mut db=RelDb::open_pq_only_anchored(&out,&next,&pq.anchor).unwrap();
    assert_eq!(db.get("t",1).unwrap().unwrap().values[0],Value::Text("မြန်မာ".into()));
    assert_eq!(db.check().unwrap(),(1,2));
    assert!(compact::encrypted_relational(&mut db,dir.path().join("downgrade-rel"),b"pw",None).is_err());
    assert!(atomdb::backup::relational(&mut db,dir.path().join("password-rel-archive"),b"pw",None).is_err());
}

#[test]
fn generic_encrypted_copy_and_compaction_cannot_downgrade_pq_only(){
    let dir=tempfile::tempdir().unwrap();
    let owner=OwnerKemKey::generate().unwrap();
    let path=dir.path().join("raw");
    let mut db=Db::create_pq_only(&path,4096,owner.public_key()).unwrap();
    db.put(1,b"protected").unwrap();
    let anchor=db.capture_rollback_anchor().unwrap();
    for (dest,compressed) in [("bad-compact",false),("bad-compressed",true)]{
        let p=dir.path().join(dest);
        let r=if compressed{atomdb::packed_raw::copy_to_compressed(&mut db,&p,Some((b"pw",None)))}else{atomdb::packed_raw::copy_to_compact(&mut db,&p,Some((b"pw",None)))};
        assert!(r.is_err()&&!p.exists());
    }
    let bad=dir.path().join("bad-raw");
    assert!(atomdb::encryption::copy_raw(&mut db,&bad,b"pw",None).is_err()&&!bad.exists());
    assert_eq!(db.capture_rollback_anchor().unwrap(),anchor);
    let rel=dir.path().join("rel");
    let mut db=RelDb::create_pq_only(&rel,4096,owner.public_key()).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n INTEGER);INSERT INTO t VALUES(1,9)",|_|Ok(())).unwrap();
    let anchor=db.capture_rollback_anchor().unwrap();
    let bad=dir.path().join("bad-rel");
    assert!(atomdb::encryption::copy_relational(&mut db,&bad,b"pw",None).is_err()&&!bad.exists());
    assert_eq!(db.capture_rollback_anchor().unwrap(),anchor);
}
