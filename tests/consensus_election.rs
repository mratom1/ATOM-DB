#![cfg(all(unix,feature="pq-identity"))]
use atomdb::{consensus_election::{self as e,Checkpoint,ElectionNode,LogPosition,Member,Membership,Request,VerifiedMembership},pq_identity::OwnerSigningKey};
use std::{fs,os::unix::fs::PermissionsExt,path::{Path,PathBuf}};
const CLUSTER:[u8;32]=[0x31;32];
fn id(i:u8)->[u8;16]{[i;16]}
fn key(i:u8)->[u8;32]{[i+10;32]}
fn pos(term:u64,index:u64,value:u8)->LogPosition{LogPosition{term,index,digest:[value;64]}}
fn private(p:&Path){fs::create_dir(p).unwrap();fs::set_permissions(p,fs::Permissions::from_mode(0o700)).unwrap();}
struct Fixture{_d:tempfile::TempDir,dirs:Vec<PathBuf>,m:VerifiedMembership,keys:Vec<Vec<u8>>}
impl Fixture{
    fn new()->Self{
        let d=tempfile::tempdir().unwrap();let owner=OwnerSigningKey::generate().unwrap();
        // Generate actual separate PKCS8 files for independently reopening nodes.
        let mut keys=Vec::new();let mut members=Vec::new();let mut dirs=Vec::new();
        for i in 1..=3{
            let der=d.path().join(format!("key{i}.der"));
            let out=std::process::Command::new("openssl").args(["genpkey","-algorithm","ML-DSA-65","-outform","DER","-out"]).arg(&der).output().unwrap();
            assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));
            let b=fs::read(der).unwrap();let s=OwnerSigningKey::from_pkcs8(&b).unwrap();
            members.push(Member{id:id(i),public_key:s.public_key().unwrap()});keys.push(b);
            let dir=d.path().join(format!("node{i}"));private(&dir);dirs.push(dir);
        }
        let artifact=Membership::new(CLUSTER,1,members).unwrap().sign(&owner).unwrap();
        let m=VerifiedMembership::verify(&artifact,&owner.public_key().unwrap(),CLUSTER,1,VerifiedMembership::artifact_digest(&artifact)).unwrap();
        Self{_d:d,dirs,m,keys}
    }
    fn signer(&self,i:u8)->OwnerSigningKey{OwnerSigningKey::from_pkcs8(&self.keys[(i-1)as usize]).unwrap()}
    fn dir(&self,i:u8)->&Path{&self.dirs[(i-1)as usize]}
    fn create(&self,i:u8,last:LogPosition,committed:LogPosition)->ElectionNode{
        ElectionNode::create(self.dir(i),&key(i),self.m.clone(),id(i),self.signer(i),last,committed).unwrap()
    }
    fn open(&self,i:u8,floor:Checkpoint)->atomdb::Result<ElectionNode>{ElectionNode::open(self.dir(i),&key(i),self.m.clone(),id(i),self.signer(i),floor)}
}
#[test]
fn membership_pinned_canonical_distinct_and_domain_separated(){
    let authority=OwnerSigningKey::generate().unwrap();
    let keys:Vec<_>=(0..3).map(|_|OwnerSigningKey::generate().unwrap().public_key().unwrap()).collect();
    let members:Vec<_>=(1..=3).rev().map(|i|Member{id:id(i),public_key:keys[(i-1) as usize]}).collect();
    let m=Membership::new(CLUSTER,1,members.clone()).unwrap();assert_eq!(m.members()[0].id,id(1));
    let signed=m.sign(&authority).unwrap();let p=authority.public_key().unwrap();let pin=VerifiedMembership::artifact_digest(&signed);
    assert_eq!(VerifiedMembership::verify(&signed,&p,CLUSTER,1,pin).unwrap().quorum(),2);
    assert!(VerifiedMembership::verify(&signed,&p,[0x32;32],1,pin).is_err());
    assert!(VerifiedMembership::verify(&signed,&p,CLUSTER,2,pin).is_err());
    assert!(VerifiedMembership::verify(&signed,&p,CLUSTER,1,[0;64]).is_err());
    let mut broken=signed.clone();broken[60]^=1;
    assert!(VerifiedMembership::verify(&broken,&p,CLUSTER,1,VerifiedMembership::artifact_digest(&broken)).is_err());
    let mut duplicate=members.clone();duplicate[0].public_key=duplicate[1].public_key;
    assert!(Membership::new(CLUSTER,1,duplicate).is_err());
    let mut duplicate=members.clone();duplicate[0].id=duplicate[1].id;
    assert!(Membership::new(CLUSTER,1,duplicate).is_err());
    assert!(Membership::new(CLUSTER,1,members[..2].to_vec()).is_err());
    let mut same=members; same[0].public_key=p;assert!(Membership::new(CLUSTER,1,same).unwrap().sign(&authority).is_err());
}
#[test]
fn split_vote_minority_restart_replay_exact_quorum_and_term_fencing(){
    let f=Fixture::new();let mut a=f.create(1,LogPosition::GENESIS,LogPosition::GENESIS);
    let mut b=f.create(2,LogPosition::GENESIS,LogPosition::GENESIS);let mut c=f.create(3,LogPosition::GENESIS,LogPosition::GENESIS);
    let (ra,va)=a.start_election().unwrap();let (rb,vb)=b.start_election().unwrap();
    assert_eq!(Request::verify(&ra,&f.m).unwrap().term,1);assert_eq!(Request::verify(&rb,&f.m).unwrap().term,1);
    assert!(e::certificate(&f.m,&ra,&[va.clone()]).is_err());
    assert!(e::certificate(&f.m,&ra,&[va.clone(),va.clone()]).is_err());
    assert!(e::certificate(&f.m,&ra,&[va.clone(),vb.clone()]).is_err());
    assert!(a.grant(&rb).unwrap().is_none());assert!(b.grant(&ra).unwrap().is_none());
    let cv=c.grant(&ra).unwrap().unwrap();let floor=c.state().unwrap().checkpoint;drop(c);
    let mut c=f.open(3,floor).unwrap();assert!(c.grant(&rb).unwrap().is_none());
    assert_eq!(c.state().unwrap().checkpoint,floor);
    let retry=c.grant(&ra).unwrap().unwrap();assert_eq!(c.state().unwrap().checkpoint,floor);
    let cert=e::certificate(&f.m,&ra,&[retry,va.clone()]).unwrap();
    assert_eq!(e::verify_certificate(&f.m,&cert).unwrap().candidate,id(1));
    assert!(e::certificate(&f.m,&rb,&[vb,cv]).is_err());
    let af=a.state().unwrap().checkpoint;drop(a);let a=f.open(1,af).unwrap();
    let (resume,self_vote)=a.resume_election().unwrap();assert_eq!(Request::verify(&resume,&f.m).unwrap(),Request::verify(&ra,&f.m).unwrap());
    assert!(e::certificate(&f.m,&resume,&[self_vote]).is_err());
    let (rb2,vb2)=b.start_election().unwrap();let v2=c.grant(&rb2).unwrap().unwrap();
    let cert2=e::certificate(&f.m,&rb2,&[vb2,v2]).unwrap();
    assert_eq!(e::verify_certificate(&f.m,&cert2).unwrap().term,2);
    assert_eq!(e::verify_certificate(&f.m,&cert2).unwrap().candidate,id(2));
    assert!(c.grant(&ra).unwrap().is_none());
    // Historical certificates deliberately do not imply a current lease.
    assert_eq!(e::verify_certificate(&f.m,&cert).unwrap().term,1);
    let mut bad=cert2.clone();let last=bad.len()-1;bad[last]^=1;assert!(e::verify_certificate(&f.m,&bad).is_err());
}
#[test]
fn log_freshness_equal_position_fork_committed_prefix_and_invalid_request(){
    let f=Fixture::new();let mut a=f.create(1,pos(1,2,2),LogPosition::GENESIS);
    let mut b=f.create(2,pos(1,3,3),LogPosition::GENESIS);let mut c=f.create(3,pos(1,3,9),LogPosition::GENESIS);
    let (ra,_)=a.start_election().unwrap();
    let mut forged=ra.clone();forged[100]^=1;
    let old=b.state().unwrap();assert!(b.grant(&forged).is_err());assert_eq!(b.state().unwrap(),old);
    assert!(b.grant(&ra).unwrap().is_none());assert_eq!(b.state().unwrap().term,2);
    assert_eq!(b.state().unwrap().voted_for,None);
    let (rc,_)=c.start_election().unwrap();assert_eq!(Request::verify(&rc,&f.m).unwrap().term,2);
    assert!(b.grant(&rc).unwrap().is_none()); // equal position, different digest
    assert_eq!(b.state().unwrap().voted_for,None);
    let (rb,_)=b.start_election().unwrap();assert!(a.grant(&rb).unwrap().is_some()); // newer accepted position
    let f=Fixture::new();let mut a=f.create(1,pos(1,2,2),pos(1,1,1));
    let mut b=f.create(2,pos(1,2,2),pos(1,1,9));
    let (r,_)=a.start_election().unwrap();assert!(b.grant(&r).unwrap().is_none()); // unproved committed prefix
}
#[test]
fn authenticated_record_tamper_torn_floor_rollback_and_exclusive_lock(){
    let f=Fixture::new();let mut a=f.create(1,LogPosition::GENESIS,LogPosition::GENESIS);
    let first=a.state().unwrap().checkpoint;assert!(f.open(1,first).is_err());
    a.start_election().unwrap();let second=a.state().unwrap().checkpoint;drop(a);
    let path=f.dir(1).join("state-00000000000000000002.vote");let bytes=fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();assert!(f.open(1,second).is_err());
    // An older independent anchor cannot detect tail deletion; external
    // preservation of the latest exact floor is mandatory.
    assert_eq!(f.open(1,first).unwrap().state().unwrap().term,0);
    fs::write(&path,&bytes[..bytes.len()-1]).unwrap();fs::set_permissions(&path,fs::Permissions::from_mode(0o600)).unwrap();
    assert!(f.open(1,first).is_err());
    let mut corrupt=bytes.clone();corrupt[104]^=1;fs::write(&path,&corrupt).unwrap();assert!(f.open(1,first).is_err());
    fs::write(&path,&bytes).unwrap();let a=f.open(1,second).unwrap();assert_eq!(a.state().unwrap().term,1);drop(a);
    let mut wrong=second;wrong.tag[0]^=1;assert!(f.open(1,wrong).is_err());
    let orphan=f.dir(1).join(".atom-election-stage-test");fs::write(&orphan,b"partial").unwrap();fs::set_permissions(orphan,fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(f.open(1,second).unwrap().state().unwrap().checkpoint,second);
    assert!(ElectionNode::open(f.dir(1),&key(2),f.m.clone(),id(1),f.signer(1),second).is_err());
    assert!(ElectionNode::open(f.dir(1),&key(1),f.m.clone(),id(1),f.signer(2),second).is_err());
}
