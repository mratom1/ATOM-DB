#![cfg(all(unix,feature="server-pq"))]
use atomdb::{Error,pitr::{self,PitrCheckpoint},pq_identity::{self,OwnerSigningKey},relational::RelDb,server::{self,ReplicaFollowPolicy,ReplicaFollower,ReplicaFollowStep}};
use std::{fs,os::unix::fs::{DirBuilderExt,PermissionsExt},path::{Path,PathBuf}};
const GROUP:[u8;16]=[0x31;16];
const KEY:&[u8;32]=&[0x42;32];
const PASSWORD:&[u8]=b"replica follow disposable fixture";
const MAX:u64=16*1024*1024;
fn cp(generation:u64)->PitrCheckpoint{PitrCheckpoint{archive_identity:[1;16],database_identity:[2;16],generation,segment_digest:[generation as u8;64]}}
fn private(p:&Path){fs::DirBuilder::new().mode(0o700).create(p).unwrap();}
#[test]
fn dedicated_authority_signature_domain_identity_floor_and_immutable_publication(){
    let authority=OwnerSigningKey::generate().unwrap();let wrong=OwnerSigningKey::generate().unwrap();
    let public=authority.public_key().unwrap();let floor=cp(10);let target=cp(11);
    let signed=authority.sign_replica_target(GROUP,target).unwrap();
    assert_eq!(pq_identity::verify_replica_target(&signed,&public,GROUP,floor).unwrap(),target);
    for n in [0,1,signed.len()-1]{assert!(pq_identity::verify_replica_target(&signed[..n],&public,GROUP,floor).is_err());}
    let mut trailing=signed.to_vec();trailing.push(0);assert!(pq_identity::verify_replica_target(&trailing,&public,GROUP,floor).is_err());
    assert!(pq_identity::verify_replica_target(&signed,&wrong.public_key().unwrap(),GROUP,floor).is_err());
    assert!(pq_identity::verify_replica_target(&signed,&public,[9;16],floor).is_err());
    assert!(authority.sign_replica_target([0;16],target).is_err());
    let mut bad=signed;bad[40]^=1;assert!(pq_identity::verify_replica_target(&bad,&public,GROUP,floor).is_err());
    let mut wrong_archive=target;wrong_archive.archive_identity=[9;16];
    assert!(pq_identity::verify_replica_target(&authority.sign_replica_target(GROUP,wrong_archive).unwrap(),&public,GROUP,floor).is_err());
    let mut wrong_db=target;wrong_db.database_identity=[9;16];
    assert!(pq_identity::verify_replica_target(&authority.sign_replica_target(GROUP,wrong_db).unwrap(),&public,GROUP,floor).is_err());
    assert!(pq_identity::verify_replica_target(&authority.sign_replica_target(GROUP,cp(9)).unwrap(),&public,GROUP,floor).is_err());
    let mut fork=floor;fork.segment_digest[0]^=1;
    assert!(pq_identity::verify_replica_target(&authority.sign_replica_target(GROUP,fork).unwrap(),&public,GROUP,floor).is_err());
    // An otherwise valid login proof in place of the checkpoint signature
    // has the same signature size but cannot cross the explicit domain.
    let mut confused=signed;
    let proof=authority.sign_login_challenge(target.database_identity,[1;32],[2;32],"fixture").unwrap();
    let off=confused.len()-proof.len();confused[off..].copy_from_slice(&proof);
    assert!(pq_identity::verify_replica_target(&confused,&public,GROUP,floor).is_err());
    let d=tempfile::tempdir().unwrap();let dir=d.path().join("manifest");private(&dir);
    let file=server::publish_replica_target(&dir,&authority,GROUP,target).unwrap();
    assert_eq!(fs::read(&file).unwrap().len(),pq_identity::REPLICA_TARGET_BYTES);
    let before=fs::read(&file).unwrap();assert!(server::publish_replica_target(&dir,&authority,GROUP,target).is_err());
    assert_eq!(fs::read(file).unwrap(),before);
    let public_dir=d.path().join("public");fs::create_dir(&public_dir).unwrap();fs::set_permissions(&public_dir,fs::Permissions::from_mode(0o755)).unwrap();
    assert!(server::publish_replica_target(&public_dir,&authority,GROUP,target).is_err());
}
struct Fixture{
    _d:tempfile::TempDir,source:RelDb,archive:PathBuf,replica:PathBuf,manifest:PathBuf,
    base:PitrCheckpoint,first:PitrCheckpoint,last:PitrCheckpoint,authority:OwnerSigningKey,
}
impl Fixture{
    fn new()->Self{
        let d=tempfile::tempdir().unwrap();let archive=d.path().join("archive");let replica=d.path().join("replica");let manifest=d.path().join("manifest");private(&manifest);
        let mut source=RelDb::create_encrypted_journaled(d.path().join("source"),4096,PASSWORD,None).unwrap();
        atomdb::sql::execute_script(&mut source,"CREATE TABLE words(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO words VALUES(1,'old')",|_|Ok(())).unwrap();
        let base=pitr::create_relational_archive(&mut source,&archive,KEY).unwrap();
        let boot=d.path().join("bootstrap");pitr::export_relational_archive_bundle(&source,&boot,None,base,MAX).unwrap();
        pitr::import_archive_bundle(&replica,boot,KEY,None,base,MAX).unwrap();
        atomdb::sql::execute_script(&mut source,"UPDATE words SET v='မြန်မာ' WHERE id=1",|_|Ok(())).unwrap();
        let first=pitr::relational_checkpoint(&source).unwrap();
        atomdb::sql::execute_script(&mut source,"INSERT INTO words VALUES(2,'second')",|_|Ok(())).unwrap();
        let last=pitr::relational_checkpoint(&source).unwrap();
        Self{_d:d,source,archive,replica,manifest,base,first,last,authority:OwnerSigningKey::generate().unwrap()}
    }
    fn policy(&self)->ReplicaFollowPolicy{ReplicaFollowPolicy::new(GROUP,&self.authority.public_key().unwrap(),self.base).unwrap()}
    fn publish(&self,target:PitrCheckpoint)->PathBuf{server::publish_replica_target(&self.manifest,&self.authority,GROUP,target).unwrap()}
    fn follow(&self)->ReplicaFollower{ReplicaFollower::open(&self.replica,&self.manifest,KEY,self.policy()).unwrap()}
    fn advance_locally(&self){
        let suffix=self._d.path().join("suffix");pitr::export_relational_archive_bundle(&self.source,&suffix,Some(self.base),self.last,MAX).unwrap();
        pitr::import_archive_bundle(&self.replica,&suffix,KEY,Some(self.base),self.last,MAX).unwrap();
    }
}
#[test]
fn enrolled_replica_only_idle_bridge_and_manifest_name_guards(){
    let f=Fixture::new();
    assert!(ReplicaFollower::open(&f.archive,&f.manifest,KEY,f.policy()).is_err());
    assert!(ReplicaFollower::open(&f.replica,&f.replica,KEY,f.policy()).is_err());
    let mut follower=f.follow();
    assert_eq!(follower.step(MAX,||panic!("idle contacted primary")).unwrap(),ReplicaFollowStep::Idle{last_verified:f.base});
    f.publish(f.base);
    assert_eq!(follower.step(MAX,||panic!("historical pin contacted primary")).unwrap(),ReplicaFollowStep::Idle{last_verified:f.base});
    let mut distant=f.last;distant.generation=f.base.generation+257;let path=f.publish(distant);
    assert!(matches!(follower.step(MAX,||panic!("missing bridge contacted primary")),Err(Error::Invalid("signed replica checkpoint bridge missing within bundle segment limit"))));
    fs::remove_file(path).unwrap();
    let good=f.publish(f.first);let renamed=f.manifest.join(format!("generation-{:020}.pin",f.first.generation+99));
    fs::rename(&good,&renamed).unwrap();
    assert!(follower.step(MAX,||panic!("misnamed pin contacted primary")).is_err());
    fs::rename(renamed,&good).unwrap();
    let wrong=f.manifest.join("generation-00000000000000999999.pin");
    std::os::unix::fs::symlink(&good,wrong).unwrap();
    assert!(follower.step(MAX,||panic!("symlink contacted primary")).is_err());
    assert_eq!(pitr::inspect_replica(&f.replica,KEY,f.base,&[]).unwrap().head,f.base);
}
#[test]
fn equivocation_and_historical_pin_forks_fail_closed_before_network(){
    let f=Fixture::new();let file=f.publish(f.first);let mut follower=f.follow();
    // Remember a signed future target even across a transient error.
    let refused=follower.step(MAX,||Err(std::io::Error::new(std::io::ErrorKind::ConnectionRefused,"fixture down").into())).unwrap_err();
    assert!(server::retryable_replica_follow_error(&refused));
    assert!(!server::retryable_replica_follow_error(&Error::Invalid("bad signature")));
    fs::remove_file(file).unwrap();let mut fork=f.first;fork.segment_digest[0]^=1;
    let fork_path=f.publish(fork);
    assert!(matches!(follower.step(MAX,||panic!("conflicting future pin contacted primary")),Err(Error::Invalid("conflicting signed replica checkpoints observed"))));
    assert_eq!(follower.head(),f.base);
    // Existing replica advanced by an explicit independently trusted native
    // import. On restart, a conflicting *historical* signed pin must fail
    // against the authenticated segment chain, not just the current head.
    f.advance_locally();
    let mut restarted=f.follow();assert_eq!(restarted.head(),f.last);
    assert!(matches!(restarted.step(MAX,||panic!("historical fork contacted primary")),Err(Error::Invalid("historical PITR checkpoint mismatch"))));
    fs::remove_file(fork_path).unwrap();f.publish(f.first);f.publish(f.last);
    assert_eq!(restarted.step(MAX,||panic!("up-to-date follower contacted primary")).unwrap(),ReplicaFollowStep::Idle{last_verified:f.last});
    assert_eq!(pitr::inspect_replica(&f.replica,KEY,f.base,&[f.first,f.last]).unwrap().head,f.last);
    // An earlier retained minimum cannot permit a different exact head pin.
    let mut bad=f.last;bad.segment_digest[1]^=1;
    assert!(pitr::inspect_replica(&f.replica,KEY,bad,&[]).is_err());
}

