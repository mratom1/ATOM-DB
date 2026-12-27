//! Dedicated encrypted raw replica. Mutations are data from the node's
//! authenticated committed prefix, never direct CRUD or an election certificate.
//! Version 3 is inaccessible to ordinary raw/relational APIs. The applied
//! position and all mutations share a single native COW commit.
use crate::{Db,Error,Result,REPLICATED_RAW_VERSION};
use crate::consensus_election::{ElectionNode,LogPosition,MAX_LOG_PAYLOAD,NodeState};
use std::{fs::File,path::Path};
use zeroize::Zeroizing;

const BATCH_MAGIC:&[u8;8]=b"ATDBRAW1";
const REQUEST_MAGIC:&[u8;8]=b"ATDBREQ1";
pub const REQUEST_OVERHEAD:usize=56;
/// A remote logical operation identity, scoped to the authenticated principal.
/// The operation envelope is retained in the exact authenticated log payload.
pub fn encode_request(scope:[u8;32],nonce:[u8;16],batch:&[u8])->Result<Zeroizing<Vec<u8>>>{
    if scope==[0;32]||nonce==[0;16]||!batch.starts_with(BATCH_MAGIC)||
        batch.len().checked_add(REQUEST_OVERHEAD).is_none_or(|n|n>MAX_LOG_PAYLOAD){
        return Err(invalid("replicated request envelope bounds"));
    }
    decode_batch(batch)?;
    let mut out=Zeroizing::new(Vec::with_capacity(REQUEST_OVERHEAD+batch.len()));
    out.extend_from_slice(REQUEST_MAGIC);out.extend_from_slice(&scope);out.extend_from_slice(&nonce);out.extend_from_slice(batch);
    Ok(out)
}
pub(crate) const BARRIER_PAYLOAD:&[u8;8]=b"ATDBNOP1";
const MARKER_MAGIC:&[u8;8]=b"ATDBAPL1";
pub const MAX_BATCH_OPERATIONS:usize=4096;
const MARKER_BYTES:usize=168;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Mutation<'a>{Put{key:u64,value:&'a[u8]},Delete{key:u64}}
impl Mutation<'_>{
    fn key(self)->u64{match self{Self::Put{key,..}|Self::Delete{key}=>key}}
}
fn invalid(s:&'static str)->Error{Error::Invalid(s)}
fn validate_key(key:u64,prior:u64)->Result<()>{
    if key==0||key<=prior{Err(invalid("replicated batch keys must be nonzero and strictly ascending"))}else{Ok(())}
}
/// Canonical deterministic raw batch; input is never interpreted as executable
/// SQL or arbitrary code. Sorted unique keys; upsert/delete semantics.
pub fn encode_batch(mutations:&[Mutation<'_>])->Result<Zeroizing<Vec<u8>>>{
    if mutations.is_empty()||mutations.len()>MAX_BATCH_OPERATIONS{return Err(invalid("replicated batch operation count"));}
    let mut bytes=Zeroizing::new(Vec::with_capacity(12));bytes.extend_from_slice(BATCH_MAGIC);bytes.extend_from_slice(&(mutations.len()as u32).to_be_bytes());
    let mut prior=0;
    for &m in mutations{
        let key=m.key();validate_key(key,prior)?;prior=key;
        let extra=match m{Mutation::Put{value,..}=>13usize.checked_add(value.len()),Mutation::Delete{..}=>Some(9)}.ok_or(invalid("replicated batch length overflow"))?;
        if bytes.len().checked_add(extra).is_none_or(|n|n>MAX_LOG_PAYLOAD){return Err(invalid("replicated batch payload bound"));}
        bytes.push(if matches!(m,Mutation::Put{..}){1}else{2});bytes.extend_from_slice(&key.to_be_bytes());
        if let Mutation::Put{value,..}=m{bytes.extend_from_slice(&(value.len()as u32).to_be_bytes());bytes.extend_from_slice(value);}
    }
    Ok(bytes)
}
fn take<'a>(bytes:&mut &'a[u8],n:usize)->Result<&'a[u8]>{
    if bytes.len()<n{return Err(invalid("truncated replicated raw batch"));}
    let (head,tail)=bytes.split_at(n);*bytes=tail;Ok(head)
}
pub fn decode_batch(mut bytes:&[u8])->Result<Vec<Mutation<'_>>>{
    if bytes==BARRIER_PAYLOAD{return Ok(Vec::new());}
    if bytes.starts_with(REQUEST_MAGIC){
        if bytes.len()>MAX_LOG_PAYLOAD||bytes.len()<REQUEST_OVERHEAD+12||bytes[8..40]==[0;32]||bytes[40..56]==[0;16]||!bytes[REQUEST_OVERHEAD..].starts_with(BATCH_MAGIC){
            return Err(invalid("replicated request envelope format"));
        }
        bytes=&bytes[REQUEST_OVERHEAD..];
    }
    if bytes.len()>MAX_LOG_PAYLOAD||take(&mut bytes,8)?!=BATCH_MAGIC{return Err(invalid("replicated raw batch format/bound"));}
    let count=u32::from_be_bytes(take(&mut bytes,4)?.try_into().unwrap())as usize;
    if count==0||count>MAX_BATCH_OPERATIONS||count>bytes.len()/9{return Err(invalid("replicated batch operation count"));}
    let mut out=Vec::with_capacity(count);let mut prior=0;
    for _ in 0..count{
        let kind=take(&mut bytes,1)?[0];let key=u64::from_be_bytes(take(&mut bytes,8)?.try_into().unwrap());validate_key(key,prior)?;prior=key;
        out.push(match kind{
            1=>{let size=u32::from_be_bytes(take(&mut bytes,4)?.try_into().unwrap())as usize;Mutation::Put{key,value:take(&mut bytes,size)?}},
            2=>Mutation::Delete{key},
            _=>return Err(invalid("unknown replicated raw mutation")),
        });
    }
    if !bytes.is_empty(){return Err(invalid("trailing replicated raw batch bytes"));}
    Ok(out)
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Marker{membership:[u8;64],node:[u8;16],applied:LogPosition}
impl Marker{
    fn genesis(s:NodeState)->Self{Self{membership:s.checkpoint.membership,node:s.checkpoint.node,applied:LogPosition::GENESIS}}
    fn bytes(self)->[u8;MARKER_BYTES]{
        let mut b=[0;MARKER_BYTES];b[..8].copy_from_slice(MARKER_MAGIC);b[8..72].copy_from_slice(&self.membership);b[72..88].copy_from_slice(&self.node);
        b[88..96].copy_from_slice(&self.applied.term.to_be_bytes());b[96..104].copy_from_slice(&self.applied.index.to_be_bytes());b[104..168].copy_from_slice(&self.applied.digest);b
    }
    fn parse(b:&[u8])->Result<Self>{
        if b.len()!=MARKER_BYTES||&b[..8]!=MARKER_MAGIC{return Err(Error::Corrupt("replicated native apply marker format"));}
        let m=Self{membership:b[8..72].try_into().unwrap(),node:b[72..88].try_into().unwrap(),applied:LogPosition{term:u64::from_be_bytes(b[88..96].try_into().unwrap()),index:u64::from_be_bytes(b[96..104].try_into().unwrap()),digest:b[104..168].try_into().unwrap()}.validate()?};
        if m.membership==[0;64]||m.node==[0;16]{return Err(Error::Corrupt("replicated native apply identity"));}Ok(m)
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct ApplyProgress{pub applied:LogPosition,pub committed:LogPosition}

/// No accessor for the mutable underlying Db. A caller must have a genuine,
/// exclusive, authenticated ElectionNode handle. Mode 3 cannot be opened
/// as an embedded raw or relational DB, restored into either ordinary mode,
/// or mutated by an election certificate alone.
pub struct ReplicatedRawDb{db:Db,marker:Marker}
impl ReplicatedRawDb{
    fn state(node:&ElectionNode)->Result<NodeState>{
        if !node.replicated_log_enabled()?||!node.raw_payloads()?{return Err(invalid("native application requires activated signed raw-batch membership"));}
        node.state()
    }
    fn verify(&self,node:&ElectionNode)->Result<NodeState>{
        self.db.usable()?;
        let s=Self::state(node)?;
        if self.marker.membership!=s.checkpoint.membership||self.marker.node!=s.checkpoint.node||self.marker.applied.index>s.committed.index{
            return Err(invalid("replicated DB node/membership or committed position mismatch"));
        }
        if self.marker.applied.index!=0&&node.accepted_header(self.marker.applied.index)?.position()!=self.marker.applied{
            return Err(invalid("replicated DB applied prefix conflicts with authenticated log"));
        }
        Ok(s)
    }
    /// Creates a new file only. A committed prefix can be replayed into a
    /// fresh replica to recover without overwriting the damaged original.
    pub fn create(path:impl AsRef<Path>,ps:u32,password:&[u8],key:Option<&[u8;32]>,node:&ElectionNode)->Result<Self>{
        let marker=Marker::genesis(Self::state(node)?);
        let path=path.as_ref();let mut db=Db::create_encrypted_mode(path,ps,REPLICATED_RAW_VERSION,password,key)?;
        db.put(0,&marker.bytes())?;
        File::open(crate::backup::parent_of(path))?.sync_all()?;
        Ok(Self{db,marker})
    }
    pub fn open(path:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>,node:&ElectionNode)->Result<Self>{
        let mut db=Db::open_encrypted_mode(path,REPLICATED_RAW_VERSION,password,key)?;
        let marker=Marker::parse(&db.get(0)?.ok_or(Error::Corrupt("missing replicated native apply marker"))?)?;
        let this=Self{db,marker};this.verify(node)?;Ok(this)
    }
    pub fn progress(&self,node:&ElectionNode)->Result<ApplyProgress>{
        Ok(ApplyProgress{applied:self.marker.applied,committed:self.verify(node)?.committed})
    }
    pub fn get(&mut self,node:&ElectionNode,key:u64)->Result<Option<Vec<u8>>>{
        self.verify(node)?;if key==0{return Err(invalid("replicated native marker is reserved"));}self.db.get(key)
    }
    pub fn check(&mut self,node:&ElectionNode)->Result<u64>{
        self.verify(node)?;let actual=Marker::parse(&self.db.get(0)?.ok_or(Error::Corrupt("missing replicated native apply marker"))?)?;
        if actual!=self.marker{return Err(Error::Corrupt("replicated native apply marker changed"));}
        self.db.check()?.checked_sub(1).ok_or(Error::Corrupt("replicated native record count"))
    }
    /// Apply exactly one committed successor. The marker is part of the same
    /// native commit as all user mutations. Retrying after a successful
    /// publication advances only to the next entry, never replays effects.
    /// Invalid or non-raw opaque payload fails closed without native change.
    pub fn apply_next(&mut self,node:&ElectionNode)->Result<bool>{
        let s=self.verify(node)?;
        if self.marker.applied==s.committed{return Ok(false);}
        let index=self.marker.applied.index.checked_add(1).ok_or(invalid("replicated apply index exhausted"))?;
        let header=node.accepted_header(index)?;
        if header.previous!=self.marker.applied{return Err(invalid("replicated native apply predecessor mismatch"));}
        let payload=node.committed_payload(index)?;let mutations=decode_batch(&payload)?;
        let next=Marker{applied:header.position(),..self.marker};
        let mut tx=self.db.transaction()?;
        for m in mutations{match m{Mutation::Put{key,value}=>tx.put(key,value)?,Mutation::Delete{key}=>{tx.delete(key)?;}}}
        tx.put(0,&next.bytes())?;
        tx.commit()?;
        self.marker=next;Ok(true)
    }
}
#[cfg(test)]
pub(crate) fn crash_at(stage:&str){
    if std::env::var("ATOMDB_TEST_APPLY_CRASH").as_deref()==Ok(stage){std::process::exit(if stage=="before_native_header"{93}else{94});}
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn strict_bounded_batch_roundtrip(){
        let ops=[Mutation::Put{key:1,value:b"hi"},Mutation::Delete{key:3}];
        let b=encode_batch(&ops).unwrap();assert_eq!(decode_batch(&b).unwrap(),ops);
        let wrapped=encode_request([1;32],[2;16],&b).unwrap();assert_eq!(decode_batch(&wrapped).unwrap(),ops);
        assert!(encode_request([0;32],[2;16],&b).is_err());assert!(encode_request([1;32],[0;16],&b).is_err());
        assert!(encode_request([1;32],[2;16],BARRIER_PAYLOAD).is_err());
        assert!(encode_request([1;32],[2;16],&wrapped).is_err());
        for n in 0..wrapped.len(){assert!(decode_batch(&wrapped[..n]).is_err());}
        for n in 0..b.len(){assert!(decode_batch(&b[..n]).is_err());}
        let mut extra=b.to_vec();extra.push(0);assert!(decode_batch(&extra).is_err());
        assert!(encode_batch(&[Mutation::Delete{key:0}]).is_err());
        assert!(encode_batch(&[Mutation::Delete{key:1},Mutation::Delete{key:1}]).is_err());
        assert!(encode_batch(&[Mutation::Put{key:1,value:&vec![0;MAX_LOG_PAYLOAD]}]).is_err());
    }

    use crate::{consensus_election::{self as e,Member,Membership,VerifiedMembership,Checkpoint,CommitCertificate,ENTRY_HEADER_BYTES},pq_identity::OwnerSigningKey};
    use std::{fs,os::unix::fs::PermissionsExt,path::PathBuf,process::Command};
    const CLUSTER:[u8;32]=[0x73;32];
    const PASSWORD:&[u8]=b"native replicated crash fixture only";
    fn open_node(p:&Path)->ElectionNode{
        let artifact=fs::read(p.join("membership")).unwrap();
        let m=VerifiedMembership::verify(&artifact,&fs::read(p.join("owner.pub")).unwrap(),CLUSTER,1,VerifiedMembership::artifact_digest(&artifact)).unwrap();
        let signer=OwnerSigningKey::from_pkcs8(&fs::read(p.join("node.der")).unwrap()).unwrap();
        let floor=Checkpoint::from_bytes(&fs::read(p.join("floor")).unwrap()).unwrap();
        ElectionNode::open(p.join("node"),&[0x31;32],m,[1;16],signer,floor).unwrap()
    }
    #[test]
    #[ignore="intentional native replica apply process crash helper"]
    fn apply_crash_child(){
        let p=PathBuf::from(std::env::var("ATOMDB_TEST_NATIVE_APPLY_DIR").unwrap());
        let n=open_node(&p);let mut d=ReplicatedRawDb::open(p.join("replica.atomdb"),PASSWORD,None,&n).unwrap();
        d.apply_next(&n).unwrap();panic!("native apply fault did not terminate");
    }
    #[test]
    fn atomic_apply_process_crash_old_or_exact_new_marker_and_data(){
        let temp=tempfile::tempdir().unwrap();let p=temp.path();
        let owner=OwnerSigningKey::generate().unwrap();let peer=OwnerSigningKey::generate().unwrap();let third=OwnerSigningKey::generate().unwrap();
        let out=Command::new("openssl").args(["genpkey","-algorithm","ML-DSA-65","-outform","DER","-out"]).arg(p.join("node.der")).output().unwrap();
        assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));
        let leader=OwnerSigningKey::from_pkcs8(&fs::read(p.join("node.der")).unwrap()).unwrap();
        let member=|i,s:&OwnerSigningKey|Member{id:[i;16],public_key:s.public_key().unwrap()};
        let artifact=Membership::new_raw(CLUSTER,1,vec![member(1,&leader),member(2,&peer),member(3,&third)]).unwrap().sign(&owner).unwrap();
        let m=VerifiedMembership::verify(&artifact,&owner.public_key().unwrap(),CLUSTER,1,VerifiedMembership::artifact_digest(&artifact)).unwrap();
        fs::write(p.join("membership"),artifact).unwrap();fs::write(p.join("owner.pub"),owner.public_key().unwrap()).unwrap();
        for name in ["node","peer"]{let path=p.join(name);fs::create_dir(&path).unwrap();fs::set_permissions(path,fs::Permissions::from_mode(0o700)).unwrap();}
        let mut a=ElectionNode::create(p.join("node"),&[0x31;32],m.clone(),[1;16],leader,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        let mut b=ElectionNode::create(p.join("peer"),&[0x32;32],m.clone(),[2;16],peer,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        a.enable_replicated_log().unwrap();b.enable_replicated_log().unwrap();
        let (req,v)=a.start_election().unwrap();let other=b.grant(&req).unwrap().unwrap();let cert=e::certificate(&m,&req,&[v,other]).unwrap();
        let mut db=ReplicatedRawDb::create(p.join("replica.atomdb"),4096,PASSWORD,None,&a).unwrap();
        for ops in [
            [Mutation::Put{key:1,value:b"old"},Mutation::Put{key:2,value:b"old"}],
            [Mutation::Delete{key:1},Mutation::Put{key:2,value:b"new"}],
        ]{
            let payload=encode_batch(&ops).unwrap();let (entry,ack)=a.propose_entry(&cert,&payload).unwrap();let back=b.append_entry(&cert,&entry).unwrap();
            let proof=CommitCertificate::build(&m,&cert,&entry[..ENTRY_HEADER_BYTES],&[ack,back]).unwrap();a.commit_entry(&proof).unwrap();b.commit_entry(&proof).unwrap();
        }
        assert!(db.apply_next(&a).unwrap());assert_eq!(db.progress(&a).unwrap().applied.index,1);
        fs::write(p.join("floor"),a.state().unwrap().checkpoint.to_bytes()).unwrap();drop(db);drop(a);
        let fault=|stage:&str,code:i32|{
            let s=Command::new(std::env::current_exe().unwrap()).args(["--exact","replicated_apply::tests::apply_crash_child","--ignored","--nocapture"])
                .env("ATOMDB_TEST_NATIVE_APPLY_DIR",p).env("ATOMDB_TEST_APPLY_CRASH",stage).status().unwrap();
            assert_eq!(s.code(),Some(code));
        };
        fault("before_native_header",93);
        {let n=open_node(p);let mut db=ReplicatedRawDb::open(p.join("replica.atomdb"),PASSWORD,None,&n).unwrap();
         assert_eq!(db.progress(&n).unwrap().applied.index,1);assert_eq!(db.get(&n,1).unwrap().unwrap(),b"old");assert_eq!(db.get(&n,2).unwrap().unwrap(),b"old");assert_eq!(db.check(&n).unwrap(),2);}
        fault("after_native_header",94);
        let n=open_node(p);let mut db=ReplicatedRawDb::open(p.join("replica.atomdb"),PASSWORD,None,&n).unwrap();
        assert_eq!(db.progress(&n).unwrap().applied.index,2);assert_eq!(db.get(&n,1).unwrap(),None);assert_eq!(db.get(&n,2).unwrap().unwrap(),b"new");
        assert_eq!(db.check(&n).unwrap(),1);assert!(!db.apply_next(&n).unwrap());
    }
}
