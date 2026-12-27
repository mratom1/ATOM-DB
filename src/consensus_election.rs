//! Fixed-membership, crash-fault election certificates plus opt-in bounded
//! encrypted replicated-log append/majority commit proof. No writer fencing,
//! lease, writable promotion or native DB application. Keys/nodes are trusted non-Byzantine actors;
//! external exact state floors are required across restarts against rollback.
use crate::{Error,Result,pq_identity::{self,OwnerSigningKey,PUBLIC_KEY_BYTES,SIGNATURE_BYTES}};
use aws_lc_rs::hmac;
use blake2::{Blake2b512,Digest};
use std::{collections::BTreeSet,fs::{self,File,OpenOptions},io::{Read,Write},path::{Path,PathBuf},
    os::unix::fs::{MetadataExt,OpenOptionsExt,PermissionsExt}};
use zeroize::Zeroizing;

#[path="consensus_log.rs"]
mod replicated_log;
pub use replicated_log::{EntryHeader,AppendAck,CommitCertificate,CommitReceipt,COMMIT_RECEIPT_BYTES,AdoptionReceipt,ADOPTION_RECEIPT_BYTES,CoveredCommitReceipt,COVERED_RECEIPT_BYTES,MAX_INHERITED_ENTRIES,MAX_ANCESTRY_BYTES,MAX_LOG_PAYLOAD,MAX_ENTRY_BYTES,ENTRY_HEADER_BYTES,ACK_BYTES,MAX_COMMIT_CERTIFICATE_BYTES};
use replicated_log::{entry_parts,verify_entry,sign_entry,sign_ack,seal_payload,open_payload,verify_adoption,sign_adoption_receipt,verify_covered};
#[path="consensus_log_journal.rs"]
mod log_journal;
use log_journal::{Journal as ReplicatedJournal,Event as LogEvent,MAX_LOG_RECORD_BYTES};
#[path="consensus_heartbeat.rs"]
mod heartbeat;
pub use heartbeat::{Heartbeat,HeartbeatReceipt,HEARTBEAT_BYTES,HEARTBEAT_RECEIPT_BYTES};
pub type NodeId=[u8;16];
pub const MAX_MEMBERS:usize=15;
const MEMBERS_MAGIC:&[u8;8]=b"ATELECT1";
const RAW_MEMBERS_MAGIC:&[u8;8]=b"ATELECT2";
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
pub struct Membership{cluster:[u8;32],epoch:u64,members:Vec<Member>,raw_payloads:bool}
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
        Ok(Self{cluster,epoch,members,raw_payloads:false})
    }
    /// Independently signed raw-batch-only membership; legacy readers reject it.
    pub fn new_raw(cluster:[u8;32],epoch:u64,members:Vec<Member>)->Result<Self>{let mut m=Self::new(cluster,epoch,members)?;m.raw_payloads=true;Ok(m)}
    pub fn members(&self)->&[Member]{&self.members}
    fn body(&self)->Vec<u8>{
        let mut b=Vec::with_capacity(MH+self.members.len()*ME);
        b.extend_from_slice(if self.raw_payloads{RAW_MEMBERS_MAGIC}else{MEMBERS_MAGIC});b.extend_from_slice(&self.cluster);b.extend_from_slice(&self.epoch.to_be_bytes());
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
        if b.len()<MH||(&b[..8]!=MEMBERS_MAGIC&&&b[..8]!=RAW_MEMBERS_MAGIC){return Err(invalid("election membership header"));}
        let raw_payloads=&b[..8]==RAW_MEMBERS_MAGIC;
        let n=u16::from_be_bytes(b[48..50].try_into().unwrap())as usize;
        if n>MAX_MEMBERS||b.len()!=MH+n*ME{return Err(invalid("election membership length"));}
        let members=b[MH..].chunks_exact(ME).map(|m|Member{id:m[..16].try_into().unwrap(),public_key:m[16..].try_into().unwrap()}).collect();
        let mut out=Self::new(b[8..40].try_into().unwrap(),u64::from_be_bytes(b[40..48].try_into().unwrap()),members)?;out.raw_payloads=raw_payloads;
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
    pub fn raw_payloads(&self)->bool{self.membership.raw_payloads}
    fn verify_payload(&self,payload:&[u8])->Result<()>{if self.raw_payloads(){crate::replicated_apply::decode_batch(payload)?;}Ok(())}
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

/// Exact log metadata. Legacy V1 enrollment may provision positions; new
/// replicated-log mode requires empty genesis and derives later positions
/// exclusively from verified durable contents and quorum proof.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct LogPosition{pub term:u64,pub index:u64,pub digest:[u8;64]}
impl LogPosition{
    pub const GENESIS:Self=Self{term:0,index:0,digest:[0;64]};
    pub fn validate(self)->Result<Self>{
        if self==Self::GENESIS||self.term>0&&self.index>0&&self.digest!=[0;64]{Ok(self)}
        else{Err(invalid("noncanonical election log position"))}
    }
    pub fn bytes(self)->[u8;POSITION_BYTES]{
        let mut b=[0;POSITION_BYTES];b[..8].copy_from_slice(&self.term.to_be_bytes());b[8..16].copy_from_slice(&self.index.to_be_bytes());b[16..].copy_from_slice(&self.digest);b
    }
    pub fn parse(b:&[u8])->Result<Self>{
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
fn state_body(s:NodeState,previous:[u8;32])->Vec<u8>{
    let mut b=Vec::with_capacity(RECORD_BODY);b.extend_from_slice(RECORD_MAGIC);
    b.extend_from_slice(&s.checkpoint.membership);b.extend_from_slice(&s.checkpoint.node);b.extend_from_slice(&s.checkpoint.sequence.to_be_bytes());
    b.extend_from_slice(&s.term.to_be_bytes());b.extend_from_slice(&s.voted_for.unwrap_or([0;16]));b.extend_from_slice(&s.request_digest);
    b.extend_from_slice(&s.last.bytes());b.extend_from_slice(&s.committed.bytes());b.extend_from_slice(&previous);b
}
fn record(s:NodeState,previous:[u8;32],key:&[u8;32])->Vec<u8>{
    let mut b=state_body(s,previous);let tag=hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256,key),&b);b.extend_from_slice(tag.as_ref());b
}
fn decode(b:&[u8],key:&[u8;32],m:&VerifiedMembership,id:NodeId)->Result<(NodeState,[u8;32])>{
    if b.len()<RECORD_BYTES||b.len()>MAX_LOG_RECORD_BYTES||b[8..72]!=m.pin||b[72..88]!=id{return Err(Error::Corrupt("election state record format/identity"));}
    let legacy=&b[..8]==RECORD_MAGIC;
    if legacy&&b.len()!=RECORD_BYTES||!legacy&&(&b[..8]!=log_journal::MAGIC||b.len()<RECORD_BODY+1+32){
        return Err(Error::Corrupt("election/replicated record version/size"));
    }
    let end=b.len()-32;
    hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256,key),&b[..end],&b[end..])
        .map_err(|_|Error::Corrupt("election state record authentication"))?;
    let c=Checkpoint{membership:m.pin,node:id,sequence:u64::from_be_bytes(b[88..96].try_into().unwrap()),tag:b[end..].try_into().unwrap()};
    Checkpoint::from_bytes(&c.to_bytes())?;
    let term=u64::from_be_bytes(b[96..104].try_into().unwrap());
    let vote:NodeId=b[104..120].try_into().unwrap();let request_digest:[u8;64]=b[120..184].try_into().unwrap();
    let last=LogPosition::parse(&b[184..264])?;let committed=LogPosition::parse(&b[264..344])?;
    validate_log(last,committed)?;
    if (vote==[0;16])!=(request_digest==[0;64])||vote!=[0;16]&&(term==0||legacy&&term<=last.term)||term<last.term{
        return Err(Error::Corrupt("election state invalid durable term/vote"));
    }
    let voted_for=if vote==[0;16]{None}else{m.key(vote)?;Some(vote)};
    Ok((NodeState{checkpoint:c,term,voted_for,request_digest,last,committed},b[344..376].try_into().unwrap()))
}
fn event(b:&[u8],key:&[u8;32],m:&VerifiedMembership,id:NodeId)->Result<Option<LogEvent>>{
    if &b[..8]==RECORD_MAGIC{Ok(None)}else{Ok(Some(log_journal::decode_event(b,key,m,id)?))}
}
fn remember_request(old:Option<Request>,s:NodeState)->Option<Request>{
    if s.voted_for!=Some(s.checkpoint.node){return None;}
    if let Some(r)=old{if r.term==s.term&&r.request_digest()==s.request_digest{return Some(r);}}
    let r=Request{membership:s.checkpoint.membership,term:s.term,candidate:s.checkpoint.node,last:s.last,committed:s.committed};
    if r.request_digest()==s.request_digest{Some(r)}else{None}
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
#[derive(Debug,Eq,PartialEq)]
struct Scanned{state:NodeState,log:Option<ReplicatedJournal>,self_request:Option<Request>}
fn scan(dir:&Path,key:&[u8;32],m:&VerifiedMembership,id:NodeId,floor:Checkpoint)->Result<Scanned>{
    Checkpoint::from_bytes(&floor.to_bytes())?;
    if floor.membership!=m.pin||floor.node!=id{return Err(invalid("election external floor identity mismatch"));}
    let mut seqs=BTreeSet::new();let mut stages=0;
    for entry in fs::read_dir(dir)?{
        let e=entry?;let name=e.file_name();let name=name.to_str().ok_or(Error::Corrupt("election filename UTF8"))?;
        if name==LOCK{continue;}
        if name.starts_with(STAGE){
            stages+=1;if stages>MAX_STAGING{return Err(Error::Corrupt("election staging bound"));}
            private_file(&e.path(),MAX_LOG_RECORD_BYTES as u64,false)?;continue;
        }
        let digits=name.strip_prefix("state-").and_then(|s|s.strip_suffix(".vote")).filter(|s|s.len()==20&&s.bytes().all(|x|x.is_ascii_digit()))
            .ok_or(Error::Corrupt("unexpected election state directory entry"))?;
        let seq=digits.parse::<u64>().map_err(|_|Error::Corrupt("election state sequence"))?;
        if seq==0||seq>MAX_RECORDS||!seqs.insert(seq){return Err(Error::Corrupt("election state sequence bound"));}
    }
    let mut head:Option<NodeState>=None;let mut floor_seen=false;let mut log=None;let mut self_request=None;
    for (i,seq) in seqs.into_iter().enumerate(){
        if seq!=i as u64+1{return Err(Error::Corrupt("election state sequence gap"));}
        let mut b=Vec::new();private_file(&state_path(dir,seq),MAX_LOG_RECORD_BYTES as u64,false)?.take(MAX_LOG_RECORD_BYTES as u64+1).read_to_end(&mut b)?;
        let (s,previous)=decode(&b,key,m,id)?;
        if s.checkpoint.sequence!=seq{return Err(Error::Corrupt("election state filename mismatch"));}
        let ev=event(&b,key,m,id)?;
        if let Some(old)=head{
            if previous!=old.checkpoint.tag{return Err(Error::Corrupt("election/replicated state chain mismatch"));}
            log_journal::apply(&mut log,old,s,ev.as_ref())?;
        }else if previous!=[0;32]||s.voted_for.is_some()||s.term!=s.last.term||ev.is_some()||m.raw_payloads()&&(s.last!=LogPosition::GENESIS||s.committed!=LogPosition::GENESIS){
            return Err(Error::Corrupt("election immutable initial state"));
        }
        self_request=remember_request(self_request,s);
        if seq==floor.sequence{
            if s.checkpoint!=floor{return Err(invalid("election external floor fork"));}
            floor_seen=true;
        }
        head=Some(s);
    }
    if !floor_seen{return Err(invalid("election journal older than independent trusted floor"));}
    File::open(dir)?.sync_all()?;
    Ok(Scanned{state:head.ok_or(Error::Corrupt("empty election journal"))?,log,self_request})
}
pub struct ElectionNode{dir:PathBuf,_lock:File,key:Zeroizing<[u8;32]>,membership:VerifiedMembership,signer:OwnerSigningKey,state:NodeState,poisoned:bool,log:Option<ReplicatedJournal>,self_request:Option<Request>}
impl ElectionNode{
    /// Initialize an empty, private directory once. Initial accepted/committed
    /// log positions are trusted enrollment metadata; not a log replay API.
    pub fn create(dir:impl AsRef<Path>,key:&[u8;32],membership:VerifiedMembership,node:NodeId,signer:OwnerSigningKey,last:LogPosition,committed:LogPosition)->Result<Self>{
        if key==&[0;32]{return Err(invalid("zero election state key"));}
        membership.node_key(node,&signer)?;validate_log(last,committed)?;
        if membership.raw_payloads()&&(last!=LogPosition::GENESIS||committed!=LogPosition::GENESIS){return Err(invalid("raw-batch membership requires empty genesis"));}
        let dir=private_dir(dir.as_ref())?;
        if fs::read_dir(&dir)?.next().is_some(){return Err(invalid("election state directory must be empty on create"));}
        let lock=OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(dir.join(LOCK))?;crate::lock_file(&lock)?;
        let s=NodeState{checkpoint:Checkpoint{membership:membership.pin,node,sequence:1,tag:[0;32]},term:last.term,voted_for:None,request_digest:[0;64],last,committed};
        let b=record(s,[0;32],key);let (state,_)=decode(&b,key,&membership,node)?;
        publish(&dir,1,&b)?;
        Ok(Self{dir,_lock:lock,key:Zeroizing::new(*key),membership,signer,state,poisoned:false,log:None,self_request:None})
    }
    pub fn open(dir:impl AsRef<Path>,key:&[u8;32],membership:VerifiedMembership,node:NodeId,signer:OwnerSigningKey,floor:Checkpoint)->Result<Self>{
        if key==&[0;32]{return Err(invalid("zero election state key"));}
        membership.node_key(node,&signer)?;
        let dir=private_dir(dir.as_ref())?;let lock=private_file(&dir.join(LOCK),0,true)?;crate::lock_file(&lock)?;
        let actual=scan(&dir,key,&membership,node,floor)?;
        Ok(Self{dir,_lock:lock,key:Zeroizing::new(*key),membership,signer,state:actual.state,poisoned:false,log:actual.log,self_request:actual.self_request})
    }
    pub fn state(&self)->Result<NodeState>{if self.poisoned{Err(Error::Poisoned)}else{Ok(self.state)}}
    pub fn raw_payloads(&self)->Result<bool>{self.state()?;Ok(self.membership.raw_payloads())}
    #[cfg(feature="server-pq")]
    pub(crate) fn membership(&self)->&VerifiedMembership{&self.membership}
    #[cfg(feature="server-pq")]
    pub(crate) fn state_directory(&self)->&Path{&self.dir}
    #[cfg(feature="server-pq")]
    pub(crate) fn verify_external_floor(&self,floor:Checkpoint)->Result<()>{
        let state=self.state()?;
        let actual=scan(&self.dir,&self.key,&self.membership,state.checkpoint.node,floor)?;
        if actual.state!=state||actual.log!=self.log||actual.self_request!=self.self_request{return Err(invalid("election state changed outside exclusive node"));}
        Ok(())
    }
    fn advance(&mut self,term:u64,vote:Option<NodeId>,request_digest:[u8;64])->Result<()>{
        self.state()?;
        if term<self.state.term||term==self.state.term&&(self.state.voted_for.is_some()||vote.is_none()){
            return Err(invalid("election state transition would repeat a term vote"));
        }
        let mut s=self.next_state()?;
        s.term=term;s.voted_for=vote;s.request_digest=request_digest;
        let b=if self.log.is_some(){log_journal::election_record(s,self.state.checkpoint.tag,&self.key)}
            else{record(s,self.state.checkpoint.tag,&self.key)};
        self.persist_record(b)
    }
    fn next_state(&self)->Result<NodeState>{
        let mut s=self.state()?;
        s.checkpoint.sequence=s.checkpoint.sequence.checked_add(1).filter(|v|*v<=MAX_RECORDS).ok_or(invalid("election durable state record limit"))?;
        Ok(s)
    }
    fn persist_record(&mut self,b:Vec<u8>)->Result<()>{
        self.state()?;
        let (next,previous)=decode(&b,&self.key,&self.membership,self.state.checkpoint.node)?;
        if previous!=self.state.checkpoint.tag||self.state.checkpoint.sequence.checked_add(1)!=Some(next.checkpoint.sequence){
            return Err(Error::Corrupt("replicated/election state transition chain"));
        }
        let ev=event(&b,&self.key,&self.membership,self.state.checkpoint.node)?;
        log_journal::apply(&mut self.log,self.state,next,ev.as_ref())?;
        // Even an uncertain no-clobber or fsync failure must never permit a
        // second vote/append/commit from the old in-memory state. Reopen with
        // the external floor. Any uncommitted in-memory map is then discarded.
        if let Err(e)=publish(&self.dir,next.checkpoint.sequence,&b){self.poisoned=true;return Err(e);}
        self.state=next;self.self_request=remember_request(self.self_request,next);Ok(())
    }
    pub fn replicated_log_enabled(&self)->Result<bool>{self.state()?;Ok(self.log.is_some())}
    /// Explicitly activate encrypted replicated-log records only over an
    /// actual empty genesis. Existing V1 nonzero metadata is not log data.
    /// An older engine rejects V2 records; no native DB file changes.
    pub fn enable_replicated_log(&mut self)->Result<Checkpoint>{
        let state=self.state()?;
        if self.log.is_some(){return Ok(state.checkpoint);}
        if state.last!=LogPosition::GENESIS||state.committed!=LogPosition::GENESIS{
            return Err(invalid("replicated log activation requires enrolled empty genesis"));
        }
        let next=self.next_state()?;
        self.persist_record(log_journal::enable_record(next,state.checkpoint.tag,&self.key))?;
        Ok(self.state.checkpoint)
    }
    /// Elected candidate creates and durably accepts an exact entry. The
    /// returned plaintext artifact is in zeroizing memory; transport/apply
    /// is a separate layer. Retain state floor before releasing the ACK.
    pub fn propose_entry(&mut self,election:&[u8],payload:&[u8])->Result<(Zeroizing<Vec<u8>>,Vec<u8>)>{
        let s=self.state()?;self.log.as_ref().ok_or(invalid("replicated log not activated"))?;
        let r=verify_certificate(&self.membership,election)?;
        if r.candidate!=s.checkpoint.node||r.term!=s.term||s.voted_for!=Some(r.candidate)||s.request_digest!=r.request_digest(){
            return Err(invalid("replicated proposal requires current durable elected self-vote"));
        }
        let artifact=sign_entry(&self.membership,r,&self.signer,s.last,payload)?;
        let ack=self.append_entry(election,&artifact)?;Ok((artifact,ack))
    }
    /// Verify exact election certificate, entry signature and payload;
    /// accept only an exact contiguous predecessor. Conflicting tails or
    /// missing prefixes fail closed (no unsafe logical truncation yet).
    pub fn append_entry(&mut self,election:&[u8],artifact:&[u8])->Result<Vec<u8>>{
        let s=self.state()?;let log=self.log.as_ref().ok_or(invalid("replicated log not activated"))?;
        let (r,h)=verify_entry(&self.membership,election,artifact)?;
        if h.term<s.term{return Err(invalid("replicated append stale election term"));}
        log.check_election_prefix(r,h)?;
        if h.index<=s.last.index{
            if h.term!=s.term||!log.matches(h){return Err(invalid("replicated append conflicting or stale existing tail"));}
            return sign_ack(&self.membership,s.checkpoint.node,&self.signer,h);
        }
        if h.previous!=s.last{return Err(invalid("replicated append missing exact contiguous predecessor"));}
        let mut next=self.next_state()?;next.last=h.position();
        if h.term>s.term{next.term=h.term;next.voted_for=None;next.request_digest=[0;64];}
        let b=log_journal::append_record(next,s.checkpoint.tag,&self.key,election,artifact)?;
        self.persist_record(b)?;
        sign_ack(&self.membership,s.checkpoint.node,&self.signer,h)
    }
    /// Persist an exact distinct-majority durable append proof before advancing
    /// the local commit index. This records log commitment, not DB application.
    pub fn commit_entry(&mut self,proof:&[u8])->Result<Checkpoint>{
        let s=self.state()?;let log=self.log.as_ref().ok_or(invalid("replicated log not activated"))?;
        let cert=CommitCertificate::verify(&self.membership,proof)?;
        if !log.matches(cert.entry){return Err(invalid("replicated commit has no exact local accepted entry"));}
        if cert.entry.index<=s.committed.index{return Ok(s.checkpoint);}
        if cert.entry.term!=s.term{return Err(invalid("replicated commit requires entry in current term"));}
        let mut next=self.next_state()?;next.committed=cert.entry.position();
        let b=log_journal::commit_record(next,s.checkpoint.tag,&self.key,proof)?;
        self.persist_record(b)?;Ok(self.state.checkpoint)
    }
    #[cfg(feature="server-pq")]
    pub(crate) fn commit_entry_receipt(&mut self,proof:&[u8])->Result<Vec<u8>>{
        self.commit_entry(proof)?;
        replicated_log::sign_commit_receipt(&self.membership,&self.signer,self.state()?,proof)
    }
    /// Inspect accepted metadata and read an authenticated payload into
    /// zeroizing memory. Callers must use committed_payload before apply;
    /// this implementation deliberately does not mutate a native DB.
    pub fn accepted_header(&self,index:u64)->Result<EntryHeader>{
        self.state()?;Ok(self.log.as_ref().ok_or(invalid("replicated log not activated"))?.stored(index)?.header)
    }
    /// Recover the exact signed accepted entry and its election certificate
    /// from authenticated local ciphertext for a future authorized transport
    /// or idempotent append retry. This is NOT a committed-data read or
    /// permission to apply; payload is returned in zeroizing memory.
    pub fn accepted_artifact(&self,index:u64)->Result<(Vec<u8>,Zeroizing<Vec<u8>>)>{
        let s=self.state()?;
        let stored=self.log.as_ref().ok_or(invalid("replicated log not activated"))?.stored(index)?;
        let mut b=Vec::new();private_file(&state_path(&self.dir,stored.sequence),MAX_LOG_RECORD_BYTES as u64,false)?
            .take(MAX_LOG_RECORD_BYTES as u64+1).read_to_end(&mut b)?;
        let (actual,_)=decode(&b,&self.key,&self.membership,s.checkpoint.node)?;
        if actual.checkpoint.sequence!=stored.sequence||actual.checkpoint.tag!=stored.tag{return Err(Error::Corrupt("replicated payload record sequence/tag"));}
        match event(&b,&self.key,&self.membership,s.checkpoint.node)?{
            Some(LogEvent::Append{header,election,artifact,..})|Some(LogEvent::Historical{header,election,artifact,..})|Some(LogEvent::Adopt{header,election,artifact,..})|Some(LogEvent::Covered{header,election,artifact,..}) if header==stored.header=>Ok((election,artifact)),
            _=>Err(Error::Corrupt("replicated payload record differs from verified log")),
        }
    }
    /// Only the current elected candidate can recover the exact signed
    /// inherited entry and hash-linked ancestry to its certified old last
    /// position. All payload/header secrets remain in zeroizing memory.
    pub fn adoption_artifact(&self,current:&[u8],index:u64)->Result<(Vec<u8>,Zeroizing<Vec<u8>>,Zeroizing<Vec<u8>>)>{
        let s=self.state()?;let r=verify_certificate(&self.membership,current)?;
        if r.candidate!=s.checkpoint.node||r.term!=s.term||s.voted_for!=Some(r.candidate)||s.request_digest!=r.request_digest()||
            index<=r.committed.index||index>r.last.index||r.last.index-r.committed.index>MAX_INHERITED_ENTRIES as u64{
            return Err(invalid("inherited adoption requires exact current elected candidate and bounded inherited range"));
        }
        let (old,artifact)=self.accepted_artifact(index)?;let mut chain=Zeroizing::new(Vec::new());
        if index<r.last.index{for i in index.checked_add(1).ok_or(invalid("inherited index overflow"))?..=r.last.index{chain.extend_from_slice(&self.accepted_header(i)?.body());}}
        verify_adoption(&self.membership,current,&old,&artifact,&chain)?;
        Ok((old,artifact,chain))
    }
    /// Adopt an exact prior-term entry whose hash chain ends at the current
    /// majority-certified last position. Return a distinct signed adoption
    /// receipt, NEVER an old-term append ACK or a commit proof.
    pub fn adopt_entry(&mut self,current:&[u8],old:&[u8],artifact:&[u8],chain:&[u8])->Result<Vec<u8>>{
        let s=self.state()?;let log=self.log.as_ref().ok_or(invalid("replicated log not activated"))?;
        let (r,original,h)=verify_adoption(&self.membership,current,old,artifact,chain)?;
        if r.term<s.term{return Err(invalid("inherited adoption stale current election"));}
        if h.index<=s.last.index&&log.matches(h){
            if r.term>s.term{self.advance(r.term,None,[0;64])?;}
            return sign_adoption_receipt(&self.membership,&self.signer,self.state()?,r,h.position());
        }
        if r.committed!=s.committed||h.index<=s.committed.index||h.previous.index<s.committed.index{return Err(invalid("inherited adoption committed prefix mismatch"));}
        log.check_election_prefix(original,h)?;
        let existing=h.index<=s.last.index;
        if existing{
            let old_header=log.stored(h.index)?.header;
            if old_header.term==h.term||r.term<=s.last.term||log.proofs.range(h.index..).next().is_some(){
                return Err(invalid("inherited adoption conflicting same/newer term or committed suffix"));
            }
        }else if h.previous!=s.last{return Err(invalid("inherited adoption missing predecessor"));}
        let mut next=self.next_state()?;next.last=h.position();
        if r.term>s.term{next.term=r.term;next.voted_for=None;next.request_digest=[0;64];}
        let record=log_journal::adopt_record(next,s.checkpoint.tag,&self.key,current,old,artifact,chain)?;
        self.persist_record(record)?;
        sign_adoption_receipt(&self.membership,&self.signer,self.state()?,r,h.position())
    }
    /// Retrieve the exact durable majority proof for one committed entry.
    /// Some older local callers committed a later index covering a prefix;
    /// an earlier entry without its own proof cannot use this exact-index API.
    pub fn committed_artifact(&self,index:u64)->Result<(Vec<u8>,Zeroizing<Vec<u8>>,Zeroizing<Vec<u8>>)>{
        let s=self.state()?;
        if index==0||index>s.committed.index{return Err(invalid("historical artifact requires committed index"));}
        let log=self.log.as_ref().ok_or(invalid("replicated log not activated"))?;
        let stored=*log.proofs.get(&index).ok_or(invalid("no exact historical commit proof retained for index"))?;
        let (election,artifact)=self.accepted_artifact(index)?;
        let mut bytes=Vec::new();private_file(&state_path(&self.dir,stored.sequence),MAX_LOG_RECORD_BYTES as u64,false)?.take(MAX_LOG_RECORD_BYTES as u64+1).read_to_end(&mut bytes)?;
        let (actual,_)=decode(&bytes,&self.key,&self.membership,s.checkpoint.node)?;
        if actual.checkpoint.sequence!=stored.sequence||actual.checkpoint.tag!=stored.tag{return Err(Error::Corrupt("historical proof record sequence/tag"));}
        let proof=match event(&bytes,&self.key,&self.membership,s.checkpoint.node)?{
            Some(LogEvent::Commit{certificate,artifact}) if certificate.entry==stored.header=>artifact,
            Some(LogEvent::Historical{header,proof,..}) if header==stored.header=>proof,
            Some(LogEvent::Covered{..})=>return Err(invalid("index covered by later commit proof; use covered artifact")),
            _=>return Err(Error::Corrupt("historical exact proof record mismatch"))
        };
        Ok((election,artifact,proof))
    }
    /// Retrieve an exact committed target plus a majority proof for the
    /// target or a later terminal entry and bounded hash-chain ancestry.
    /// No old entry is re-signed and no unproven prefix can be returned.
    pub fn covered_committed_artifact(&self,index:u64)->Result<(Vec<u8>,Zeroizing<Vec<u8>>,Zeroizing<Vec<u8>>,Zeroizing<Vec<u8>>)>{
        let s=self.state()?;
        if index==0||index>s.committed.index{return Err(invalid("covered artifact requires committed index"));}
        let log=self.log.as_ref().ok_or(invalid("replicated log not activated"))?;
        let (&at,stored)=log.proofs.range(index..).next().ok_or(invalid("no retained later majority proof"))?;
        if at-index>MAX_INHERITED_ENTRIES as u64{return Err(invalid("covered artifact ancestry bound"));}
        let mut bytes=Vec::new();private_file(&state_path(&self.dir,stored.sequence),MAX_LOG_RECORD_BYTES as u64,false)?.take(MAX_LOG_RECORD_BYTES as u64+1).read_to_end(&mut bytes)?;
        let (actual,_)=decode(&bytes,&self.key,&self.membership,s.checkpoint.node)?;
        if actual.checkpoint.sequence!=stored.sequence||actual.checkpoint.tag!=stored.tag{return Err(Error::Corrupt("covered proof record sequence/tag"));}
        let (proof,suffix)=match event(&bytes,&self.key,&self.membership,s.checkpoint.node)?{
            Some(LogEvent::Commit{certificate,artifact}) if certificate.entry==stored.header=>(artifact,Zeroizing::new(Vec::new())),
            Some(LogEvent::Historical{header,proof,..}) if header==stored.header=>(proof,Zeroizing::new(Vec::new())),
            Some(LogEvent::Covered{header,proof,chain,..}) if header==stored.header=>(proof,chain),
            _=>return Err(Error::Corrupt("covered proof record differs from retained metadata"))
        };
        let (election,artifact)=self.accepted_artifact(index)?;let mut chain=Zeroizing::new(Vec::new());
        if index<at{for i in index.checked_add(1).ok_or(invalid("covered index overflow"))?..=at{chain.extend_from_slice(&self.accepted_header(i)?.body());}}
        if chain.len().checked_add(suffix.len()).is_none_or(|n|n>MAX_ANCESTRY_BYTES){return Err(invalid("covered proof ancestry exceeds bound"));}
        chain.extend_from_slice(&suffix);
        verify_covered(&self.membership,&election,&artifact,&proof,&chain)?;
        Ok((election,artifact,proof,chain))
    }
    /// Install one earlier exact committed ancestor of a later majority
    /// proof. Commit only that verified successor, not missing data.
    pub fn install_covered_entry(&mut self,election:&[u8],artifact:&[u8],proof:&[u8],chain:&[u8])->Result<Checkpoint>{
        if chain.is_empty(){return self.install_committed_entry(election,artifact,proof);}
        let s=self.state()?;let log=self.log.as_ref().ok_or(invalid("replicated log not activated"))?;
        let (r,h,terminal)=verify_covered(&self.membership,election,artifact,proof,chain)?;
        if h.index<=s.committed.index{if !log.matches(h){return Err(invalid("covered proof conflicts with committed prefix"));}return Ok(s.checkpoint);}
        if h.previous!=s.committed||s.committed.index.checked_add(1)!=Some(h.index){return Err(invalid("covered commit missing exact committed predecessor"));}
        log.check_election_prefix(r,h)?;
        let existing=h.index<=s.last.index;let replace=existing&&!log.matches(h);
        if replace&&(terminal.entry.term<=s.last.term||log.stored(h.index)?.header.term==h.term||log.proofs.range(h.index..).next().is_some())||
            !existing&&s.last!=s.committed{return Err(invalid("covered proof conflicts with same/newer or committed suffix"));}
        let mut next=self.next_state()?;if !existing||replace{next.last=h.position();}next.committed=h.position();
        if terminal.entry.term>s.term{next.term=terminal.entry.term;next.voted_for=None;next.request_digest=[0;64];}
        let record=log_journal::covered_record(next,s.checkpoint.tag,&self.key,election,artifact,proof,chain)?;
        self.persist_record(record)?;Ok(self.state.checkpoint)
    }
    #[cfg(feature="server-pq")]
    pub(crate) fn install_covered_entry_receipt(&mut self,election:&[u8],artifact:&[u8],proof:&[u8],chain:&[u8])->Result<Vec<u8>>{
        let (_,h,_) = verify_covered(&self.membership,election,artifact,proof,chain)?;
        self.install_covered_entry(election,artifact,proof,chain)?;
        replicated_log::sign_covered_receipt(&self.membership,&self.signer,self.state()?,h.position(),proof)
    }
    /// Install one exact quorum-proven historical successor without granting
    /// a historical leader write rights. A newer durable vote is preserved.
    /// A strictly older conflicting uncommitted suffix can be replaced only
    /// by the exact majority-proven successor to the local committed prefix.
    /// All original immutable journal records remain; never truncate a proof
    /// or committed entry, or a same/newer-term accepted suffix.
    pub fn install_committed_entry(&mut self,election:&[u8],artifact:&[u8],proof:&[u8])->Result<Checkpoint>{
        let s=self.state()?;let log=self.log.as_ref().ok_or(invalid("replicated log not activated"))?;
        let (r,h)=verify_entry(&self.membership,election,artifact)?;
        if CommitCertificate::verify(&self.membership,proof)?.entry!=h{return Err(invalid("historical commit proof differs from exact entry"));}
        if h.index<=s.committed.index{
            if !log.matches(h){return Err(invalid("historical proof conflicts with committed prefix"));}
            return Ok(s.checkpoint);
        }
        if h.previous!=s.committed||s.committed.index.checked_add(1)!=Some(h.index){return Err(invalid("historical commit missing exact committed predecessor"));}
        log.check_election_prefix(r,h)?;
        let existing=h.index<=s.last.index;
        let replace=existing&&!log.matches(h);
        if replace&&(h.term<=s.last.term||log.proofs.range(h.index..).next().is_some())||!existing&&s.last!=s.committed{
            return Err(invalid("historical commit conflicting accepted tail is not strictly older and uncommitted"));
        }
        let mut next=self.next_state()?;
        if !existing||replace{next.last=h.position();}
        next.committed=h.position();
        if h.term>s.term{next.term=h.term;next.voted_for=None;next.request_digest=[0;64];}
        let b=log_journal::historical_record(next,s.checkpoint.tag,&self.key,election,artifact,proof)?;
        self.persist_record(b)?;Ok(self.state.checkpoint)
    }
    #[cfg(feature="server-pq")]
    pub(crate) fn install_committed_entry_receipt(&mut self,election:&[u8],artifact:&[u8],proof:&[u8])->Result<Vec<u8>>{
        self.install_committed_entry(election,artifact,proof)?;
        replicated_log::sign_commit_receipt(&self.membership,&self.signer,self.state()?,proof)
    }
    pub fn committed_payload(&self,index:u64)->Result<Zeroizing<Vec<u8>>>{
        let s=self.state()?;
        if index==0||index>s.committed.index{return Err(invalid("replicated entry is not committed"));}
        let (_,artifact)=self.accepted_artifact(index)?;
        let (_,payload)=entry_parts(&artifact)?;Ok(Zeroizing::new(payload.to_vec()))
    }
    /// Sign current-term contact evidence, not a leader lease or write token.
    pub fn heartbeat(&self,election:&[u8],sequence:u64)->Result<Vec<u8>>{
        let s=self.state()?;let r=verify_certificate(&self.membership,election)?;
        let log=self.log.as_ref().ok_or(invalid("heartbeat requires activated replicated log"))?;
        if r.candidate!=s.checkpoint.node||s.term!=r.term||s.voted_for!=Some(r.candidate)||s.request_digest!=r.request_digest()||
            (r.last.index>0&&log.stored(r.last.index)?.header.position()!=r.last)||
            (r.committed.index>0&&log.stored(r.committed.index)?.header.position()!=r.committed){
            return Err(invalid("heartbeat requires exact current elected candidate and retained prefix"));
        }
        heartbeat::sign_heartbeat(&self.membership,&self.signer,s,r,sequence)
    }
    /// Observe exact signed contact. A newer certified term is persisted,
    /// but no vote, native write or committed index is granted by contact.
    pub fn observe_heartbeat(&mut self,election:&[u8],artifact:&[u8])->Result<Vec<u8>>{
        let s=self.state()?;self.log.as_ref().ok_or(invalid("heartbeat requires activated replicated log"))?;
        let h=Heartbeat::verify(&self.membership,election,artifact)?;
        if h.term<s.term{return Err(invalid("stale certified heartbeat"));}
        if h.term>s.term{self.advance(h.term,None,[0;64])?;}
        heartbeat::sign_receipt(&self.membership,&self.signer,self.state()?,h,artifact)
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
        let s=self.state()?;let r=self.self_request.unwrap_or_else(||self.request(s.term));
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
    #[test]
    #[ignore="intentional replicated log subprocess fault helper"]
    fn replicated_crash_child(){
        let p=PathBuf::from(std::env::var("ATOMDB_TEST_REPLICATED_DIR").unwrap());
        let artifact=fs::read(p.join("membership")).unwrap();
        let m=VerifiedMembership::verify(&artifact,&fs::read(p.join("authority.pub")).unwrap(),[0x64;32],1,digest(&artifact)).unwrap();
        let signer=OwnerSigningKey::from_pkcs8(&fs::read(p.join("leader.der")).unwrap()).unwrap();
        let floor=Checkpoint::from_bytes(&fs::read(p.join("floor")).unwrap()).unwrap();
        let mut node=ElectionNode::open(p.join("leader"),&[0x51;32],m,[1;16],signer,floor).unwrap();
        match std::env::var("ATOMDB_TEST_REPLICATED_OP").as_deref(){
            Ok("append")=>{let _=node.propose_entry(&fs::read(p.join("election")).unwrap(),b"private crash payload").unwrap();}
            Ok("commit")=>{let _=node.commit_entry(&fs::read(p.join("proof")).unwrap()).unwrap();}
            _=>panic!("unknown fixture phase"),
        }
        panic!("fault injection did not exit");
    }
    #[test]
    fn replicated_append_and_commit_process_crash_boundaries(){
        let d=tempfile::tempdir().unwrap();let p=d.path();let owner=OwnerSigningKey::generate().unwrap();
        let leader=fixture_key(&p.join("leader.der"));let follower=OwnerSigningKey::generate().unwrap();let third=OwnerSigningKey::generate().unwrap();
        let artifact=Membership::new([0x64;32],1,vec![member(1,&leader),member(2,&follower),member(3,&third)]).unwrap().sign(&owner).unwrap();
        let m=VerifiedMembership::verify(&artifact,&owner.public_key().unwrap(),[0x64;32],1,digest(&artifact)).unwrap();
        fs::write(p.join("membership"),artifact).unwrap();fs::write(p.join("authority.pub"),owner.public_key().unwrap()).unwrap();
        for name in ["leader","follower"]{let dir=p.join(name);fs::create_dir(&dir).unwrap();fs::set_permissions(&dir,fs::Permissions::from_mode(0o700)).unwrap();}
        let mut a=ElectionNode::create(p.join("leader"),&[0x51;32],m.clone(),[1;16],leader,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        let mut b=ElectionNode::create(p.join("follower"),&[0x52;32],m.clone(),[2;16],follower,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        a.enable_replicated_log().unwrap();b.enable_replicated_log().unwrap();
        let (request,vote)=a.start_election().unwrap();let other=b.grant(&request).unwrap().unwrap();
        let election=certificate(&m,&request,&[vote,other]).unwrap();fs::write(p.join("election"),&election).unwrap();
        let floor=a.state().unwrap().checkpoint;drop(a);fs::write(p.join("floor"),floor.to_bytes()).unwrap();
        let reopen=|min|ElectionNode::open(p.join("leader"),&[0x51;32],m.clone(),[1;16],OwnerSigningKey::from_pkcs8(&fs::read(p.join("leader.der")).unwrap()).unwrap(),min).unwrap();
        let fault=|op:&str,phase:&str,exit:i32|{
            let s=Command::new(std::env::current_exe().unwrap()).args(["--exact","consensus_election::tests::replicated_crash_child","--ignored","--nocapture"])
                .env("ATOMDB_TEST_REPLICATED_DIR",p).env("ATOMDB_TEST_REPLICATED_OP",op).env("ATOMDB_TEST_ELECTION_FAULT",phase).status().unwrap();
            assert_eq!(s.code(),Some(exit));
        };
        fault("append","before_publish",91);let a=reopen(floor);
        assert_eq!(a.state().unwrap().checkpoint,floor);assert_eq!(a.state().unwrap().last,LogPosition::GENESIS);drop(a);
        fault("append","after_publish",92);let mut a=reopen(floor);
        assert_eq!(a.state().unwrap().last.index,1);assert_eq!(a.state().unwrap().committed,LogPosition::GENESIS);
        assert!(a.committed_payload(1).is_err());
        let (cert,entry)=a.accepted_artifact(1).unwrap();assert_eq!(cert,election);
        let ack=a.append_entry(&cert,&entry).unwrap();let back=b.append_entry(&cert,&entry).unwrap();
        let proof=CommitCertificate::build(&m,&cert,&entry[..ENTRY_HEADER_BYTES],&[ack,back]).unwrap();
        fs::write(p.join("proof"),proof).unwrap();let accepted=a.state().unwrap().checkpoint;drop(a);
        fs::write(p.join("floor"),accepted.to_bytes()).unwrap();
        fault("commit","before_publish",91);let a=reopen(accepted);assert!(a.committed_payload(1).is_err());drop(a);
        fault("commit","after_publish",92);let a=reopen(accepted);assert_eq!(a.state().unwrap().committed.index,1);
        assert_eq!(&*a.committed_payload(1).unwrap(),b"private crash payload");
    }

    #[cfg(feature="server-pq")]
    #[test]
    fn replicated_signed_commit_receipt_binds_exact_proof_and_durable_floor(){
        let d=tempfile::tempdir().unwrap();let p=d.path();let owner=OwnerSigningKey::generate().unwrap();
        let leader=OwnerSigningKey::generate().unwrap();let peer=OwnerSigningKey::generate().unwrap();let third=OwnerSigningKey::generate().unwrap();
        let artifact=Membership::new([0x71;32],1,vec![member(1,&leader),member(2,&peer),member(3,&third)]).unwrap().sign(&owner).unwrap();
        let m=VerifiedMembership::verify(&artifact,&owner.public_key().unwrap(),[0x71;32],1,digest(&artifact)).unwrap();
        for name in ["a","b"]{let dir=p.join(name);fs::create_dir(&dir).unwrap();fs::set_permissions(&dir,fs::Permissions::from_mode(0o700)).unwrap();}
        let mut a=ElectionNode::create(p.join("a"),&[0x51;32],m.clone(),[1;16],leader,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        let mut b=ElectionNode::create(p.join("b"),&[0x52;32],m.clone(),[2;16],peer,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        a.enable_replicated_log().unwrap();b.enable_replicated_log().unwrap();
        let (req,v)=a.start_election().unwrap();let vb=b.grant(&req).unwrap().unwrap();
        let cert=certificate(&m,&req,&[v,vb]).unwrap();
        let (entry,ack)=a.propose_entry(&cert,b"receipt fixture").unwrap();let back=b.append_entry(&cert,&entry).unwrap();
        let proof=CommitCertificate::build(&m,&cert,&entry[..ENTRY_HEADER_BYTES],&[ack,back]).unwrap();
        let receipt=b.commit_entry_receipt(&proof).unwrap();let r=CommitReceipt::verify(&m,&proof,&receipt).unwrap();
        assert_eq!(r.node,[2;16]);assert_eq!(r.floor,b.state().unwrap().checkpoint);assert_eq!(r.committed,b.state().unwrap().committed);
        let mut forged=receipt.clone();let end=forged.len()-1;forged[end]^=1;assert!(CommitReceipt::verify(&m,&proof,&forged).is_err());
        let mut wrong=proof.clone();let end=wrong.len()-1;wrong[end]^=1;assert!(CommitReceipt::verify(&m,&wrong,&receipt).is_err());
        let retry=b.commit_entry_receipt(&proof).unwrap();assert_eq!(CommitReceipt::verify(&m,&proof,&retry).unwrap(),r);
    }


    #[test]
    #[ignore="intentional historical conflict repair subprocess fault helper"]
    fn historical_crash_child(){
        let p=PathBuf::from(std::env::var("ATOMDB_TEST_HISTORICAL_DIR").unwrap());
        let artifact=fs::read(p.join("membership")).unwrap();
        let m=VerifiedMembership::verify(&artifact,&fs::read(p.join("authority.pub")).unwrap(),[0x75;32],1,digest(&artifact)).unwrap();
        let signer=OwnerSigningKey::from_pkcs8(&fs::read(p.join("a.der")).unwrap()).unwrap();
        let floor=Checkpoint::from_bytes(&fs::read(p.join("floor")).unwrap()).unwrap();
        let mut node=ElectionNode::open(p.join("a"),&[0x41;32],m,[1;16],signer,floor).unwrap();
        node.install_committed_entry(&fs::read(p.join("election")).unwrap(),&fs::read(p.join("entry")).unwrap(),&fs::read(p.join("proof")).unwrap()).unwrap();
        panic!("historical crash injection did not terminate");
    }
    #[test]
    fn historical_conflict_repair_crash_before_after_immutable_publication(){
        let d=tempfile::tempdir().unwrap();let p=d.path();let owner=OwnerSigningKey::generate().unwrap();
        let ak=fixture_key(&p.join("a.der"));let bk=OwnerSigningKey::generate().unwrap();let ck=OwnerSigningKey::generate().unwrap();
        let artifact=Membership::new([0x75;32],1,vec![member(1,&ak),member(2,&bk),member(3,&ck)]).unwrap().sign(&owner).unwrap();
        let m=VerifiedMembership::verify(&artifact,&owner.public_key().unwrap(),[0x75;32],1,digest(&artifact)).unwrap();
        fs::write(p.join("membership"),artifact).unwrap();fs::write(p.join("authority.pub"),owner.public_key().unwrap()).unwrap();
        for name in ["a","b","c"]{let p=p.join(name);fs::create_dir(&p).unwrap();fs::set_permissions(p,fs::Permissions::from_mode(0o700)).unwrap();}
        let mut a=ElectionNode::create(p.join("a"),&[0x41;32],m.clone(),[1;16],ak,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        let mut b=ElectionNode::create(p.join("b"),&[0x42;32],m.clone(),[2;16],bk,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        let mut c=ElectionNode::create(p.join("c"),&[0x43;32],m.clone(),[3;16],ck,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        for node in [&mut a,&mut b,&mut c]{node.enable_replicated_log().unwrap();}
        let (req,v)=a.start_election().unwrap();let back=b.grant(&req).unwrap().unwrap();let cert=certificate(&m,&req,&[v,back]).unwrap();
        a.propose_entry(&cert,b"abandoned fixture first").unwrap();a.propose_entry(&cert,b"abandoned fixture second").unwrap();
        let old=a.state().unwrap();assert_eq!(old.last.index,2);assert_eq!(old.committed,LogPosition::GENESIS);
        let originals=fs::read_dir(p.join("a")).unwrap().filter_map(|e|{let f=e.unwrap().path();f.extension().is_some_and(|x|x=="vote").then(||(f.clone(),fs::read(f).unwrap()))}).collect::<Vec<_>>();
        drop(a);fs::write(p.join("floor"),old.checkpoint.to_bytes()).unwrap();
        let (req,v)=b.start_election().unwrap();let back=c.grant(&req).unwrap().unwrap();let cert=certificate(&m,&req,&[v,back]).unwrap();
        let (entry,ack)=b.propose_entry(&cert,b"exact repaired fixture").unwrap();let back=c.append_entry(&cert,&entry).unwrap();let proof=CommitCertificate::build(&m,&cert,&entry[..ENTRY_HEADER_BYTES],&[ack,back]).unwrap();
        b.commit_entry(&proof).unwrap();c.commit_entry(&proof).unwrap();
        fs::write(p.join("election"),&cert).unwrap();fs::write(p.join("entry"),&*entry).unwrap();fs::write(p.join("proof"),&proof).unwrap();
        let reopen=||ElectionNode::open(p.join("a"),&[0x41;32],m.clone(),[1;16],OwnerSigningKey::from_pkcs8(&fs::read(p.join("a.der")).unwrap()).unwrap(),old.checkpoint).unwrap();
        let fault=|phase,code|{
            let result=Command::new(std::env::current_exe().unwrap()).args(["--exact","consensus_election::tests::historical_crash_child","--ignored","--nocapture"])
                .env("ATOMDB_TEST_HISTORICAL_DIR",p).env("ATOMDB_TEST_ELECTION_FAULT",phase).status().unwrap();
            assert_eq!(result.code(),Some(code));
        };
        fault("before_publish",91);{let a=reopen();assert_eq!(a.state().unwrap(),old);assert!(a.committed_payload(1).is_err());assert!(a.accepted_header(2).is_ok());}
        fault("after_publish",92);let mut a=reopen();assert_eq!(a.state().unwrap().committed,b.state().unwrap().committed);assert_eq!(a.state().unwrap().last.index,1);assert!(a.accepted_header(2).is_err());
        assert_eq!(&*a.committed_payload(1).unwrap(),b"exact repaired fixture");
        let (e,bytes,pf)=a.committed_artifact(1).unwrap();assert_eq!(e,cert);assert_eq!(&*bytes,&*entry);assert_eq!(&*pf,&proof);
        let floor=a.state().unwrap().checkpoint;assert_eq!(a.install_committed_entry(&cert,&entry,&proof).unwrap(),floor);
        for (f,bytes) in originals{assert_eq!(fs::read(f).unwrap(),bytes);}
    }
}
