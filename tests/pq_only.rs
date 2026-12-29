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