#[test]
fn directory_scan_is_bounded_even_for_unpublished_staging(){
    use std::os::unix::fs::OpenOptionsExt;
    let f=Fixture::new();let mut follower=f.follow();
    for i in 0..1025{fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(f.manifest.join(format!(".atom-replica-pin-stage-{i}"))).unwrap();}
    assert!(matches!(follower.step(MAX,||panic!("overfull manifest directory contacted primary")),Err(Error::Invalid("replica manifest directory count limit"))));
}

#[test]
fn unlocked_primary_archive_is_not_an_enrolled_follower(){
    let f=Fixture::new();let policy=f.policy();let archive=f.archive.clone();let manifest=f.manifest.clone();let floor=f.base;
    drop(f.source);
    assert!(matches!(pitr::inspect_replica(&archive,KEY,floor,&[]),Err(Error::Invalid("automatic follower requires an enrolled replica archive"))));
    assert!(matches!(ReplicaFollower::open(&archive,&manifest,KEY,policy),Err(Error::Invalid("automatic follower requires an enrolled replica archive"))));
}

#[test]
fn publication_staging_and_hardlink_are_retryable_but_never_read(){
    use std::os::unix::fs::OpenOptionsExt;
    let f=Fixture::new();let mut follower=f.follow();let pin=f.publish(f.base);
    let stage=f.manifest.join(".atom-replica-pin-stage-test");
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&stage).unwrap();
    let e=follower.step(MAX,||panic!("unfinished publication contacted primary")).unwrap_err();
    assert!(server::retryable_replica_follow_error(&e));fs::remove_file(&stage).unwrap();
    fs::hard_link(&pin,&stage).unwrap();
    let e=follower.step(MAX,||panic!("linked publication contacted primary")).unwrap_err();
    assert!(server::retryable_replica_follow_error(&e));fs::remove_file(stage).unwrap();
    assert_eq!(follower.step(MAX,||panic!("committed historical pin contacted primary")).unwrap(),ReplicaFollowStep::Idle{last_verified:f.base});
}


