#![cfg(all(unix,feature="pq-identity"))]
use atomdb::{consensus_election::{self as e,Checkpoint,ElectionNode,LogPosition,Member,Membership,VerifiedMembership,AppendAck,CommitCertificate,EntryHeader,ENTRY_HEADER_BYTES,MAX_LOG_PAYLOAD},pq_identity::OwnerSigningKey};
use aws_lc_rs::hmac;
use std::{fs,os::unix::fs::PermissionsExt,path::{Path,PathBuf},process::Command};
const CLUSTER:[u8;32]=[0x44;32];
fn id(i:u8)->[u8;16]{[i;16]}
fn key(i:u8)->[u8;32]{[i+20;32]}
fn private(p:&Path){fs::create_dir(p).unwrap();fs::set_permissions(p,fs::Permissions::from_mode(0o700)).unwrap();}
struct Fixture{d:tempfile::TempDir,dirs:Vec<PathBuf>,m:VerifiedMembership,keys:Vec<Vec<u8>>}
impl Fixture{
    fn new()->Self{Self::new_with_policy(false)}
    fn new_raw()->Self{Self::new_with_policy(true)}
    fn new_with_policy(raw:bool)->Self{
        let d=tempfile::tempdir().unwrap();let owner=OwnerSigningKey::generate().unwrap();
        let mut keys=Vec::new();let mut members=Vec::new();let mut dirs=Vec::new();
        for i in 1..=3{
            let der=d.path().join(format!("key{i}.der"));
            let out=Command::new("openssl").args(["genpkey","-algorithm","ML-DSA-65","-outform","DER","-out"]).arg(&der).output().unwrap();
            assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));
            let b=fs::read(der).unwrap();let s=OwnerSigningKey::from_pkcs8(&b).unwrap();members.push(Member{id:id(i),public_key:s.public_key().unwrap()});keys.push(b);
            let dir=d.path().join(format!("node{i}"));private(&dir);dirs.push(dir);
        }
        let artifact=if raw{Membership::new_raw(CLUSTER,1,members)}else{Membership::new(CLUSTER,1,members)}.unwrap().sign(&owner).unwrap();
        let m=VerifiedMembership::verify(&artifact,&owner.public_key().unwrap(),CLUSTER,1,VerifiedMembership::artifact_digest(&artifact)).unwrap();
        Self{d,dirs,m,keys}
    }
    fn signer(&self,i:u8)->OwnerSigningKey{OwnerSigningKey::from_pkcs8(&self.keys[(i-1)as usize]).unwrap()}
    fn dir(&self,i:u8)->&Path{&self.dirs[(i-1)as usize]}
    fn create(&self,i:u8)->ElectionNode{
        ElectionNode::create(self.dir(i),&key(i),self.m.clone(),id(i),self.signer(i),LogPosition::GENESIS,LogPosition::GENESIS).unwrap()
    }
    fn open(&self,i:u8,floor:Checkpoint)->atomdb::Result<ElectionNode>{ElectionNode::open(self.dir(i),&key(i),self.m.clone(),id(i),self.signer(i),floor)}
    fn elect(&self,a:&mut ElectionNode,b:&mut ElectionNode)->Vec<u8>{
        let(r,v)=a.start_election().unwrap();let other=b.grant(&r).unwrap().unwrap();e::certificate(&self.m,&r,&[v,other]).unwrap()
    }
}
fn header(a:&[u8])->&[u8]{&a[..ENTRY_HEADER_BYTES]}
#[test]
fn real_durable_quorum_log_v1_migration_encrypted_payload_and_prefix_commit(){
    let f=Fixture::new();let mut a=f.create(1);let mut b=f.create(2);let mut c=f.create(3);
    // Existing V1 state/election certificate remains valid; enable only
    // actual genesis and retain the same durable self-vote across V2.
    let cert=f.elect(&mut a,&mut b);let v1=a.state().unwrap().checkpoint;drop(a);let mut a=f.open(1,v1).unwrap();
    assert!(!a.replicated_log_enabled().unwrap());
    a.enable_replicated_log().unwrap();b.enable_replicated_log().unwrap();c.enable_replicated_log().unwrap();
    let activated=a.state().unwrap().checkpoint;assert_eq!(activated.sequence,v1.sequence+1);
    assert_eq!(a.enable_replicated_log().unwrap(),activated);
    let secret="မြန်မာ encrypted replicated payload".repeat(4000).into_bytes();
    let (entry,ack)=a.propose_entry(&cert,&secret).unwrap();
    let h=EntryHeader::verify(&f.m,&cert,header(&entry)).unwrap();assert_eq!(h.index,1);assert_eq!(h.term,1);
    assert_eq!(a.state().unwrap().last,h.position());assert_eq!(a.state().unwrap().committed,LogPosition::GENESIS);
    assert!(a.committed_payload(1).is_err());
    assert!(CommitCertificate::build(&f.m,&cert,header(&entry),&[ack.clone()]).is_err());
    assert!(CommitCertificate::build(&f.m,&cert,header(&entry),&[ack.clone(),ack.clone()]).is_err());
    let bad_before=b.state().unwrap();let mut changed=entry.to_vec();let last=changed.len()-1;changed[last]^=1;
    assert!(b.append_entry(&cert,&changed).is_err());assert_eq!(b.state().unwrap(),bad_before);
    let ack2=b.append_entry(&cert,&entry).unwrap();let bf=b.state().unwrap().checkpoint;drop(b);let mut b=f.open(2,bf).unwrap();
    assert!(b.committed_payload(1).is_err());
    let replay=b.append_entry(&cert,&entry).unwrap();assert_eq!(b.state().unwrap().checkpoint,bf);
    assert_eq!(AppendAck::verify(&f.m,&cert,header(&entry),&replay).unwrap(),AppendAck::verify(&f.m,&cert,header(&entry),&ack2).unwrap());
    let proof=CommitCertificate::build(&f.m,&cert,header(&entry),&[ack,ack2]).unwrap();
    assert!(c.commit_entry(&proof).is_err()); // a proof alone is not local data
    let ca=a.commit_entry(&proof).unwrap();assert_eq!(a.commit_entry(&proof).unwrap(),ca);b.commit_entry(&proof).unwrap();
    assert_eq!(&*a.committed_payload(1).unwrap(),&secret);
    assert_eq!(&*b.committed_payload(1).unwrap(),&secret);
    let (entry2,ack)=a.propose_entry(&cert,b"second committed payload").unwrap();
    assert!(c.append_entry(&cert,&entry2).is_err()); // missing predecessor
    let ack2=b.append_entry(&cert,&entry2).unwrap();
    let proof2=CommitCertificate::build(&f.m,&cert,header(&entry2),&[ack,ack2]).unwrap();
    a.commit_entry(&proof2).unwrap();b.commit_entry(&proof2).unwrap();
    // Catch up a node from the exact contiguous prefix; commit later current
    // term proof makes its verified earlier prefix committed too.
    c.append_entry(&cert,&entry).unwrap();c.append_entry(&cert,&entry2).unwrap();c.commit_entry(&proof2).unwrap();
    for n in [&a,&b,&c]{
        assert_eq!(n.state().unwrap().committed.index,2);assert_eq!(&*n.committed_payload(1).unwrap(),&secret);
        assert_eq!(&*n.committed_payload(2).unwrap(),b"second committed payload");
    }
    let floor=a.state().unwrap().checkpoint;drop(a);let a=f.open(1,floor).unwrap();
    assert_eq!(a.state().unwrap().committed.index,2);
    let (old_cert,recovered)=a.accepted_artifact(1).unwrap();assert_eq!(old_cert,cert);assert_eq!(&*recovered,&*entry);
    let (resumed,_)=a.resume_election().unwrap();assert_eq!(e::Request::verify(&resumed,&f.m).unwrap().term,1);
    // Test on actual state files: no plaintext payload or recognizable
    // substring is present across any of the node journals.
    for i in 1..=3{for file in fs::read_dir(f.dir(i)).unwrap(){
        let bytes=fs::read(file.unwrap().path()).unwrap();let marker="မြန်မာ encrypted replicated payload".as_bytes();
        assert!(!bytes.windows(marker.len()).any(|b|b==marker));
        assert!(!bytes.windows(h.payload_salt.len()).any(|b|b==h.payload_salt));
        assert!(!bytes.windows(h.payload_digest.len()).any(|b|b==h.payload_digest));
    }}
}
#[test]
fn no_opaque_legacy_log_activation_conflicts_old_term_and_forged_commit_proof(){
    let f=Fixture::new();let dir=f.d.path().join("legacy");private(&dir);
    let pos=LogPosition{term:1,index:1,digest:[5;64]};
    let mut legacy=ElectionNode::create(dir,&key(1),f.m.clone(),id(1),f.signer(1),pos,pos).unwrap();
    assert!(legacy.enable_replicated_log().is_err());drop(legacy);
    let mut a=f.create(1);let mut b=f.create(2);let mut c=f.create(3);
    for n in [&mut a,&mut b,&mut c]{n.enable_replicated_log().unwrap();}
    let cert=f.elect(&mut a,&mut b);
    assert!(a.propose_entry(&cert,&vec![0;MAX_LOG_PAYLOAD+1]).is_err());
    // Disposable deliberate equivocation fixture: copy only this trusted
    // test candidate state before append and use its same key. Outside the
    // crash-fault guarantee, but correct peers reject conflicting contents.
    let fork=f.d.path().join("fork");private(&fork);let floor=a.state().unwrap().checkpoint;
    for e in fs::read_dir(f.dir(1)).unwrap(){let e=e.unwrap();fs::copy(e.path(),fork.join(e.file_name())).unwrap();}
    let mut clone=ElectionNode::open(&fork,&key(1),f.m.clone(),id(1),f.signer(1),floor).unwrap();
    let (entry,ack)=a.propose_entry(&cert,b"real").unwrap();
    let (conflicting,_)=clone.propose_entry(&cert,b"other").unwrap();
    let vote=b.append_entry(&cert,&entry).unwrap();let old=b.state().unwrap();
    assert!(b.append_entry(&cert,&conflicting).is_err());assert_eq!(b.state().unwrap(),old);
    assert!(CommitCertificate::build(&f.m,&cert,header(&conflicting),&[ack.clone(),vote.clone()]).is_err());
    let mut forged=vote.clone();let last=forged.len()-1;forged[last]^=1;
    assert!(CommitCertificate::build(&f.m,&cert,header(&entry),&[ack.clone(),forged]).is_err());
    let proof=CommitCertificate::build(&f.m,&cert,header(&entry),&[ack,vote]).unwrap();a.commit_entry(&proof).unwrap();b.commit_entry(&proof).unwrap();
    let (new_req,new_vote)=a.start_election().unwrap();let b_vote=b.grant(&new_req).unwrap().unwrap();
    let new_cert=e::certificate(&f.m,&new_req,&[new_vote,b_vote]).unwrap();
    assert!(a.propose_entry(&cert,b"stale leader").is_err());
    assert!(a.append_entry(&cert,&entry).is_err());
    // A lagging node has not retained the elected request's actual prefix.
    let (second,_)=a.propose_entry(&new_cert,b"current term").unwrap();assert!(c.append_entry(&new_cert,&second).is_err());
    assert_eq!(&*a.committed_payload(1).unwrap(),b"real");assert!(a.committed_payload(2).is_err());
    let mut bad=proof.clone();let last=bad.len()-1;bad[last]^=1;assert!(a.commit_entry(&bad).is_err());
}
#[test]
fn authenticated_ciphertext_tamper_torn_record_and_rollback_detected(){
    let f=Fixture::new();let mut a=f.create(1);let mut b=f.create(2);
    a.enable_replicated_log().unwrap();b.enable_replicated_log().unwrap();let cert=f.elect(&mut a,&mut b);
    let previous=a.state().unwrap().checkpoint;let _=a.propose_entry(&cert,b"private journal payload").unwrap();
    let latest=a.state().unwrap().checkpoint;drop(a);
    let path=f.dir(1).join(format!("state-{:020}.vote",latest.sequence));let bytes=fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();assert!(f.open(1,latest).is_err());
    fs::write(&path,&bytes[..bytes.len()-1]).unwrap();fs::set_permissions(&path,fs::Permissions::from_mode(0o600)).unwrap();assert!(f.open(1,previous).is_err());
    let mut corrupted=bytes.clone();let end=corrupted.len()-32;corrupted[end-1]^=1;
    fs::write(&path,&corrupted).unwrap();assert!(f.open(1,previous).is_err());
    // Re-MAC using the test fixture key to reach the independent AEAD
    // authentication check (rather than just failing the outer record MAC).
    let tag=hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256,&key(1)),&corrupted[..end]);
    corrupted[end..].copy_from_slice(tag.as_ref());fs::write(&path,&corrupted).unwrap();assert!(f.open(1,previous).is_err());
    fs::write(&path,&bytes).unwrap();let a=f.open(1,latest).unwrap();
    assert_eq!(a.accepted_header(1).unwrap().index,1);assert!(a.committed_payload(1).is_err());
}

