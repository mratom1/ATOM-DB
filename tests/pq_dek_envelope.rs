#![cfg(feature="pq-identity")]
use atomdb::{Db,relational::{RelDb,Value},sql,pq_dek_envelope::{OwnerKemKey,ENVELOPE_BYTES}};
use std::fs;
const PW:&[u8]=b"owner fixture password";
const NEXT:&[u8]=b"new owner fixture password";

#[test]
fn raw_owner_envelope_and_exact_anchored_reopen(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("raw");
    let owner=OwnerKemKey::generate().unwrap();
    let backed=owner.backup_private_key().unwrap();
    let restored=OwnerKemKey::from_raw(&backed,owner.public_key()).unwrap();
    let other=OwnerKemKey::generate().unwrap();
    assert!(OwnerKemKey::from_raw(&backed,other.public_key()).is_err());
    assert!(OwnerKemKey::from_raw(&backed[..10],owner.public_key()).is_err());
    let mut db=Db::create_encrypted_rotatable(&p,4096,PW,None).unwrap();
    db.put(u64::MAX,"မြန်မာ🔐".as_bytes()).unwrap();db.put(17,&[7;20000]).unwrap();
    let anchor=db.capture_rollback_anchor().unwrap();
    let env=db.seal_pq_owner_dek(owner.public_key()).unwrap();
    let env2=db.seal_pq_owner_dek(owner.public_key()).unwrap();
    assert_ne!(env,env2);assert_eq!(env.len(),ENVELOPE_BYTES);
    drop(db);
    let bytes=fs::read(&p).unwrap();
    assert_eq!(&bytes[..8],b"ATOMENC2");
    assert!(Db::open_pq_owner_anchored(&p,&env,&other,&anchor).is_err());
    for offset in [0,8,12,16,32,40,72,104,128,1215,1216,1248,1263]{
        let mut corrupt=env;corrupt[offset]^=1;
        assert!(Db::open_pq_owner_anchored(&p,&corrupt,&restored,&anchor).is_err(),"offset {}",offset);
    }
    assert!(Db::open_pq_owner_anchored(&p,&env[..env.len()-1],&restored,&anchor).is_err());
    assert_eq!(fs::read(&p).unwrap(),bytes);
    let mut db=Db::open_pq_owner_anchored(&p,&env,&restored,&anchor).unwrap();
    assert_eq!(db.get(u64::MAX).unwrap().unwrap(),"မြန်မာ🔐".as_bytes());
    assert_eq!(db.get(17).unwrap().unwrap(),vec![7;20000]);
    db.put(2,b"new owner value").unwrap();
    let next=db.capture_rollback_anchor().unwrap();drop(db);
    assert!(Db::open_pq_owner_anchored(&p,&env,&restored,&anchor).is_err());
    let mut new=Db::open_pq_owner_anchored(&p,&env,&restored,&next).unwrap();
    assert_eq!(new.get(2).unwrap().unwrap(),b"new owner value");
    assert_eq!(new.check().unwrap(),3);
}

#[test]
fn credential_generation_fence_and_no_legacy_or_cross_database_fallback(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("raw");let q=d.path().join("other");
    let owner=OwnerKemKey::generate().unwrap();
    let mut db=Db::create_encrypted_rotatable(&p,4096,PW,None).unwrap();
    db.put(1,b"secret").unwrap();
    let a=db.capture_rollback_anchor().unwrap();let e=db.seal_pq_owner_dek(owner.public_key()).unwrap();
    let before=fs::read(&p).unwrap();
    db.rotate_credentials(NEXT,None).unwrap();
    let n=db.capture_rollback_anchor().unwrap();let new_e=db.seal_pq_owner_dek(owner.public_key()).unwrap();drop(db);
    assert!(Db::open_pq_owner_anchored(&p,&e,&owner,&n).is_err());
    assert!(Db::open_pq_owner_anchored(&p,&new_e,&owner,&a).is_err());
    assert!(Db::open_encrypted(&p,PW,None).is_err());
    let mut db=Db::open_pq_owner_anchored(&p,&new_e,&owner,&n).unwrap();
    assert_eq!(db.get(1).unwrap().unwrap(),b"secret");drop(db);
    let mut other=Db::create_encrypted_rotatable(&q,4096,PW,None).unwrap();
    other.put(1,b"other").unwrap();let oa=other.capture_rollback_anchor().unwrap();drop(other);
    assert!(Db::open_pq_owner_anchored(&q,&new_e,&owner,&oa).is_err());
    let legacy=d.path().join("legacy");let db=Db::create_encrypted(&legacy,4096,PW,None).unwrap();
    assert!(db.seal_pq_owner_dek(owner.public_key()).is_err());drop(db);
    // Replaying a complete valid historical file cannot pass the newer,
    // independently retained exact anchor.
    let replay=d.path().join("replay");fs::write(&replay,&before).unwrap();
    assert!(Db::open_pq_owner_anchored(&replay,&e,&owner,&n).is_err());
}

#[test]
fn relational_native_indexes_and_owner_recovery(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("rel");
    let owner=OwnerKemKey::generate().unwrap();
    let mut db=RelDb::create_encrypted_rotatable(&p,8192,PW,None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE names (id UNSIGNED PRIMARY KEY, name TEXT); INSERT INTO names VALUES(1,'မြန်မာ'),(2,'other'); CREATE INDEX ix_name ON names(name);",|_|Ok(())).unwrap();
    let a=db.capture_rollback_anchor().unwrap();let e=db.seal_pq_owner_dek(owner.public_key()).unwrap();drop(db);
    assert!(Db::open_pq_owner_anchored(&p,&e,&owner,&a).is_err());
    let mut db=RelDb::open_pq_owner_anchored(&p,&e,&owner,&a).unwrap();
    assert_eq!(db.check().unwrap(),(1,2));
    assert_eq!(db.get("names",1).unwrap().unwrap().values,vec![Value::Text("မြန်မာ".into())]);
    sql::execute_script(&mut db,"UPDATE names SET name='new' WHERE id=2",|_|Ok(())).unwrap();
    let updated=db.capture_rollback_anchor().unwrap();drop(db);
    assert!(RelDb::open_pq_owner_anchored(&p,&e,&owner,&a).is_err());
    let mut db=RelDb::open_pq_owner_anchored(&p,&e,&owner,&updated).unwrap();
    assert_eq!(db.get("names",2).unwrap().unwrap().values,vec![Value::Text("new".into())]);
    assert_eq!(db.check().unwrap(),(1,2));
}
