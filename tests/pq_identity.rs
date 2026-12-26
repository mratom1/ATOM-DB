#![cfg(feature="pq-identity")]
use atomdb::pq_identity::*;
use std::io::Cursor;
#[test]
fn actual_mldsa_owner_detached_signature_rejects_wrong_key_tamper_replay_and_cross_db(){
    let owner=OwnerSigningKey::generate().unwrap();
    let wrong=OwnerSigningKey::generate().unwrap();
    let source=vec![0x36;1024*1024+7];
    let db=[0x42;32];
    let manifest=owner.sign_snapshot(Cursor::new(&source),db,12).unwrap();
    let public=owner.public_key().unwrap();
    assert_eq!(manifest.len(),MANIFEST_BYTES);
    assert_eq!(verify_snapshot(Cursor::new(&source),&manifest,&public,db,12).unwrap(),12);
    assert!(verify_snapshot(Cursor::new(&source),&manifest,&wrong.public_key().unwrap(),db,12).is_err());
    assert!(verify_snapshot(Cursor::new(&source),&manifest,&public,[0x43;32],12).is_err());
    assert!(verify_snapshot(Cursor::new(&source),&manifest,&public,db,13).is_err());
    let mut modified=source.clone();modified[999999]^=1;
    assert!(verify_snapshot(Cursor::new(&modified),&manifest,&public,db,12).is_err());
    assert!(verify_snapshot(Cursor::new(&source[..source.len()-1]),&manifest,&public,db,12).is_err());
    for i in [0,9,40,48,56,119,120,MANIFEST_BYTES-1]{
        let mut m=manifest.clone();m[i]^=1;
        assert!(verify_snapshot(Cursor::new(&source),&m,&public,db,0).is_err(),"manifest mutation {i}");
    }
    assert!(verify_snapshot(Cursor::new(&source),&manifest[..10],&public,db,12).is_err());
}