#[test]
fn native_quorum_applied_database_exact_replay_and_mode_fence(){
    use atomdb::replicated_apply::{ReplicatedRawDb,Mutation,encode_batch};
    let f=Fixture::new_raw();let mut a=f.create(1);let mut b=f.create(2);let mut c=f.create(3);
    let ap=f.d.path().join("replica-a.atomdb");let bp=f.d.path().join("replica-b.atomdb");let cp=f.d.path().join("replica-c.atomdb");
    let password=b"independent raw replica test credential";
    assert!(ReplicatedRawDb::create(&ap,4096,password,None,&a).is_err());assert!(!ap.exists());
    for n in [&mut a,&mut b,&mut c]{n.enable_replicated_log().unwrap();}
    let mut da=ReplicatedRawDb::create(&ap,4096,password,None,&a).unwrap();
    let mut db=ReplicatedRawDb::create(&bp,8192,password,None,&b).unwrap();
    let mut dc=ReplicatedRawDb::create(&cp,4096,password,None,&c).unwrap();
    let cert=f.elect(&mut a,&mut b);
    let secret="မြန်မာ durable record".repeat(1000);
    let payload=encode_batch(&[Mutation::Put{key:1,value:secret.as_bytes()},Mutation::Put{key:2,value:b"two"}]).unwrap();
    let (entry,ack)=a.propose_entry(&cert,&payload).unwrap();
    assert!(!da.apply_next(&a).unwrap());assert_eq!(da.get(&a,1).unwrap(),None);
    assert!(da.apply_next(&b).is_err());assert!(da.get(&a,0).is_err());
    let back=b.append_entry(&cert,&entry).unwrap();assert!(!db.apply_next(&b).unwrap());
    let proof=CommitCertificate::build(&f.m,&cert,header(&entry),&[ack,back]).unwrap();
    a.commit_entry(&proof).unwrap();b.commit_entry(&proof).unwrap();
    assert!(da.apply_next(&a).unwrap());assert!(db.apply_next(&b).unwrap());assert!(!dc.apply_next(&c).unwrap());
    assert_eq!(da.get(&a,1).unwrap().unwrap(),secret.as_bytes());assert_eq!(db.get(&b,2).unwrap().unwrap(),b"two");
    assert!(!da.apply_next(&a).unwrap());assert_eq!(da.check(&a).unwrap(),2);assert_eq!(db.check(&b).unwrap(),2);
    let first=da.progress(&a).unwrap().applied;
    let second=encode_batch(&[Mutation::Delete{key:1},Mutation::Put{key:2,value:b"replacement"},Mutation::Put{key:u64::MAX,value:b"max"}]).unwrap();
    let (entry,ack)=a.propose_entry(&cert,&second).unwrap();let back=b.append_entry(&cert,&entry).unwrap();
    let proof=CommitCertificate::build(&f.m,&cert,header(&entry),&[ack,back]).unwrap();a.commit_entry(&proof).unwrap();b.commit_entry(&proof).unwrap();
    drop(da);drop(db);let before=fs::read(&ap).unwrap();
    assert!(atomdb::Db::open_encrypted(&ap,password,None).is_err());
    assert!(atomdb::relational::RelDb::open_encrypted(&ap,password,None).is_err());
    assert!(ReplicatedRawDb::open(&ap,password,None,&b).is_err());
    assert_eq!(fs::read(&ap).unwrap(),before);assert!(!before.windows(secret.len()).any(|w|w==secret.as_bytes()));
    let mut da=ReplicatedRawDb::open(&ap,password,None,&a).unwrap();assert_eq!(da.progress(&a).unwrap().applied,first);
    let mut db=ReplicatedRawDb::open(&bp,password,None,&b).unwrap();
    assert!(da.apply_next(&a).unwrap());assert!(db.apply_next(&b).unwrap());assert!(!da.apply_next(&a).unwrap());
    for (d,n) in [(&mut da,&a),(&mut db,&b)]{
        assert_eq!(d.get(n,1).unwrap(),None);assert_eq!(d.get(n,2).unwrap().unwrap(),b"replacement");assert_eq!(d.get(n,u64::MAX).unwrap().unwrap(),b"max");assert_eq!(d.check(n).unwrap(),2);
    }
    let state=a.state().unwrap();assert!(a.propose_entry(&cert,b"opaque malformed non-raw log").is_err());
    assert_eq!(a.state().unwrap(),state);assert!(!da.apply_next(&a).unwrap());assert_eq!(da.progress(&a).unwrap().applied.index,2);assert_eq!(da.check(&a).unwrap(),2);
    // Rebuild a fresh replica from the exact valid committed prefix without overwriting the original.
    let rebuilt=f.d.path().join("fresh-a.atomdb");let mut again=ReplicatedRawDb::create(&rebuilt,4096,password,None,&a).unwrap();
    assert!(again.apply_next(&a).unwrap());assert!(again.apply_next(&a).unwrap());assert!(!again.apply_next(&a).unwrap());
    assert_eq!(again.progress(&a).unwrap().applied,da.progress(&a).unwrap().applied);
    assert_eq!(again.get(&a,2).unwrap(),da.get(&a,2).unwrap());
}