#[test]
fn automatic_authority_recovers_authenticated_unsigned_head_and_rejects_external_changes(){
    use server::{ReplicaAuthority,ReplicaAuthorityStep};
    let f=Fixture::new();
    let login=OwnerSigningKey::generate().unwrap().public_key().unwrap();
    let wrong=OwnerSigningKey::generate().unwrap();let wrong_public=wrong.public_key().unwrap();
    assert!(ReplicaAuthority::open(&f.archive,&f.manifest,KEY,wrong,login,GROUP,f.base).is_err());
    let signer=OwnerSigningKey::generate().unwrap();let same=signer.public_key().unwrap();
    assert!(ReplicaAuthority::open(&f.replica,&f.manifest,KEY,signer,same,GROUP,f.base).is_err());
    f.advance_locally(); // native import completed before authority signed
    let signer=OwnerSigningKey::generate().unwrap();let public=signer.public_key().unwrap();
    assert_ne!(public,wrong_public);
    let mut authority=ReplicaAuthority::open(&f.replica,&f.manifest,KEY,signer,login,GROUP,f.base).unwrap();
    assert_eq!(authority.last_signed(),f.base);
    assert_eq!(authority.step(MAX,||panic!("recovering local durable head contacted primary")).unwrap(),
        ReplicaAuthorityStep::Published{target:f.last,imported:false});
    assert_eq!(authority.last_signed(),f.last);
    let path=f.manifest.join(format!("generation-{:020}.pin",f.last.generation));
    assert_eq!(pq_identity::verify_replica_target(&fs::read(&path).unwrap(),&public,GROUP,f.base).unwrap(),f.last);
    assert!(matches!(authority.step(MAX,||Err(Error::Invalid("fixture offline"))),Err(Error::Invalid("fixture offline"))));
    assert_eq!(fs::read_dir(&f.manifest).unwrap().count(),1);
    fs::remove_file(path).unwrap();
    assert!(authority.step(MAX,||panic!("outside manifest mutation contacted primary")).is_err());
}
