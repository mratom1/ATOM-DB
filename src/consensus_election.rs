//! Fixed-membership, crash-fault election certificates. No replicated-log
//! append, writer fencing, lease, writable promotion or DB mutation is
//! implemented by this module. Keys/nodes are trusted non-Byzantine actors;
//! external exact state floors are required across restarts against rollback.
use crate::{Error,Result,pq_identity::{self,OwnerSigningKey,PUBLIC_KEY_BYTES,SIGNATURE_BYTES}};
use aws_lc_rs::hmac;
use blake2::{Blake2b512,Digest};
use std::{collections::BTreeSet,fs::{self,File,OpenOptions},io::{Read,Write},path::{Path,PathBuf},
    os::unix::fs::{MetadataExt,OpenOptionsExt,PermissionsExt}};
use zeroize::Zeroizing;

pub type NodeId=[u8;16];
pub const MAX_MEMBERS:usize=15;
const MEMBERS_MAGIC:&[u8;8]=b"ATELECT1";
const MH:usize=8+32+8+2;
const ME:usize=16+PUBLIC_KEY_BYTES;
pub const MAX_MEMBERSHIP_BYTES:usize=MH+ME*MAX_MEMBERS+SIGNATURE_BYTES;
const POSITION_BYTES:usize=80;
const REQUEST_MAGIC:&[u8;8]=b"ATELREQ1";
const REQUEST_BODY:usize=8+64+8+16+POSITION_BYTES*2;
pub const REQUEST_BYTES:usize=REQUEST_BODY+SIGNATURE_BYTES;
const VOTE_MAGIC:&[u8;8]=b"ATELVOT1";
const VOTE_BODY:usize=8+64+8+16+16+64;
pub const VOTE_BYTES:usize=VOTE_BODY+SIGNATURE_BYTES;
const CERT_MAGIC:&[u8;8]=b"ATELCER1";
pub const MAX_CERTIFICATE_BYTES:usize=8+2+REQUEST_BYTES+VOTE_BYTES*MAX_MEMBERS;
const RECORD_MAGIC:&[u8;8]=b"ATELSTA1";
const RECORD_BODY:usize=8+64+16+8+8+16+64+POSITION_BYTES*2+32;
const RECORD_BYTES:usize=RECORD_BODY+32;
const CHECK_MAGIC:&[u8;8]=b"ATELPIN1";
pub const CHECKPOINT_BYTES:usize=8+64+16+8+32;
const LOCK:&str="ELECTION.LOCK";
const STAGE:&str=".atom-election-stage-";
const MAX_RECORDS:u64=65536;
const MAX_STAGING:usize=64;
fn digest(b:&[u8])->[u8;64]{Blake2b512::digest(b).into()}
fn invalid(s:&'static str)->Error{Error::Invalid(s)}

#[derive(Clone,Debug,Eq,PartialEq)]
pub struct Member{pub id:NodeId,pub public_key:[u8;PUBLIC_KEY_BYTES]}
#[derive(Clone,Debug,Eq,PartialEq)]
pub struct Membership{cluster:[u8;32],epoch:u64,members:Vec<Member>}
impl Membership{
    pub fn new(cluster:[u8;32],epoch:u64,mut members:Vec<Member>)->Result<Self>{
        if cluster==[0;32]||epoch==0||members.len()<3||members.len()>MAX_MEMBERS||members.len()%2==0{
            return Err(invalid("election requires fixed odd membership of 3..15 nodes, nonzero cluster and epoch"));
        }
        members.sort_unstable_by_key(|m|m.id);
        let mut ids=BTreeSet::new();let mut keys=BTreeSet::new();
        for m in &members{
            if m.id==[0;16]||m.public_key.iter().all(|b|*b==0)||!ids.insert(m.id)||!keys.insert(m.public_key){
                return Err(invalid("zero or duplicate election node identity/key"));
            }
        }
        Ok(Self{cluster,epoch,members})
    }
    pub fn members(&self)->&[Member]{&self.members}
    fn body(&self)->Vec<u8>{
        let mut b=Vec::with_capacity(MH+self.members.len()*ME);
        b.extend_from_slice(MEMBERS_MAGIC);b.extend_from_slice(&self.cluster);b.extend_from_slice(&self.epoch.to_be_bytes());
        b.extend_from_slice(&(self.members.len()as u16).to_be_bytes());
        for m in &self.members{b.extend_from_slice(&m.id);b.extend_from_slice(&m.public_key);}
        b
    }
    pub fn sign(&self,authority:&OwnerSigningKey)->Result<Vec<u8>>{
        let public=authority.public_key()?;
        if self.members.iter().any(|m|public==m.public_key){
            return Err(invalid("membership authority must differ from every node key"));
        }
        let mut body=self.body();let sig=authority.sign_election_body(1,&body)?;body.extend_from_slice(&sig);Ok(body)
    }
    fn parse(b:&[u8])->Result<Self>{
        if b.len()<MH||&b[..8]!=MEMBERS_MAGIC{return Err(invalid("election membership header"));}
        let n=u16::from_be_bytes(b[48..50].try_into().unwrap())as usize;
        if n>MAX_MEMBERS||b.len()!=MH+n*ME{return Err(invalid("election membership length"));}
        let members=b[MH..].chunks_exact(ME).map(|m|Member{id:m[..16].try_into().unwrap(),public_key:m[16..].try_into().unwrap()}).collect();
        let out=Self::new(b[8..40].try_into().unwrap(),u64::from_be_bytes(b[40..48].try_into().unwrap()),members)?;
        if out.body()!=b{return Err(invalid("noncanonical election membership"));}
        Ok(out)
    }
}
#[derive(Clone,Debug)]
pub struct VerifiedMembership{membership:Membership,pin:[u8;64]}
impl VerifiedMembership{
    pub fn verify(artifact:&[u8],authority_key:&[u8],cluster:[u8;32],epoch:u64,pin:[u8;64])->Result<Self>{
        if artifact.len()<MH+3*ME+SIGNATURE_BYTES||artifact.len()>MAX_MEMBERSHIP_BYTES||pin==[0;64]||digest(artifact)!=pin{
            return Err(invalid("election membership exact independent pin/size mismatch"));
        }
        let end=artifact.len()-SIGNATURE_BYTES;let membership=Membership::parse(&artifact[..end])?;
        if membership.cluster!=cluster||membership.epoch!=epoch||membership.members.iter().any(|m|m.public_key.as_slice()==authority_key){
            return Err(invalid("election membership identity or authority separation"));
        }
        pq_identity::verify_election_body(1,authority_key,&artifact[..end],&artifact[end..])?;
        Ok(Self{membership,pin})
    }
    pub fn artifact_digest(artifact:&[u8])->[u8;64]{digest(artifact)}
    pub fn pin(&self)->[u8;64]{self.pin}
    pub fn quorum(&self)->usize{self.membership.members.len()/2+1}
    pub fn members(&self)->&[Member]{self.membership.members()}
    pub fn key(&self,id:NodeId)->Result<&[u8;PUBLIC_KEY_BYTES]>{
        self.membership.members.iter().find(|m|m.id==id).map(|m|&m.public_key).ok_or(invalid("node absent from pinned membership"))
    }
    fn node_key(&self,id:NodeId,signer:&OwnerSigningKey)->Result<()>{
        if self.key(id)?!=&signer.public_key()?{return Err(invalid("node signer differs from pinned membership"));}
        Ok(())
    }
}

/// Operator-provisioned exact initial log metadata. Until a native replicated
/// log is integrated there is deliberately no API to append/commit entries.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct LogPosition{pub term:u64,pub index:u64,pub digest:[u8;64]}
impl LogPosition{
    pub const GENESIS:Self=Self{term:0,index:0,digest:[0;64]};
    pub fn validate(self)->Result<Self>{
        if self==Self::GENESIS||self.term>0&&self.index>0&&self.digest!=[0;64]{Ok(self)}
        else{Err(invalid("noncanonical election log position"))}
    }
    fn bytes(self)->[u8;POSITION_BYTES]{
        let mut b=[0;POSITION_BYTES];b[..8].copy_from_slice(&self.term.to_be_bytes());b[8..16].copy_from_slice(&self.index.to_be_bytes());b[16..].copy_from_slice(&self.digest);b
    }
    fn parse(b:&[u8])->Result<Self>{
        if b.len()!=POSITION_BYTES{return Err(invalid("election log position length"));}
        Self{term:u64::from_be_bytes(b[..8].try_into().unwrap()),index:u64::from_be_bytes(b[8..16].try_into().unwrap()),digest:b[16..].try_into().unwrap()}.validate()
    }
}
fn validate_log(last:LogPosition,committed:LogPosition)->Result<()>{
    last.validate()?;committed.validate()?;
    if committed.index>last.index||committed.term>last.term||committed.index==last.index&&committed!=last{
        return Err(invalid("election committed position inconsistent with last log"));
    }
    Ok(())
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Request{pub membership:[u8;64],pub term:u64,pub candidate:NodeId,pub last:LogPosition,pub committed:LogPosition}
impl Request{
    fn body(self)->Vec<u8>{
        let mut b=Vec::with_capacity(REQUEST_BODY);b.extend_from_slice(REQUEST_MAGIC);b.extend_from_slice(&self.membership);b.extend_from_slice(&self.term.to_be_bytes());b.extend_from_slice(&self.candidate);b.extend_from_slice(&self.last.bytes());b.extend_from_slice(&self.committed.bytes());b
    }
    fn check(self,m:&VerifiedMembership)->Result<Self>{
        if self.membership!=m.pin||self.term==0||self.term<=self.last.term{return Err(invalid("election request identity or term"));}
        m.key(self.candidate)?;validate_log(self.last,self.committed)?;Ok(self)
    }
    fn sign(self,m:&VerifiedMembership,signer:&OwnerSigningKey)->Result<Vec<u8>>{
        self.check(m)?;m.node_key(self.candidate,signer)?;
        let mut b=self.body();let sig=signer.sign_election_body(2,&b)?;b.extend_from_slice(&sig);Ok(b)
    }
    pub fn verify(artifact:&[u8],m:&VerifiedMembership)->Result<Self>{
        if artifact.len()!=REQUEST_BYTES||&artifact[..8]!=REQUEST_MAGIC{return Err(invalid("election request format"));}
        let r=Self{membership:artifact[8..72].try_into().unwrap(),term:u64::from_be_bytes(artifact[72..80].try_into().unwrap()),
            candidate:artifact[80..96].try_into().unwrap(),last:LogPosition::parse(&artifact[96..176])?,committed:LogPosition::parse(&artifact[176..256])?}.check(m)?;
        pq_identity::verify_election_body(2,m.key(r.candidate)?,&artifact[..REQUEST_BODY],&artifact[REQUEST_BODY..])?;Ok(r)
    }
    pub fn request_digest(self)->[u8;64]{digest(&self.body())}
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Vote{pub voter:NodeId,pub candidate:NodeId,pub term:u64,pub request_digest:[u8;64]}
impl Vote{
    fn new(voter:NodeId,r:Request)->Self{Self{voter,candidate:r.candidate,term:r.term,request_digest:r.request_digest()}}
    fn body(self,m:&VerifiedMembership)->Vec<u8>{
        let mut b=Vec::with_capacity(VOTE_BODY);b.extend_from_slice(VOTE_MAGIC);b.extend_from_slice(&m.pin);
        b.extend_from_slice(&self.term.to_be_bytes());b.extend_from_slice(&self.voter);b.extend_from_slice(&self.candidate);b.extend_from_slice(&self.request_digest);b
    }
    fn sign(self,m:&VerifiedMembership,signer:&OwnerSigningKey)->Result<Vec<u8>>{
        m.node_key(self.voter,signer)?;let mut b=self.body(m);let sig=signer.sign_election_body(3,&b)?;b.extend_from_slice(&sig);Ok(b)
    }
    pub fn verify(artifact:&[u8],m:&VerifiedMembership,r:Request)->Result<Self>{
        r.check(m)?;
        if artifact.len()!=VOTE_BYTES||&artifact[..8]!=VOTE_MAGIC||artifact[8..72]!=m.pin{return Err(invalid("election vote format or membership"));}
        let v=Self{term:u64::from_be_bytes(artifact[72..80].try_into().unwrap()),voter:artifact[80..96].try_into().unwrap(),
            candidate:artifact[96..112].try_into().unwrap(),request_digest:artifact[112..176].try_into().unwrap()};
        if v!=Self::new(v.voter,r){return Err(invalid("election vote does not bind exact request"));}
        pq_identity::verify_election_body(3,m.key(v.voter)?,&artifact[..VOTE_BODY],&artifact[VOTE_BODY..])?;Ok(v)
    }
}
/// Construct a historical majority election proof. It is NOT a current
/// leadership lease, permission to write, failover or a commit certificate.
pub fn certificate(m:&VerifiedMembership,request:&[u8],votes:&[Vec<u8>])->Result<Vec<u8>>{
    let r=Request::verify(request,m)?;
    if votes.len()<m.quorum()||votes.len()>m.membership.members.len(){return Err(invalid("election has no bounded majority"));}
    let mut sorted=Vec::with_capacity(votes.len());let mut seen=BTreeSet::new();
    for v in votes{let vote=Vote::verify(v,m,r)?;if !seen.insert(vote.voter){return Err(invalid("duplicate election vote"));}sorted.push((vote.voter,v));}
    if !seen.contains(&r.candidate){return Err(invalid("election certificate missing durable candidate self-vote"));}
    sorted.sort_unstable_by_key(|v|v.0);
    let mut out=Vec::with_capacity(10+REQUEST_BYTES+votes.len()*VOTE_BYTES);
    out.extend_from_slice(CERT_MAGIC);out.extend_from_slice(&(votes.len()as u16).to_be_bytes());out.extend_from_slice(request);
    for (_,v) in sorted{out.extend_from_slice(v);}
    Ok(out)
}
pub fn verify_certificate(m:&VerifiedMembership,artifact:&[u8])->Result<Request>{
    if artifact.len()<10+REQUEST_BYTES||artifact.len()>MAX_CERTIFICATE_BYTES||&artifact[..8]!=CERT_MAGIC{return Err(invalid("election certificate format"));}
    let n=u16::from_be_bytes(artifact[8..10].try_into().unwrap())as usize;
    if n<m.quorum()||n>m.membership.members.len()||artifact.len()!=10+REQUEST_BYTES+n*VOTE_BYTES{return Err(invalid("election certificate length/quorum"));}
    let request=&artifact[10..10+REQUEST_BYTES];
    let votes:Vec<Vec<u8>>=artifact[10+REQUEST_BYTES..].chunks_exact(VOTE_BYTES).map(|b|b.to_vec()).collect();
    if certificate(m,request,&votes)?!=artifact{return Err(invalid("noncanonical election certificate"));}
    Request::verify(request,m)
}

#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Checkpoint{pub membership:[u8;64],pub node:NodeId,pub sequence:u64,pub tag:[u8;32]}
impl Checkpoint{
    pub fn to_bytes(self)->[u8;CHECKPOINT_BYTES]{
        let mut b=[0;CHECKPOINT_BYTES];b[..8].copy_from_slice(CHECK_MAGIC);b[8..72].copy_from_slice(&self.membership);b[72..88].copy_from_slice(&self.node);b[88..96].copy_from_slice(&self.sequence.to_be_bytes());b[96..].copy_from_slice(&self.tag);b
    }
    pub fn from_bytes(b:&[u8])->Result<Self>{
        if b.len()!=CHECKPOINT_BYTES||&b[..8]!=CHECK_MAGIC{return Err(invalid("election checkpoint format"));}
        let c=Self{membership:b[8..72].try_into().unwrap(),node:b[72..88].try_into().unwrap(),sequence:u64::from_be_bytes(b[88..96].try_into().unwrap()),tag:b[96..].try_into().unwrap()};
        if c.membership==[0;64]||c.node==[0;16]||c.sequence==0||c.sequence>MAX_RECORDS||c.tag==[0;32]{return Err(invalid("election checkpoint fields"));}
        Ok(c)
    }
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct NodeState{pub checkpoint:Checkpoint,pub term:u64,pub voted_for:Option<NodeId>,pub request_digest:[u8;64],pub last:LogPosition,pub committed:LogPosition}
fn record(s:NodeState,previous:[u8;32],key:&[u8;32])->Vec<u8>{
    let mut b=Vec::with_capacity(RECORD_BYTES);b.extend_from_slice(RECORD_MAGIC);
    b.extend_from_slice(&s.checkpoint.membership);b.extend_from_slice(&s.checkpoint.node);b.extend_from_slice(&s.checkpoint.sequence.to_be_bytes());
    b.extend_from_slice(&s.term.to_be_bytes());b.extend_from_slice(&s.voted_for.unwrap_or([0;16]));b.extend_from_slice(&s.request_digest);
    b.extend_from_slice(&s.last.bytes());b.extend_from_slice(&s.committed.bytes());b.extend_from_slice(&previous);
    let tag=hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256,key),&b);b.extend_from_slice(tag.as_ref());b
}
fn decode(b:&[u8],key:&[u8;32],m:&VerifiedMembership,id:NodeId)->Result<(NodeState,[u8;32])>{
    if b.len()!=RECORD_BYTES||&b[..8]!=RECORD_MAGIC||b[8..72]!=m.pin||b[72..88]!=id{return Err(Error::Corrupt("election state record format/identity"));}
    hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256,key),&b[..RECORD_BODY],&b[RECORD_BODY..])
        .map_err(|_|Error::Corrupt("election state record authentication"))?;
    let c=Checkpoint{membership:m.pin,node:id,sequence:u64::from_be_bytes(b[88..96].try_into().unwrap()),tag:b[RECORD_BODY..].try_into().unwrap()};
    Checkpoint::from_bytes(&c.to_bytes())?;
    let term=u64::from_be_bytes(b[96..104].try_into().unwrap());
    let vote:NodeId=b[104..120].try_into().unwrap();let request_digest:[u8;64]=b[120..184].try_into().unwrap();
    let last=LogPosition::parse(&b[184..264])?;let committed=LogPosition::parse(&b[264..344])?;
    validate_log(last,committed)?;
    if (vote==[0;16])!=(request_digest==[0;64])||vote!=[0;16]&&(term==0||term<=last.term)||term<last.term{
        return Err(Error::Corrupt("election state invalid durable term/vote"));
    }
    let voted_for=if vote==[0;16]{None}else{m.key(vote)?;Some(vote)};
    Ok((NodeState{checkpoint:c,term,voted_for,request_digest,last,committed},b[344..376].try_into().unwrap()))
}
fn state_path(dir:&Path,seq:u64)->PathBuf{dir.join(format!("state-{seq:020}.vote"))}
fn private_dir(path:&Path)->Result<PathBuf>{
    let m=fs::symlink_metadata(path)?;
    if !m.is_dir()||m.permissions().mode()&0o077!=0{return Err(invalid("election state requires private real directory"));}
    let canonical=fs::canonicalize(path)?;let c=fs::symlink_metadata(&canonical)?;
    if !c.is_dir()||c.permissions().mode()&0o077!=0||(m.dev(),m.ino())!=(c.dev(),c.ino()){return Err(invalid("election state directory changed"));}
    Ok(canonical)
}
fn private_file(path:&Path,max:u64,lock:bool)->Result<File>{
    let m=fs::symlink_metadata(path)?;
    if !m.is_file()||m.permissions().mode()&0o077!=0||m.len()>max||lock&&m.nlink()!=1{return Err(invalid("election state file not private regular bounded"));}
    // A private directory is assumed controlled by this cooperating node, not
    // a malicious local administrator. Compare metadata after open.
    let f=OpenOptions::new().read(true).write(lock).open(path)?;let n=f.metadata()?;
    if !n.is_file()||n.permissions().mode()&0o077!=0||n.len()>max||(m.dev(),m.ino())!=(n.dev(),n.ino())||lock&&n.nlink()!=1{
        return Err(invalid("election state file changed"));
    }
    Ok(f)
}
fn publish(dir:&Path,seq:u64,bytes:&[u8])->Result<()>{
    let mut tmp=tempfile::Builder::new().prefix(STAGE).tempfile_in(dir)?;
    tmp.write_all(bytes)?;tmp.as_file().sync_all()?;
    #[cfg(test)]
    if std::env::var("ATOMDB_TEST_ELECTION_FAULT").as_deref()==Ok("before_publish"){std::process::exit(91);}
    tmp.persist_noclobber(state_path(dir,seq)).map_err(|e|Error::Io(e.error))?;
    #[cfg(test)]
    if std::env::var("ATOMDB_TEST_ELECTION_FAULT").as_deref()==Ok("after_publish"){std::process::exit(92);}
    File::open(dir)?.sync_all()?;Ok(())
}
fn scan(dir:&Path,key:&[u8;32],m:&VerifiedMembership,id:NodeId,floor:Checkpoint)->Result<NodeState>{
    Checkpoint::from_bytes(&floor.to_bytes())?;
    if floor.membership!=m.pin||floor.node!=id{return Err(invalid("election external floor identity mismatch"));}
    let mut seqs=BTreeSet::new();let mut stages=0;
    for entry in fs::read_dir(dir)?{
        let e=entry?;let name=e.file_name();let name=name.to_str().ok_or(Error::Corrupt("election filename UTF8"))?;
        if name==LOCK{continue;}
        if name.starts_with(STAGE){
            stages+=1;if stages>MAX_STAGING{return Err(Error::Corrupt("election staging bound"));}
            private_file(&e.path(),RECORD_BYTES as u64,false)?;continue;
        }
        let digits=name.strip_prefix("state-").and_then(|s|s.strip_suffix(".vote")).filter(|s|s.len()==20&&s.bytes().all(|x|x.is_ascii_digit()))
            .ok_or(Error::Corrupt("unexpected election state directory entry"))?;
        let seq=digits.parse::<u64>().map_err(|_|Error::Corrupt("election state sequence"))?;
        if seq==0||seq>MAX_RECORDS||!seqs.insert(seq){return Err(Error::Corrupt("election state sequence bound"));}
    }
    let mut head:Option<NodeState>=None;let mut floor_seen=false;
    for (i,seq) in seqs.into_iter().enumerate(){
        if seq!=i as u64+1{return Err(Error::Corrupt("election state sequence gap"));}
        let mut b=Vec::new();private_file(&state_path(dir,seq),RECORD_BYTES as u64,false)?.take(RECORD_BYTES as u64+1).read_to_end(&mut b)?;
        let (s,previous)=decode(&b,key,m,id)?;
        if s.checkpoint.sequence!=seq{return Err(Error::Corrupt("election state filename mismatch"));}
        if let Some(old)=head{
            // Election-only state never changes the provisioned log. Within
            // a term only None -> one exact vote is permitted.
            if previous!=old.checkpoint.tag||s.last!=old.last||s.committed!=old.committed||s.term<old.term||
                (s.term==old.term&&(old.voted_for.is_some()||s.voted_for.is_none())){
                return Err(Error::Corrupt("election state chain or same-term vote conflict"));
            }
        }else if previous!=[0;32]||s.voted_for.is_some()||s.term!=s.last.term{
            return Err(Error::Corrupt("election immutable initial state"));
        }
        if seq==floor.sequence{
            if s.checkpoint!=floor{return Err(invalid("election external floor fork"));}
            floor_seen=true;
        }
        head=Some(s);
    }
    if !floor_seen{return Err(invalid("election journal older than independent trusted floor"));}
    File::open(dir)?.sync_all()?;
    head.ok_or(Error::Corrupt("empty election journal"))
}
pub struct ElectionNode{dir:PathBuf,_lock:File,key:Zeroizing<[u8;32]>,membership:VerifiedMembership,signer:OwnerSigningKey,state:NodeState,poisoned:bool}
impl ElectionNode{
    /// Initialize an empty, private directory once. Initial accepted/committed
    /// log positions are trusted enrollment metadata; not a log replay API.
    pub fn create(dir:impl AsRef<Path>,key:&[u8;32],membership:VerifiedMembership,node:NodeId,signer:OwnerSigningKey,last:LogPosition,committed:LogPosition)->Result<Self>{
        if key==&[0;32]{return Err(invalid("zero election state key"));}
        membership.node_key(node,&signer)?;validate_log(last,committed)?;
        let dir=private_dir(dir.as_ref())?;
        if fs::read_dir(&dir)?.next().is_some(){return Err(invalid("election state directory must be empty on create"));}
        let lock=OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(dir.join(LOCK))?;crate::lock_file(&lock)?;
        let s=NodeState{checkpoint:Checkpoint{membership:membership.pin,node,sequence:1,tag:[0;32]},term:last.term,voted_for:None,request_digest:[0;64],last,committed};
        let b=record(s,[0;32],key);let (state,_)=decode(&b,key,&membership,node)?;
        publish(&dir,1,&b)?;
        Ok(Self{dir,_lock:lock,key:Zeroizing::new(*key),membership,signer,state,poisoned:false})
    }
    pub fn open(dir:impl AsRef<Path>,key:&[u8;32],membership:VerifiedMembership,node:NodeId,signer:OwnerSigningKey,floor:Checkpoint)->Result<Self>{
        if key==&[0;32]{return Err(invalid("zero election state key"));}
        membership.node_key(node,&signer)?;
        let dir=private_dir(dir.as_ref())?;let lock=private_file(&dir.join(LOCK),0,true)?;crate::lock_file(&lock)?;
        let state=scan(&dir,key,&membership,node,floor)?;
        Ok(Self{dir,_lock:lock,key:Zeroizing::new(*key),membership,signer,state,poisoned:false})
    }
    pub fn state(&self)->Result<NodeState>{if self.poisoned{Err(Error::Poisoned)}else{Ok(self.state)}}
    #[cfg(feature="server-pq")]
    pub(crate) fn membership(&self)->&VerifiedMembership{&self.membership}
    #[cfg(feature="server-pq")]
    pub(crate) fn state_directory(&self)->&Path{&self.dir}
    #[cfg(feature="server-pq")]
    pub(crate) fn verify_external_floor(&self,floor:Checkpoint)->Result<()>{
        let state=self.state()?;
        let actual=scan(&self.dir,&self.key,&self.membership,state.checkpoint.node,floor)?;
        if actual!=state{return Err(invalid("election state changed outside exclusive node"));}
        Ok(())
    }
    fn advance(&mut self,term:u64,vote:Option<NodeId>,request_digest:[u8;64])->Result<()>{
        self.state()?;
        if term<self.state.term||term==self.state.term&&(self.state.voted_for.is_some()||vote.is_none()){
            return Err(invalid("election state transition would repeat a term vote"));
        }
        let mut s=self.state;s.checkpoint.sequence=s.checkpoint.sequence.checked_add(1).filter(|v|*v<=MAX_RECORDS).ok_or(invalid("election durable state record limit"))?;
        s.term=term;s.voted_for=vote;s.request_digest=request_digest;
        let b=record(s,self.state.checkpoint.tag,&self.key);let (next,_)=decode(&b,&self.key,&self.membership,s.checkpoint.node)?;
        // Even an uncertain no-clobber or fsync failure must never permit a
        // second vote from the old in-memory state. Reopen with external floor.
        if let Err(e)=publish(&self.dir,s.checkpoint.sequence,&b){self.poisoned=true;return Err(e);}
        self.state=next;Ok(())
    }
    fn request(&self,term:u64)->Request{
        Request{membership:self.membership.pin,term,candidate:self.state.checkpoint.node,last:self.state.last,committed:self.state.committed}
    }
    pub fn start_election(&mut self)->Result<(Vec<u8>,Vec<u8>)>{
        self.state()?;
        let term=self.state.term.checked_add(1).ok_or(invalid("election term exhausted"))?;
        let r=self.request(term);let request=r.sign(&self.membership,&self.signer)?;
        self.advance(term,Some(r.candidate),r.request_digest())?;
        let vote=Vote::new(r.candidate,r).sign(&self.membership,&self.signer)?;
        Ok((request,vote))
    }
    /// Recover an interrupted candidate's exact durable self-vote in the
    /// current term; never silently create a replacement request in that term.
    pub fn resume_election(&self)->Result<(Vec<u8>,Vec<u8>)>{
        let s=self.state()?;let r=self.request(s.term);
        if s.voted_for!=Some(r.candidate)||s.request_digest!=r.request_digest(){
            return Err(invalid("no exact durable self-vote to resume"));
        }
        Ok((r.sign(&self.membership,&self.signer)?,Vote::new(r.candidate,r).sign(&self.membership,&self.signer)?))
    }
    /// Verify the signed request BEFORE advancing term. A valid higher term
    /// is durable even if the vote is denied for stale/conflicting log
    /// metadata. Same-term retries return the same logical vote only.
    pub fn grant(&mut self,artifact:&[u8])->Result<Option<Vec<u8>>>{
        self.state()?;
        let r=Request::verify(artifact,&self.membership)?;
        if r.term<self.state.term{return Ok(None);}
        let local=self.state;
        let fresh=r.committed==local.committed&&
            (r.last.term,r.last.index)>=(local.last.term,local.last.index)&&
            ((r.last.term,r.last.index)!=(local.last.term,local.last.index)||r.last.digest==local.last.digest);
        if r.term>local.term{
            if fresh{self.advance(r.term,Some(r.candidate),r.request_digest())?;}else{self.advance(r.term,None,[0;64])?;return Ok(None);}
        }else if !fresh{return Ok(None);}
        else if local.voted_for.is_none(){self.advance(r.term,Some(r.candidate),r.request_digest())?;}
        else if local.voted_for!=Some(r.candidate)||local.request_digest!=r.request_digest(){return Ok(None);}
        Ok(Some(Vote::new(self.state.checkpoint.node,r).sign(&self.membership,&self.signer)?))
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::process::Command;
    fn member(id:u8,signer:&OwnerSigningKey)->Member{Member{id:[id;16],public_key:signer.public_key().unwrap()}}
    fn fixture_key(p:&Path)->OwnerSigningKey{
        let out=Command::new("openssl").args(["genpkey","-algorithm","ML-DSA-65","-outform","DER","-out"]).arg(p).output().unwrap();
        assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));
        OwnerSigningKey::from_pkcs8(&fs::read(p).unwrap()).unwrap()
    }
    #[test]
    #[ignore="intentional subprocess fault helper"]
    fn crash_child(){
        let path=PathBuf::from(std::env::var("ATOMDB_TEST_ELECTION_DIR").unwrap());
        let artifact=fs::read(path.join("membership")).unwrap();
        let m=VerifiedMembership::verify(&artifact,&fs::read(path.join("authority.pub")).unwrap(),[9;32],1,digest(&artifact)).unwrap();
        let signer=OwnerSigningKey::from_pkcs8(&fs::read(path.join("voter.der")).unwrap()).unwrap();
        let floor=Checkpoint::from_bytes(&fs::read(path.join("floor")).unwrap()).unwrap();
        let mut node=ElectionNode::open(path.join("voter"),&[7;32],m,[3;16],signer,floor).unwrap();
        let _=node.grant(&fs::read(path.join("request")).unwrap()).unwrap();
        panic!("fault injection did not exit");
    }
    #[test]
    fn subprocess_crash_before_and_after_vote_publication(){
        let d=tempfile::tempdir().unwrap();let p=d.path();
        let owner=OwnerSigningKey::generate().unwrap();
        let candidate=OwnerSigningKey::generate().unwrap();
        let competing=OwnerSigningKey::generate().unwrap();
        let voter=fixture_key(&p.join("voter.der"));
        let artifact=Membership::new([9;32],1,vec![member(1,&candidate),member(2,&competing),member(3,&voter)]).unwrap().sign(&owner).unwrap();
        let m=VerifiedMembership::verify(&artifact,&owner.public_key().unwrap(),[9;32],1,digest(&artifact)).unwrap();
        fs::write(p.join("membership"),artifact).unwrap();fs::write(p.join("authority.pub"),owner.public_key().unwrap()).unwrap();
        let dir=p.join("voter");fs::create_dir(&dir).unwrap();fs::set_permissions(&dir,fs::Permissions::from_mode(0o700)).unwrap();
        let node=ElectionNode::create(&dir,&[7;32],m.clone(),[3;16],voter,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        let floor=node.state().unwrap().checkpoint;drop(node);fs::write(p.join("floor"),floor.to_bytes()).unwrap();
        let request=Request{membership:m.pin(),term:1,candidate:[1;16],last:LogPosition::GENESIS,committed:LogPosition::GENESIS}.sign(&m,&candidate).unwrap();
        fs::write(p.join("request"),request.clone()).unwrap();
        for (phase,exit) in [("before_publish",91),("after_publish",92)]{
            let status=Command::new(std::env::current_exe().unwrap()).args(["--exact","consensus_election::tests::crash_child","--ignored","--nocapture"])
                .env("ATOMDB_TEST_ELECTION_DIR",p).env("ATOMDB_TEST_ELECTION_FAULT",phase).status().unwrap();
            assert_eq!(status.code(),Some(exit));
            let signer=OwnerSigningKey::from_pkcs8(&fs::read(p.join("voter.der")).unwrap()).unwrap();
            let mut node=ElectionNode::open(&dir,&[7;32],m.clone(),[3;16],signer,floor).unwrap();
            if phase=="before_publish"{assert_eq!(node.state().unwrap().checkpoint,floor);assert_eq!(node.state().unwrap().voted_for,None);}
            else{
                let s=node.state().unwrap();assert_eq!(s.term,1);assert_eq!(s.voted_for,Some([1;16]));assert_eq!(s.checkpoint.sequence,2);
                let other=Request{membership:m.pin(),term:1,candidate:[2;16],last:LogPosition::GENESIS,committed:LogPosition::GENESIS}.sign(&m,&competing).unwrap();
                assert!(node.grant(&other).unwrap().is_none());assert!(node.grant(&request).unwrap().is_some());
                assert_eq!(node.state().unwrap().checkpoint,s.checkpoint);
            }
        }
    }
}
