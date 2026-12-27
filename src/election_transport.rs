//! Strict-PQ election-only transport and bounded operator-triggered campaign.
//! The certificate is historical election evidence, not a leadership lease,
//! native write capability, replicated log, or failover protocol.
use super::*;
use crate::consensus_election::{self as e,Checkpoint,ElectionNode,NodeId,NodeState,Request,VerifiedMembership,Vote,EntryHeader,AppendAck,CommitCertificate,CommitReceipt,AdoptionReceipt,CoveredCommitReceipt,Heartbeat,HeartbeatReceipt};
use blake2::{Blake2b512,Digest};
use crate::replicated_apply::ReplicatedRawDb;
use std::{path::PathBuf,os::unix::fs::{MetadataExt,OpenOptionsExt,PermissionsExt}};

pub const ELECTION_ALPN:&[u8]=b"atomdb-election-v1";
pub const REPLICATED_LOG_ALPN:&[u8]=b"atomdb-replicated-log-v1";
const APPEND:u8=1;const COMMIT:u8=2;const HISTORICAL:u8=3;const ADOPT:u8=4;const COVERED:u8=5;const HEARTBEAT:u8=6;
const MAX_HIST_FRAME:usize=13+e::MAX_CERTIFICATE_BYTES+e::MAX_ENTRY_BYTES+e::MAX_COMMIT_CERTIFICATE_BYTES;
const MAX_ADOPT_FRAME:usize=17+2*e::MAX_CERTIFICATE_BYTES+e::MAX_ENTRY_BYTES+e::MAX_ANCESTRY_BYTES;
const MAX_COVERED_FRAME:usize=17+e::MAX_CERTIFICATE_BYTES+e::MAX_ENTRY_BYTES+e::MAX_COMMIT_CERTIFICATE_BYTES+e::MAX_ANCESTRY_BYTES;
const MAX_LOG_FRAME:usize=if MAX_ADOPT_FRAME>MAX_COVERED_FRAME{MAX_ADOPT_FRAME}else{MAX_COVERED_FRAME};
const MAX_MAP:usize=32768;
const MAX_FLOORS:u64=65536;
const MAX_STAGE:usize=64;
const FLOOR_LOCK:&str="FLOOR.LOCK";
const STAGE:&str=".atom-election-floor-stage-";
fn bad(s:&'static str)->Error{Error::Invalid(s)}
fn hash(b:&[u8])->[u8;64]{Blake2b512::digest(b).into()}
fn hex<const N:usize>(s:&str)->Result<[u8;N]>{
    if s.len()!=N*2||!s.bytes().all(|b|b.is_ascii_hexdigit()){return Err(bad("election endpoint map hex field"));}
    let mut b=[0;N];for(i,x)in b.iter_mut().enumerate(){*x=u8::from_str_radix(&s[i*2..i*2+2],16).map_err(|_|bad("election endpoint map hex"))?;}Ok(b)
}
#[derive(Clone,Debug)]
struct Endpoint{node:NodeId,address:SocketAddr,hostname:String,ca:PathBuf,leaf:[u8;64]}
/// Exact, independently pinned local endpoint map. No network-supplied
/// endpoint or CA path is accepted. Format: ATOMDB-ELECTION-ENDPOINTS-V1
/// TAB membership digest, newline then one tab-separated row per member:
/// node hex, literal socket address, TLS name, absolute local CA path, leaf pin.
#[derive(Clone,Debug)]
pub struct ElectionPeerMap{membership:VerifiedMembership,pin:[u8;64],endpoints:BTreeMap<NodeId,Endpoint>}
impl ElectionPeerMap{
    pub fn artifact_digest(b:&[u8])->[u8;64]{hash(b)}
    pub fn verify(membership:VerifiedMembership,bytes:&[u8],pin:[u8;64])->Result<Self>{
        if bytes.is_empty()||bytes.len()>MAX_MAP||pin==[0;64]||hash(bytes)!=pin{return Err(bad("election endpoint map exact independent pin/size mismatch"));}
        let text=std::str::from_utf8(bytes).map_err(|_|bad("election endpoint map UTF8"))?;
        let mut lines=text.lines();
        let header=lines.next().ok_or(bad("election endpoint map header missing"))?;
        let (magic,mp)=header.split_once('\t').ok_or(bad("election endpoint map header"))?;
        if magic!="ATOMDB-ELECTION-ENDPOINTS-V1"||hex::<64>(mp)?!=membership.pin(){return Err(bad("election endpoint map membership mismatch"));}
        let mut endpoints=BTreeMap::new();let mut addresses=BTreeSet::new();let mut leaves=BTreeSet::new();
        for line in lines{
            if endpoints.len()>=e::MAX_MEMBERS{return Err(bad("election endpoint count bound"));}
            let f:Vec<_>=line.split('\t').collect();
            if f.len()!=5{return Err(bad("election endpoint row fields"));}
            let node=hex::<16>(f[0])?;membership.key(node)?;
            let address=f[1].parse::<SocketAddr>().map_err(|_|bad("election endpoint literal address"))?;
            if address.port()==0||address.ip().is_unspecified()||address.ip().is_multicast()||!addresses.insert(address){return Err(bad("election endpoint duplicate or invalid address"));}
            let hostname=f[2];
            if hostname.len()>253||hostname.is_empty()||!hostname.is_ascii()||ServerName::try_from(hostname.to_owned()).is_err(){return Err(bad("election endpoint TLS name"));}
            let ca=PathBuf::from(f[3]);if f[3].len()>2048||!ca.is_absolute(){return Err(bad("election endpoint CA path must be absolute local file"));}
            let leaf=hex::<64>(f[4])?;
            if leaf==[0;64]||!leaves.insert(leaf){return Err(bad("election endpoint missing or duplicate leaf pin"));}
            if endpoints.insert(node,Endpoint{node,address,hostname:hostname.into(),ca,leaf}).is_some(){return Err(bad("election endpoint duplicate node"));}
        }
        if endpoints.len()!=membership.members().len(){return Err(bad("election endpoint map must contain exact fixed membership"));}
        Ok(Self{membership,pin,endpoints})
    }
    pub fn pin(&self)->[u8;64]{self.pin}
    fn peer(&self,node:NodeId)->Result<&Endpoint>{self.endpoints.get(&node).ok_or(bad("unknown election endpoint"))}
    fn pinned_client(&self,node:NodeId,timeout:Duration,protocol:&[u8])->Result<Client>{
        let peer=self.peer(node)?;
        let c=Client::connect_for(peer.address,&peer.hostname,&peer.ca,timeout,protocol,true)?;
        if c.verified_peer_leaf_blake2b512()?!=peer.leaf{
            c.close_before_authentication();return Err(bad("election TLS leaf differs from independent endpoint pin"));
        }
        Ok(c)
    }
    /// Strict TLS chain, hostname, PQ profile and exact independently pinned
    /// leaf BEFORE sending the candidate request. Authenticate and bind the
    /// returned signed vote to the expected peer and exact request.
    pub fn request_vote(&self,node:NodeId,artifact:&[u8],timeout:Duration)->Result<Option<Vec<u8>>>{
        let request=Request::verify(artifact,&self.membership)?;
        let peer=self.peer(node)?;
        let mut c=self.pinned_client(node,timeout,ELECTION_ALPN)?;
        let r=c.request_bounded(artifact,e::VOTE_BYTES+1)?;
        match r.status{
            OK=>{let v=Vote::verify(&r.data,&self.membership,request)?;
                if v.voter!=peer.node{return Err(bad("election grant signer differs from pinned endpoint node"));}Ok(Some(r.data))}
            DENIED if r.data.is_empty()=>Ok(None),
            _=>Err(bad("election peer rejected request or returned malformed response"))
        }
    }
    pub fn append_entry(&self,node:NodeId,election:&[u8],artifact:&[u8],timeout:Duration)->Result<Vec<u8>>{
        if election.len()>e::MAX_CERTIFICATE_BYTES||artifact.len()<e::ENTRY_HEADER_BYTES||artifact.len()>e::MAX_ENTRY_BYTES{return Err(bad("replicated network append bounds"));}
        let head=&artifact[..e::ENTRY_HEADER_BYTES];EntryHeader::verify(&self.membership,election,head)?;
        let mut client=self.pinned_client(node,timeout,REPLICATED_LOG_ALPN)?;
        let mut frame=Zeroizing::new(Vec::with_capacity(5+election.len()+artifact.len()));frame.push(APPEND);frame.extend_from_slice(&(election.len()as u32).to_be_bytes());frame.extend_from_slice(election);frame.extend_from_slice(artifact);
        let r=client.request_bounded(&frame,e::ACK_BYTES+1)?;
        if r.status!=OK{return Err(bad("replicated peer did not acknowledge append"));}
        let ack=AppendAck::verify(&self.membership,election,head,&r.data)?;
        if ack.voter!=node{return Err(bad("replicated append ACK differs from pinned endpoint node"));}
        Ok(r.data)
    }
    pub fn heartbeat(&self,node:NodeId,election:&[u8],artifact:&[u8],timeout:Duration)->Result<HeartbeatReceipt>{
        if election.len()>e::MAX_CERTIFICATE_BYTES||artifact.len()!=e::HEARTBEAT_BYTES{return Err(bad("heartbeat network bounds"));}
        Heartbeat::verify(&self.membership,election,artifact)?;
        let mut client=self.pinned_client(node,timeout,REPLICATED_LOG_ALPN)?;
        let mut frame=Zeroizing::new(Vec::with_capacity(5+election.len()+artifact.len()));frame.push(HEARTBEAT);
        frame.extend_from_slice(&(election.len()as u32).to_be_bytes());frame.extend_from_slice(election);frame.extend_from_slice(artifact);
        let r=client.request_bounded(&frame,e::HEARTBEAT_RECEIPT_BYTES+1)?;
        if r.status!=OK{return Err(bad("peer did not confirm current heartbeat"));}
        let receipt=HeartbeatReceipt::verify(&self.membership,election,artifact,&r.data)?;
        if receipt.node!=node{return Err(bad("heartbeat receipt differs from pinned endpoint node"));}
        Ok(receipt)
    }
    pub fn adopt_entry(&self,node:NodeId,current:&[u8],old:&[u8],artifact:&[u8],chain:&[u8],timeout:Duration)->Result<AdoptionReceipt>{
        if current.len()>e::MAX_CERTIFICATE_BYTES||old.len()>e::MAX_CERTIFICATE_BYTES||artifact.len()<e::ENTRY_HEADER_BYTES||artifact.len()>e::MAX_ENTRY_BYTES||chain.len()>e::MAX_ANCESTRY_BYTES{return Err(bad("inherited network artifact bounds"));}
        e::verify_certificate(&self.membership,current)?;
        let h=EntryHeader::verify(&self.membership,old,&artifact[..e::ENTRY_HEADER_BYTES])?;
        let mut client=self.pinned_client(node,timeout,REPLICATED_LOG_ALPN)?;
        let mut frame=Zeroizing::new(Vec::with_capacity(17+current.len()+old.len()+artifact.len()+chain.len()));
        frame.push(ADOPT);for size in [current.len(),old.len(),artifact.len(),chain.len()]{frame.extend_from_slice(&(size as u32).to_be_bytes());}
        frame.extend_from_slice(current);frame.extend_from_slice(old);frame.extend_from_slice(artifact);frame.extend_from_slice(chain);
        let r=client.request_bounded(&frame,e::ADOPTION_RECEIPT_BYTES+1)?;
        if r.status!=OK{return Err(bad("peer did not acknowledge inherited adoption"));}
        let receipt=AdoptionReceipt::verify(&self.membership,current,h.position(),&r.data)?;
        if receipt.node!=node{return Err(bad("inherited adoption receipt differs from pinned node"));}
        Ok(receipt)
    }
    pub fn install_covered_entry(&self,node:NodeId,election:&[u8],artifact:&[u8],proof:&[u8],chain:&[u8],timeout:Duration)->Result<CoveredCommitReceipt>{
        if election.len()>e::MAX_CERTIFICATE_BYTES||artifact.len()<e::ENTRY_HEADER_BYTES||artifact.len()>e::MAX_ENTRY_BYTES||proof.len()>e::MAX_COMMIT_CERTIFICATE_BYTES||chain.is_empty()||chain.len()>e::MAX_ANCESTRY_BYTES{return Err(bad("covered historical network artifact bounds"));}
        let h=EntryHeader::verify(&self.membership,election,&artifact[..e::ENTRY_HEADER_BYTES])?;
        CommitCertificate::verify(&self.membership,proof)?;
        let mut client=self.pinned_client(node,timeout,REPLICATED_LOG_ALPN)?;
        let mut frame=Zeroizing::new(Vec::with_capacity(17+election.len()+artifact.len()+proof.len()+chain.len()));
        frame.push(COVERED);for size in [election.len(),artifact.len(),proof.len(),chain.len()]{frame.extend_from_slice(&(size as u32).to_be_bytes());}
        frame.extend_from_slice(election);frame.extend_from_slice(artifact);frame.extend_from_slice(proof);frame.extend_from_slice(chain);
        let r=client.request_bounded(&frame,e::COVERED_RECEIPT_BYTES+1)?;
        if r.status!=OK{return Err(bad("covered peer did not confirm committed ancestor"));}
        let receipt=CoveredCommitReceipt::verify(&self.membership,h.position(),proof,&r.data)?;
        if receipt.node!=node{return Err(bad("covered commit receipt differs from pinned node"));}
        Ok(receipt)
    }
    pub fn install_committed_entry(&self,node:NodeId,election:&[u8],artifact:&[u8],proof:&[u8],timeout:Duration)->Result<CommitReceipt>{
        if election.len()>e::MAX_CERTIFICATE_BYTES||artifact.len()<e::ENTRY_HEADER_BYTES||artifact.len()>e::MAX_ENTRY_BYTES||proof.len()>e::MAX_COMMIT_CERTIFICATE_BYTES{return Err(bad("historical network artifact bounds"));}
        let h=EntryHeader::verify(&self.membership,election,&artifact[..e::ENTRY_HEADER_BYTES])?;
        if CommitCertificate::verify(&self.membership,proof)?.entry!=h{return Err(bad("historical network proof differs from exact entry"));}
        let mut client=self.pinned_client(node,timeout,REPLICATED_LOG_ALPN)?;
        let mut frame=Zeroizing::new(Vec::with_capacity(13+election.len()+artifact.len()+proof.len()));
        frame.push(HISTORICAL);for size in [election.len(),artifact.len(),proof.len()]{frame.extend_from_slice(&(size as u32).to_be_bytes());}
        frame.extend_from_slice(election);frame.extend_from_slice(artifact);frame.extend_from_slice(proof);
        let r=client.request_bounded(&frame,e::COMMIT_RECEIPT_BYTES+1)?;
        if r.status!=OK{return Err(bad("historical peer did not confirm committed entry"));}
        let receipt=CommitReceipt::verify(&self.membership,proof,&r.data)?;
        if receipt.node!=node{return Err(bad("historical commit receipt differs from pinned node"));}
        Ok(receipt)
    }
    pub fn commit_entry(&self,node:NodeId,proof:&[u8],timeout:Duration)->Result<CommitReceipt>{
        CommitCertificate::verify(&self.membership,proof)?;
        let mut client=self.pinned_client(node,timeout,REPLICATED_LOG_ALPN)?;
        // Header contains secret payload salt; protect proof memory too.
        let mut frame=Zeroizing::new(Vec::with_capacity(1+proof.len()));frame.push(COMMIT);frame.extend_from_slice(proof);
        let r=client.request_bounded(&frame,e::COMMIT_RECEIPT_BYTES+1)?;
        if r.status!=OK{return Err(bad("replicated peer did not confirm commit"));}
        let receipt=CommitReceipt::verify(&self.membership,proof,&r.data)?;
        if receipt.node!=node{return Err(bad("replicated commit receipt differs from pinned endpoint node"));}Ok(receipt)
    }
}

fn private_dir(p:&Path)->Result<PathBuf>{
    let m=fs::symlink_metadata(p)?;
    if !m.is_dir()||m.permissions().mode()&0o077!=0{return Err(bad("election floor directory must be private real directory"));}
    let c=fs::canonicalize(p)?;let n=fs::symlink_metadata(&c)?;
    if !n.is_dir()||n.permissions().mode()&0o077!=0||(m.dev(),m.ino())!=(n.dev(),n.ino()){return Err(bad("election floor directory changed"));}
    Ok(c)
}
fn floor_file(path:&Path,max:u64,lock:bool)->Result<File>{
    let m=fs::symlink_metadata(path)?;
    if !m.is_file()||m.permissions().mode()&0o077!=0||m.len()>max||lock&&m.nlink()!=1{return Err(bad("election floor file must be private regular bounded"));}
    let f=OpenOptions::new().read(true).write(lock).open(path)?;let n=f.metadata()?;
    if !n.is_file()||n.permissions().mode()&0o077!=0||n.len()>max||(m.dev(),m.ino())!=(n.dev(),n.ino())||lock&&n.nlink()!=1{
        return Err(bad("election floor file changed"));
    }
    Ok(f)
}
fn floor_path(dir:&Path,seq:u64)->PathBuf{dir.join(format!("floor-{seq:020}.pin"))}
fn read_floor(p:&Path)->Result<Checkpoint>{
    let mut b=Vec::new();floor_file(p,e::CHECKPOINT_BYTES as u64,false)?.take(e::CHECKPOINT_BYTES as u64+1).read_to_end(&mut b)?;
    Checkpoint::from_bytes(&b)
}
/// Local durable no-clobber floor output sink, separate from the node state
/// directory. This is NOT a remote/hardware monotonic trust service: retain
/// these exact checkpoints independently of the node for malicious rollback.
struct FloorSink{dir:PathBuf,_lock:File,last:Option<Checkpoint>}
impl FloorSink{
    fn open(dir:&Path,node:&ElectionNode)->Result<Self>{
        let dir=private_dir(dir)?;
        if dir.starts_with(node.state_directory())||node.state_directory().starts_with(&dir){return Err(bad("node and floor directories must be disjoint"));}
        let lockpath=dir.join(FLOOR_LOCK);
        let lock=match OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&lockpath){
            Ok(f)=>f,Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>floor_file(&lockpath,0,true)?,Err(e)=>return Err(e.into())};
        crate::lock_file(&lock)?;
        let state=node.state()?.checkpoint;
        let mut last:Option<Checkpoint>=None;let mut count=0u64;let mut stages=0usize;
        for entry in fs::read_dir(&dir)?{
            let e=entry?;let name=e.file_name();let name=name.to_str().ok_or(bad("election floor filename UTF8"))?;
            if name==FLOOR_LOCK{continue;}
            if name.starts_with(STAGE){
                stages+=1;if stages>MAX_STAGE{return Err(bad("election floor staging bound"));}
                floor_file(&e.path(),e::CHECKPOINT_BYTES as u64,false)?;continue;
            }
            count+=1;if count>MAX_FLOORS{return Err(bad("election floor count bound"));}
            let digits=name.strip_prefix("floor-").and_then(|s|s.strip_suffix(".pin")).filter(|s|s.len()==20&&s.bytes().all(|x|x.is_ascii_digit())).ok_or(bad("unexpected election floor entry"))?;
            let seq=digits.parse::<u64>().map_err(|_|bad("election floor sequence"))?;
            let c=read_floor(&e.path())?;
            if c.sequence!=seq||c.membership!=state.membership||c.node!=state.node||c.sequence>state.sequence{return Err(bad("election floor identity, future floor or filename mismatch"));}
            if last.is_none_or(|p|p.sequence<c.sequence){last=Some(c);}
        }
        if let Some(c)=last{node.verify_external_floor(c)?;}
        let mut sink=Self{dir,_lock:lock,last};sink.store(state)?;Ok(sink)
    }
    fn store(&mut self,c:Checkpoint)->Result<()>{
        if let Some(last)=self.last{
            if read_floor(&floor_path(&self.dir,last.sequence))?!=last||c.sequence<last.sequence||
                c.membership!=last.membership||c.node!=last.node||c.sequence==last.sequence&&c!=last{
                return Err(bad("election floor removed, fork or rollback"));
            }
            if c==last{File::open(&self.dir)?.sync_all()?;return Ok(());}
        }
        let p=floor_path(&self.dir,c.sequence);
        let mut stage=tempfile::Builder::new().prefix(STAGE).tempfile_in(&self.dir)?;
        stage.write_all(&c.to_bytes())?;stage.as_file().sync_all()?;
        stage.persist_noclobber(&p).map_err(|e|Error::Io(e.error))?;
        File::open(&self.dir)?.sync_all()?;self.last=Some(c);Ok(())
    }
}
struct Inner{node:ElectionNode,floor:FloorSink,failed:bool,native:Option<ReplicatedRawDb>,native_failed:bool,native_last_verified:u64,last_heartbeat:Option<(u64,NodeId,u64,Instant)>}
impl Inner{
    fn state(&self)->Result<NodeState>{if self.failed{Err(Error::Poisoned)}else{self.node.state()}}
    fn persist(&mut self)->Result<()>{
        let c=self.state()?.checkpoint;
        if let Err(e)=self.floor.store(c){self.failed=true;return Err(e);}
        Ok(())
    }
    fn apply_native(&mut self)->Result<()>{
        if self.native_failed{return Err(bad("native replica application requires recovery"));}
        if let Some(native)=self.native.as_mut(){
            let result=(||->Result<()>{
                while native.apply_next(&self.node)?{self.native_last_verified=native.progress(&self.node)?.applied.index;}
                self.native_last_verified=native.progress(&self.node)?.applied.index;Ok(())
            })();
            if result.is_err(){self.native_failed=true;}
            result?;
        }
        Ok(())
    }
    fn native_status(&self)->Result<NativeApplyStatus>{
        let s=self.state()?;
        Ok(NativeApplyStatus{enabled:self.native.is_some(),healthy:self.native.is_some()&&!self.native_failed,last_verified_applied_index:self.native_last_verified,committed_index:s.committed.index})
    }
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct NativeApplyStatus{pub enabled:bool,pub healthy:bool,pub last_verified_applied_index:u64,pub committed_index:u64}
#[derive(Clone,Copy,Debug)]
pub struct HeartbeatHint{pub term:u64,pub leader:NodeId,pub sequence:u64,pub age_ms:u64}
#[derive(Debug)]
pub struct HeartbeatReport{pub term:u64,pub sequence:u64,pub acknowledged:usize,pub unavailable:usize,pub superseded:bool,pub majority:bool,pub peers:Vec<HeartbeatReceipt>}
pub struct CampaignReport{pub term:u64,pub votes:usize,pub unavailable:usize,pub denied:usize,pub superseded:bool,pub certificate:Option<Vec<u8>>}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum ConditionalWrite {
    CommittedApplied(e::LogPosition),
    CommittedPendingApply(e::LogPosition),
    Conflict,
    Pending,
    NotReady,
}
pub struct ReplicationReport{pub position:e::LogPosition,pub accepted:usize,pub unavailable:usize,pub local_committed:bool,pub remote_committed:usize,pub superseded:bool}
/// Shared owner of the exclusive native ElectionNode. Campaign network I/O
/// never holds the node mutex; an inbound newer-term grant can supersede it.
pub struct ElectionControl{inner:Mutex<Inner>,peers:ElectionPeerMap,timeout:Duration,operation:Mutex<()>}
impl ElectionControl{
    pub fn state(&self)->Result<NodeState>{self.inner.lock().map_err(|_|Error::Poisoned)?.state()}
    pub fn native_status(&self)->Result<NativeApplyStatus>{self.inner.lock().map_err(|_|Error::Poisoned)?.native_status()}
    pub fn state_with_native(&self)->Result<(NodeState,NativeApplyStatus)>{let inner=self.inner.lock().map_err(|_|Error::Poisoned)?;Ok((inner.state()?,inner.native_status()?))}
    /// Local operator read of the exact currently applied local committed
    /// prefix. This is not a quorum-linearizable remote read guarantee.
    pub fn native_value(&self,key:u64)->Result<(Option<Zeroizing<Vec<u8>>>,u64)>{
        let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;
        let status=inner.native_status()?;
        if !status.healthy||status.last_verified_applied_index!=status.committed_index{return Err(bad("native replica is missing, unhealthy or behind committed log"));}
        if key==0{return Err(bad("native replica marker is reserved"));}
        let result={let Inner{node,native,..}=&mut *inner;native.as_mut().ok_or(bad("native replica not attached"))?.get(node,key)};
        match result{Ok(value)=>Ok((value.map(Zeroizing::new),status.last_verified_applied_index)),Err(error)=>{inner.native_failed=true;Err(error)}}

    }
    /// Stable cluster authentication identity scoped to this signed membership.
    pub fn quorum_client_identity(&self)->[u8;16]{super::quorum_raw::cluster_identity(self.peers.membership.pin())}
    pub(crate) fn local_leaf_pin(&self)->Result<[u8;64]>{Ok(self.peers.peer(self.state()?.checkpoint.node)?.leaf)}
    pub fn native_value_at(&self,key:u64)->Result<(Option<Zeroizing<Vec<u8>>>,e::LogPosition)>{
        let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;
        let status=inner.native_status()?;let state=inner.state()?;
        if !status.healthy||status.last_verified_applied_index!=status.committed_index||key==0{
            return Err(bad("native replica is missing, unhealthy, behind or key is reserved"));
        }
        let result={let Inner{node,native,..}=&mut *inner;native.as_mut().ok_or(bad("native replica not attached"))?.get(node,key)};
        match result{Ok(value)=>Ok((value.map(Zeroizing::new),state.committed)),Err(error)=>{inner.native_failed=true;Err(error)}}
    }
    fn exact_committed(inner:&Inner,position:e::LogPosition)->Result<bool>{
        let s=inner.state()?;
        Ok(position.index<=s.committed.index&&(position==e::LogPosition::GENESIS||inner.node.accepted_header(position.index)?.position()==position))
    }
    /// Match a requested logical write to the *exact immediate successor* of
    /// its retained predecessor, never merely a greater committed index.
    /// None means the predecessor equals the current tip with no accepted suffix.
    fn conditional_status(inner:&Inner,expected:e::LogPosition,payload:&[u8])->Result<Option<ConditionalWrite>>{
        expected.validate()?;let next=expected.index.checked_add(1).ok_or(bad("conditional write index exhausted"))?;
        let state=inner.state()?;
        if expected.index>state.committed.index{return Ok(Some(ConditionalWrite::NotReady));}
        if !Self::exact_committed(inner,expected)?{return Ok(Some(ConditionalWrite::Conflict));}
        if next<=state.committed.index{
            let h=inner.node.accepted_header(next)?;
            if h.previous!=expected{return Err(Error::Corrupt("conditional committed predecessor mismatch"));}
            if inner.node.committed_payload(next)?.as_slice()!=payload{return Ok(Some(ConditionalWrite::Conflict));}
            let native=inner.native_status()?;
            return Ok(Some(if native.healthy&&native.last_verified_applied_index>=next{ConditionalWrite::CommittedApplied(h.position())}
                          else{ConditionalWrite::CommittedPendingApply(h.position())}));
        }
        if state.last!=state.committed{return Ok(Some(ConditionalWrite::Pending));}
        Ok(None)
    }
    /// CAS predecessor + exact operation body is a retry token. A new attempt
    /// requires the same token; never transparently rebase an ambiguous write.
    pub fn conditional_replicate(&self,election:Option<&[u8]>,expected:e::LogPosition,payload:&[u8])->Result<ConditionalWrite>{
        crate::replicated_apply::decode_batch(payload)?;
        if !payload.starts_with(b"ATDBREQ1"){return Err(bad("conditional write requires request envelope"));}
        let _operation=self.operation.lock().map_err(|_|Error::Poisoned)?;
        let (artifact,ack)={
            let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;
            if let Some(status)=Self::conditional_status(&inner,expected,payload)?{return Ok(status);}
            let Some(cert)=election else{return Ok(ConditionalWrite::NotReady);};
            let status=inner.native_status()?;
            if !status.healthy||status.last_verified_applied_index!=status.committed_index{return Ok(ConditionalWrite::NotReady);}
            // Check and append under the same lock: no inbound operation can
            // advance the predecessor between validation and acceptance.
            let result=inner.node.propose_entry(cert,payload)?;inner.persist()?;result
        };
        // Lost vote, connection or native apply errors are ambiguous. Do not
        // return a successful write without exact verified local commitment.
        let result=self.replicate_artifact(election.unwrap(),&artifact,ack);
        let inner=self.inner.lock().map_err(|_|Error::Poisoned)?;
        match Self::conditional_status(&inner,expected,payload)?{
            Some(status)=>Ok(status),
            None=>{let _=result;Ok(ConditionalWrite::Pending)}
        }
    }
    pub fn verified_election(&self,certificate:&[u8])->Result<Request>{e::verify_certificate(&self.peers.membership,certificate)}
    pub fn replicated_log_enabled(&self)->Result<bool>{let inner=self.inner.lock().map_err(|_|Error::Poisoned)?;inner.state()?;inner.node.replicated_log_enabled()}
    pub fn committed_position_at(&self,index:u64)->Result<e::LogPosition>{
        let inner=self.inner.lock().map_err(|_|Error::Poisoned)?;let s=inner.state()?;
        if index>s.committed.index{return Err(bad("index not in committed log"));}
        if index==0{Ok(e::LogPosition::GENESIS)}else{Ok(inner.node.accepted_header(index)?.position())}
    }
    pub fn heartbeat_hint(&self)->Result<Option<HeartbeatHint>>{
        let inner=self.inner.lock().map_err(|_|Error::Poisoned)?;let s=inner.state()?;
        Ok(inner.last_heartbeat.filter(|(term,_,_,_)|*term==s.term).map(|(term,leader,sequence,at)|HeartbeatHint{term,leader,sequence,age_ms:at.elapsed().as_millis().min(u64::MAX as u128)as u64}))
    }
    fn receive_heartbeat(&self,election:&[u8],artifact:&[u8])->Result<Vec<u8>>{
        let h=Heartbeat::verify(&self.peers.membership,election,artifact)?;
        let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;let s=inner.state()?;
        if h.term<s.term||inner.last_heartbeat.is_some_and(|(term,leader,sequence,_)|h.term==term&&(h.leader!=leader||h.sequence<=sequence)){
            return Err(bad("stale or replayed certified heartbeat"));
        }
        let receipt=inner.node.observe_heartbeat(election,artifact)?;inner.persist()?;
        inner.last_heartbeat=Some((h.term,h.leader,h.sequence,Instant::now()));Ok(receipt)
    }
    /// One bounded, operator-triggered current-term contact attempt. A
    /// majority observation is point-in-time evidence, never a read/write lease.
    pub fn heartbeat_once(&self,election:&[u8],sequence:u64)->Result<HeartbeatReport>{
        let artifact={let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;inner.state()?;
            let artifact=inner.node.heartbeat(election,sequence)?;inner.persist()?;artifact};
        let h=Heartbeat::verify(&self.peers.membership,election,&artifact)?;let mut peers=Vec::new();let mut unavailable=0;
        let current=|s:NodeState|s.term==h.term&&s.checkpoint.node==h.leader&&s.voted_for==Some(h.leader)&&s.request_digest==h.request_digest;
        if current(self.state()?){
            // Fixed membership caps this fanout at 14 peers. A slow or
            // unavailable peer cannot serially delay all other contact.
            let replies=thread::scope(|scope|{
                let mut jobs=Vec::new();
                for peer in self.peers.endpoints.keys().copied().filter(|p|*p!=h.leader){
                    let artifact=&artifact;
                    jobs.push(scope.spawn(move||self.peers.heartbeat(peer,election,artifact,self.timeout)));
                }
                jobs.into_iter().map(|job|job.join().unwrap_or(Err(Error::Poisoned))).collect::<Vec<_>>()
            });
            for reply in replies{match reply{Ok(receipt)=>peers.push(receipt),Err(_)=>unavailable+=1}}
        }
        let superseded=!current(self.state()?);let acknowledged=peers.len()+1;
        Ok(HeartbeatReport{term:h.term,sequence:h.sequence,acknowledged,unavailable,superseded,majority:!superseded&&acknowledged>=self.peers.membership.quorum(),peers})
    }
    fn grant(&self,artifact:&[u8])->Result<Option<Vec<u8>>>{
        // Reject malformed/signature failures before contending on node state.
        Request::verify(artifact,&self.peers.membership)?;
        let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;
        inner.state()?;
        let vote=inner.node.grant(artifact)?;
        // Even a valid denial may advance the durable term. Do not emit
        // response (vote or denial) until local floor output is durable.
        inner.persist()?;Ok(vote)
    }
    fn accept_entry(&self,election:&[u8],artifact:&[u8])->Result<Vec<u8>>{
        let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;inner.state()?;
        let ack=inner.node.append_entry(election,artifact)?;inner.persist()?;Ok(ack)
    }
    fn confirm_commit(&self,proof:&[u8])->Result<Vec<u8>>{
        let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;inner.state()?;
        let receipt=inner.node.commit_entry_receipt(proof)?;inner.persist()?;
        // The receipt acknowledges the durable LOG, even if native apply
        // fails. The local status separately exposes native recovery required.
        let _=inner.apply_native();Ok(receipt)
    }
    fn adopt_inherited(&self,current:&[u8],old:&[u8],artifact:&[u8],chain:&[u8])->Result<Vec<u8>>{
        let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;inner.state()?;
        let receipt=inner.node.adopt_entry(current,old,artifact,chain)?;inner.persist()?;Ok(receipt)
    }
    fn install_covered(&self,election:&[u8],artifact:&[u8],proof:&[u8],chain:&[u8])->Result<Vec<u8>>{
        let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;inner.state()?;
        let receipt=inner.node.install_covered_entry_receipt(election,artifact,proof,chain)?;inner.persist()?;let _=inner.apply_native();Ok(receipt)
    }
    fn install_historical(&self,election:&[u8],artifact:&[u8],proof:&[u8])->Result<Vec<u8>>{
        let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;inner.state()?;
        let receipt=inner.node.install_committed_entry_receipt(election,artifact,proof)?;inner.persist()?;let _=inner.apply_native();Ok(receipt)
    }
    /// Trusted operator pushes exact committed sequential artifacts to one
    /// pinned peer. Only a strictly older uncommitted conflicting suffix
    /// can be repaired by an exact majority proof; no leadership claim.
    /// Count returned is verified durable peer receipts; retry from first
    /// unconfirmed index is safe. Missing exact old proof stops the operation.
    pub fn catchup_peer(&self,peer:NodeId,start:u64,limit:usize)->Result<usize>{
        if start==0||!(1..=64).contains(&limit)||peer==self.state()?.checkpoint.node{return Err(bad("historical catch-up target/range bound"));}
        self.peers.peer(peer)?;let mut confirmed=0;
        for offset in 0..limit{
            let index=start.checked_add(offset as u64).ok_or(bad("historical catch-up index overflow"))?;
            let (cert,artifact,proof,chain)={let inner=self.inner.lock().map_err(|_|Error::Poisoned)?;let s=inner.state()?;
                if index>s.committed.index{break;}inner.node.covered_committed_artifact(index)?};
            let ok=if chain.is_empty(){self.peers.install_committed_entry(peer,&cert,&artifact,&proof,self.timeout).is_ok()}
                else{self.peers.install_covered_entry(peer,&cert,&artifact,&proof,&chain,self.timeout).is_ok()};
            if !ok{break;}
            confirmed+=1;
        }
        Ok(confirmed)
    }
    /// Resolve a newly elected candidate's authenticated inherited tail by
    /// preserving exact old entry identities, then committing a current-term
    /// barrier through the same distinct-majority durable ACK path.
    pub fn resolve_inherited(&self,election:&[u8])->Result<ReplicationReport>{
        let _operation=self.operation.lock().map_err(|_|Error::Poisoned)?;
        let request=e::verify_certificate(&self.peers.membership,election)?;
        let current=|s:NodeState|s.checkpoint.node==request.candidate&&s.term==request.term&&s.voted_for==Some(request.candidate)&&s.request_digest==request.request_digest();
        if request.last.index<=request.committed.index||request.last.index-request.committed.index>e::MAX_INHERITED_ENTRIES as u64{return Err(bad("inherited resolution requires bounded nonempty certified tail"));}
        {
            let inner=self.inner.lock().map_err(|_|Error::Poisoned)?;let s=inner.state()?;
            if !current(s){return Err(bad("inherited resolution no longer current elected candidate"));}
            if inner.native_failed&&s.last==request.last{return Err(bad("native apply recovery required before new barrier"));}
            if s.last!=request.last{
                let (_,artifact)=inner.node.accepted_artifact(s.last.index)?;let h=inner.node.accepted_header(s.last.index)?;
                if !Self::current(s,h)||h.previous!=request.last||&artifact[e::ENTRY_HEADER_BYTES..]!=crate::replicated_apply::BARRIER_PAYLOAD{
                    return Err(bad("inherited resolution requires exact latest barrier or certified tail"));
                }
            }
        }
        // Retrieve each original artifact once, send it to the remaining
        // peers outside the lock, and never treat adoption as an old ACK.
        let mut remaining=self.peers.endpoints.keys().copied().filter(|p|*p!=request.candidate).collect::<Vec<_>>();
        for index in request.committed.index.checked_add(1).ok_or(bad("inherited index overflow"))?..=request.last.index{
            let (old,artifact,chain)={let inner=self.inner.lock().map_err(|_|Error::Poisoned)?;if !current(inner.state()?){return Err(bad("inherited resolution superseded"));}inner.node.adoption_artifact(election,index)?};
            remaining.retain(|peer|self.peers.adopt_entry(*peer,election,&old,&artifact,&chain,self.timeout).is_ok());
        }
        let (artifact,ack)={
            let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;let s=inner.state()?;
            if !current(s){return Err(bad("inherited resolution superseded before barrier"));}
            let result=if s.last==request.last{inner.node.propose_entry(election,crate::replicated_apply::BARRIER_PAYLOAD)?}
            else{
                let (cert,artifact)=inner.node.accepted_artifact(s.last.index)?;let h=inner.node.accepted_header(s.last.index)?;
                if !Self::current(s,h)||h.previous!=request.last||&artifact[e::ENTRY_HEADER_BYTES..]!=crate::replicated_apply::BARRIER_PAYLOAD{return Err(bad("inherited resolution changed barrier"));}
                let ack=inner.node.append_entry(&cert,&artifact)?;(artifact,ack)
            };
            inner.persist()?;result
        };
        self.replicate_artifact(election,&artifact,ack)
    }
    pub fn replicate(&self,election:&[u8],payload:&[u8])->Result<ReplicationReport>{
        let _operation=self.operation.lock().map_err(|_|Error::Poisoned)?;
        let (artifact,ack)={
            let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;
            let state=inner.state()?;
            if inner.native_failed{return Err(bad("native replica application requires recovery before new writes"));}
            if state.last!=state.committed{return Err(bad("replicated uncommitted tail requires exact resume"));}
            let result=inner.node.propose_entry(election,payload)?;inner.persist()?;result
        };
        self.replicate_artifact(election,&artifact,ack)
    }
    pub fn resume_replication(&self,index:u64)->Result<ReplicationReport>{
        let _operation=self.operation.lock().map_err(|_|Error::Poisoned)?;
        self.resume_replication_inner(index)
    }
    pub fn try_resume_replication(&self,index:u64)->Result<Option<ReplicationReport>>{
        match self.operation.try_lock(){
            Ok(_guard)=>self.resume_replication_inner(index).map(Some),
            Err(std::sync::TryLockError::WouldBlock)=>Ok(None),
            Err(std::sync::TryLockError::Poisoned(_))=>Err(Error::Poisoned),
        }
    }
    fn resume_replication_inner(&self,index:u64)->Result<ReplicationReport>{
        let (election,artifact,ack)={
            let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;let s=inner.state()?;
            if index==0||index!=s.last.index{return Err(bad("replication resume requires exact latest accepted entry"));}
            let (cert,artifact)=inner.node.accepted_artifact(index)?;
            let h=EntryHeader::verify(&self.peers.membership,&cert,&artifact[..e::ENTRY_HEADER_BYTES])?;
            if !Self::current(s,h){return Err(bad("replication resume no longer current elected candidate"));}
            let ack=inner.node.append_entry(&cert,&artifact)?;inner.persist()?;(cert,artifact,ack)
        };
        self.replicate_artifact(&election,&artifact,ack)
    }
    fn current(s:NodeState,h:EntryHeader)->bool{
        s.checkpoint.node==h.leader&&s.term==h.term&&s.voted_for==Some(h.leader)&&s.request_digest==h.election_request_digest
    }
    fn replicate_artifact(&self,election:&[u8],artifact:&[u8],local_ack:Vec<u8>)->Result<ReplicationReport>{
        let header=&artifact[..e::ENTRY_HEADER_BYTES];let h=EntryHeader::verify(&self.peers.membership,election,header)?;
        let mut acks=vec![local_ack];let mut accepted_peers=Vec::new();let mut unavailable=0;
        for peer in self.peers.endpoints.keys().copied().filter(|p|*p!=h.leader){
            let inner=self.inner.lock().map_err(|_|Error::Poisoned)?;let state=inner.state()?;if !Self::current(state,h){return Ok(ReplicationReport{position:h.position(),accepted:acks.len(),unavailable,local_committed:Self::exact_committed(&inner,h.position())?,remote_committed:0,superseded:true});}drop(inner);
            match self.peers.append_entry(peer,election,artifact,self.timeout){Ok(ack)=>{acks.push(ack);accepted_peers.push(peer);},Err(_)=>unavailable+=1}
        }
        let proof={
            let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;let s=inner.state()?;
            let superseded=!Self::current(s,h);
            if superseded||acks.len()<self.peers.membership.quorum(){
                return Ok(ReplicationReport{position:h.position(),accepted:acks.len(),unavailable,local_committed:Self::exact_committed(&inner,h.position())?,remote_committed:0,superseded});
            }
            let proof=Zeroizing::new(CommitCertificate::build(&self.peers.membership,election,header,&acks)?);
            inner.node.commit_entry(&proof)?;inner.persist()?;let _=inner.apply_native();proof
        };
        let mut remote_committed=0;
        // The local current-term quorum proof was committed before release.
        // Remote commit confirmation can lag, and is reported separately.
        for peer in accepted_peers{if self.peers.commit_entry(peer,&proof,self.timeout).is_ok(){remote_committed+=1;}}
        Ok(ReplicationReport{position:h.position(),accepted:acks.len(),unavailable,local_committed:true,remote_committed,superseded:!Self::current(self.state()?,h)})
    }
    pub fn campaign(&self,resume:bool)->Result<CampaignReport>{
        let (artifact,self_vote,requested)={
            let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;
            inner.state()?;
            let (artifact,vote)=if resume{inner.node.resume_election()?}else{inner.node.start_election()?};
            inner.persist()?;
            let r=Request::verify(&artifact,&self.peers.membership)?;
            (artifact,vote,r)
        };
        let mut votes=vec![self_vote];let mut unavailable=0;let mut denied=0;
        let quorum=self.peers.membership.quorum();
        for peer in self.peers.endpoints.keys().copied().filter(|p|*p!=requested.candidate){
            if votes.len()>=quorum{break;}
            // A higher-term inbound vote can end the campaign early.
            let current=self.state()?;
            if current.term!=requested.term||current.voted_for!=Some(requested.candidate)||current.request_digest!=requested.request_digest(){
                return Ok(CampaignReport{term:requested.term,votes:votes.len(),unavailable,denied,superseded:true,certificate:None});
            }
            match self.peers.request_vote(peer,&artifact,self.timeout){
                Ok(Some(v))=>votes.push(v),Ok(None)=>denied+=1,Err(_)=>unavailable+=1,
            }
        }
        let mut inner=self.inner.lock().map_err(|_|Error::Poisoned)?;
        let state=inner.state()?;
        inner.persist()?;
        let superseded=state.term!=requested.term||state.voted_for!=Some(requested.candidate)||state.request_digest!=requested.request_digest();
        // No live role or writer token is created. This is a point-in-time
        // check before forming a historical certificate, not fencing.
        let certificate=if !superseded&&votes.len()>=quorum{Some(e::certificate(&self.peers.membership,&artifact,&votes)?)}else{None};
        Ok(CampaignReport{term:requested.term,votes:votes.len(),unavailable,denied,superseded,certificate})
    }
}
pub struct ElectionNetwork{listener:TcpListener,tls:Arc<TlsConfig>,control:Arc<ElectionControl>,timeout:Duration,max_connections:usize}
impl ElectionNetwork{
    #[allow(clippy::too_many_arguments)]
    pub fn bind(node:ElectionNode,peers:ElectionPeerMap,cert:impl AsRef<Path>,key:impl AsRef<Path>,floor_dir:impl AsRef<Path>,timeout:Duration,max_connections:usize,allow_remote:bool)->Result<Self>{
        if timeout<Duration::from_millis(100)||timeout>Duration::from_secs(10)||!(1..=32).contains(&max_connections){return Err(bad("election listener timeout or connection bounds"));}
        let state=node.state()?;
        if node.membership().pin()!=peers.membership.pin(){return Err(bad("election node/endpoint membership mismatch"));}
        let self_peer=peers.peer(state.checkpoint.node)?;
        if !allow_remote&&!self_peer.address.ip().is_loopback(){return Err(bad("remote election listener requires explicit allow-remote"));}
        let mut tls=tls_config_for(cert.as_ref(),key.as_ref(),ELECTION_ALPN,true,Some(self_peer.leaf))?;
        Arc::get_mut(&mut tls).ok_or(Error::Poisoned)?.alpn_protocols.push(REPLICATED_LOG_ALPN.to_vec());
        let floor=FloorSink::open(floor_dir.as_ref(),&node)?;
        let listener=TcpListener::bind(self_peer.address)?;listener.set_nonblocking(true)?;
        let control=Arc::new(ElectionControl{inner:Mutex::new(Inner{node,floor,failed:false,native:None,native_failed:false,native_last_verified:0,last_heartbeat:None}),peers,timeout,operation:Mutex::new(())});
        Ok(Self{listener,tls,control,timeout,max_connections})
    }
    /// Open a separately initialized encrypted raw replica before serving.
    /// Authenticate node/marker and replay the complete committed prefix
    /// before reporting readiness; no writes before quorum or writable lease.
    pub fn attach_native_raw(&mut self,path:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)->Result<NativeApplyStatus>{
        let path=fs::canonicalize(path.as_ref())?;
        let mut inner=self.control.inner.lock().map_err(|_|Error::Poisoned)?;
        inner.state()?;
        if inner.native.is_some()||path.starts_with(inner.node.state_directory())||path.starts_with(&inner.floor.dir){
            return Err(bad("native apply file must be separate and attached exactly once"));
        }
        let native=ReplicatedRawDb::open(&path,password,key,&inner.node)?;
        inner.native_last_verified=native.progress(&inner.node)?.applied.index;
        inner.native=Some(native);inner.apply_native()?;
        inner.native_status()
    }
    pub fn local_addr(&self)->Result<SocketAddr>{Ok(self.listener.local_addr()?)}
    pub fn control(&self)->Arc<ElectionControl>{self.control.clone()}
    pub fn serve(self,stop:Arc<AtomicBool>)->Result<()>{
        let active=Arc::new(AtomicUsize::new(0));let mut threads:Vec<thread::JoinHandle<()>>=Vec::new();
        let mut window=Instant::now();let mut accepted=0usize;
        let result=loop{
            let mut i=0;while i<threads.len(){if threads[i].is_finished(){let _=threads.swap_remove(i).join();}else{i+=1;}}
            if stop.load(Ordering::Acquire){break Ok(());}
            match self.listener.accept(){
                Ok((socket,_))=>{
                    if window.elapsed()>=Duration::from_secs(60){window=Instant::now();accepted=0;}
                    // Constant-memory total handshake admission bound. A
                    // malicious peer may exhaust availability, not votes.
                    if accepted>=256{drop(socket);continue;}accepted+=1;
                    if let Some(guard)=reserve(&active,self.max_connections){
                        let control=self.control.clone();let tls=self.tls.clone();let timeout=self.timeout;
                        let spawn=thread::Builder::new().name("atomdb-election-peer".into()).spawn(move||{
                            let _guard=guard;let _=serve_one(socket,tls,control,timeout);
                        });
                        match spawn{Ok(t)=>threads.push(t),Err(e)=>break Err(Error::Io(e))}
                    } // otherwise drop unopened socket; no request read
                }
                Err(e) if e.kind()==io::ErrorKind::WouldBlock=>thread::sleep(Duration::from_millis(10)),
                Err(e)=>break Err(e.into()),
            }
        };
        for t in threads{let _=t.join();}
        result
    }
}
fn serve_one(socket:TcpStream,tls:Arc<TlsConfig>,control:Arc<ElectionControl>,timeout:Duration)->Result<()>{
    let mut conn=ServerConnection::new(tls).map_err(io_other)?;conn.set_buffer_limit(Some(64*1024));
    let mut socket=DeadlineSocket::new(socket,timeout)?;
    while conn.is_handshaking(){conn.complete_io(&mut socket)?;}
    let is_election=conn.alpn_protocol()==Some(ELECTION_ALPN);
    if !is_election&&conn.alpn_protocol()!=Some(REPLICATED_LOG_ALPN)||!pq_connection_ok(conn.negotiated_key_exchange_group(),conn.negotiated_cipher_suite()){
        return Err(bad("election/replication TLS ALPN/profile mismatch"));
    }
    let mut stream=StreamOwned::new(conn,socket);stream.sock.reset();
    let Some(frame)=read_frame(&mut stream,if is_election{e::REQUEST_BYTES}else{MAX_LOG_FRAME})? else{return Ok(());};
    let response=if is_election{
        if frame.len()!=e::REQUEST_BYTES{return Err(bad("election request frame length"));}
        control.grant(&frame)
    }else{
        match frame[0]{
            APPEND if frame.len()>=5=>{
                let n=u32::from_be_bytes(frame[1..5].try_into().unwrap())as usize;
                if n>e::MAX_CERTIFICATE_BYTES||frame.len()<5+n+e::ENTRY_HEADER_BYTES||frame.len()>5+n+e::MAX_ENTRY_BYTES{
                    return Err(bad("replicated network append frame length"));
                }
                control.accept_entry(&frame[5..5+n],&frame[5+n..]).map(Some)
            }
            COMMIT if frame.len()<=1+e::MAX_COMMIT_CERTIFICATE_BYTES=>control.confirm_commit(&frame[1..]).map(Some),
            HISTORICAL if frame.len()>=13=>{
                let nc=u32::from_be_bytes(frame[1..5].try_into().unwrap())as usize;
                let ne=u32::from_be_bytes(frame[5..9].try_into().unwrap())as usize;
                let np=u32::from_be_bytes(frame[9..13].try_into().unwrap())as usize;
                if nc>e::MAX_CERTIFICATE_BYTES||ne>e::MAX_ENTRY_BYTES||np>e::MAX_COMMIT_CERTIFICATE_BYTES||frame.len()!=13+nc+ne+np{return Err(bad("historical network frame lengths"));}
                control.install_historical(&frame[13..13+nc],&frame[13+nc..13+nc+ne],&frame[13+nc+ne..]).map(Some)
            },
            ADOPT if frame.len()>=17=>{
                let nc=u32::from_be_bytes(frame[1..5].try_into().unwrap())as usize;
                let no=u32::from_be_bytes(frame[5..9].try_into().unwrap())as usize;
                let ne=u32::from_be_bytes(frame[9..13].try_into().unwrap())as usize;
                let na=u32::from_be_bytes(frame[13..17].try_into().unwrap())as usize;
                if nc>e::MAX_CERTIFICATE_BYTES||no>e::MAX_CERTIFICATE_BYTES||ne>e::MAX_ENTRY_BYTES||na>e::MAX_ANCESTRY_BYTES||frame.len()!=17+nc+no+ne+na{return Err(bad("inherited network frame lengths"));}
                control.adopt_inherited(&frame[17..17+nc],&frame[17+nc..17+nc+no],&frame[17+nc+no..17+nc+no+ne],&frame[17+nc+no+ne..]).map(Some)
            }
            COVERED if frame.len()>=17=>{
                let nc=u32::from_be_bytes(frame[1..5].try_into().unwrap())as usize;
                let ne=u32::from_be_bytes(frame[5..9].try_into().unwrap())as usize;
                let np=u32::from_be_bytes(frame[9..13].try_into().unwrap())as usize;
                let na=u32::from_be_bytes(frame[13..17].try_into().unwrap())as usize;
                if nc>e::MAX_CERTIFICATE_BYTES||ne>e::MAX_ENTRY_BYTES||np>e::MAX_COMMIT_CERTIFICATE_BYTES||na==0||na>e::MAX_ANCESTRY_BYTES||frame.len()!=17+nc+ne+np+na{return Err(bad("covered network frame lengths"));}
                control.install_covered(&frame[17..17+nc],&frame[17+nc..17+nc+ne],&frame[17+nc+ne..17+nc+ne+np],&frame[17+nc+ne+np..]).map(Some)
            }
            HEARTBEAT if frame.len()>=5=>{
                let n=u32::from_be_bytes(frame[1..5].try_into().unwrap())as usize;
                if n>e::MAX_CERTIFICATE_BYTES||frame.len()!=5+n+e::HEARTBEAT_BYTES{return Err(bad("heartbeat network frame lengths"));}
                control.receive_heartbeat(&frame[5..5+n],&frame[5+n..]).map(Some)
            }
            _=>return Err(bad("replicated network command/frame")),
        }
    };
    stream.sock.reset();
    match response{
        Ok(Some(vote))=>reply(&mut stream,OK,&vote)?,
        Ok(None)=>reply(&mut stream,DENIED,&[])?,
        Err(_)=>reply(&mut stream,SERVER_ERROR,&[])?,
    }
    // Exactly one bounded request per connection.
    stream.conn.send_close_notify();let _=stream.flush();Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{consensus_election::{Member,Membership,LogPosition},pq_identity::OwnerSigningKey};
    fn member(i:u8,key:&OwnerSigningKey)->Member{Member{id:[i;16],public_key:key.public_key().unwrap()}}
    fn keys()->(VerifiedMembership,OwnerSigningKey,OwnerSigningKey,OwnerSigningKey){
        let owner=OwnerSigningKey::generate().unwrap();let a=OwnerSigningKey::generate().unwrap();
        let b=OwnerSigningKey::generate().unwrap();let c=OwnerSigningKey::generate().unwrap();
        let artifact=Membership::new([1;32],1,vec![member(1,&a),member(2,&b),member(3,&c)]).unwrap().sign(&owner).unwrap();
        let m=VerifiedMembership::verify(&artifact,&owner.public_key().unwrap(),[1;32],1,hash(&artifact)).unwrap();
        (m,a,b,c)
    }
    fn h(b:&[u8])->String{b.iter().map(|v|format!("{v:02x}")).collect()}
    fn map_bytes(m:&VerifiedMembership,addrs:[SocketAddr;3],ca:&Path)->Vec<u8>{
        let mut s=format!("ATOMDB-ELECTION-ENDPOINTS-V1\t{}\n",h(&m.pin()));
        for i in 1..=3{ s.push_str(&format!("{}\t{}\tlocalhost\t{}\t{}\n",h(&[i as u8;16]),addrs[i-1],ca.display(),h(&[i as u8;64])));}
        s.into_bytes()
    }
    fn private(p:&Path){fs::create_dir(p).unwrap();fs::set_permissions(p,fs::Permissions::from_mode(0o700)).unwrap();}
    #[test]
    fn endpoint_map_requires_exact_independent_pin_and_unique_complete_membership(){
        let(m,_,_,_)=keys();
        let addresses=["127.0.0.1:10001".parse().unwrap(),"127.0.0.1:10002".parse().unwrap(),"127.0.0.1:10003".parse().unwrap()];
        let bytes=map_bytes(&m,addresses,Path::new("/trusted/root.pem"));
        assert!(ElectionPeerMap::verify(m.clone(),&bytes,hash(&bytes)).is_ok());
        assert!(ElectionPeerMap::verify(m.clone(),&bytes,[0;64]).is_err());
        let text=String::from_utf8(bytes.clone()).unwrap();
        for changed in [text.replace("127.0.0.1:10003","127.0.0.1:10002"),text.replace("/trusted/root.pem","relative.pem"),
            text.replace("127.0.0.1:10003","0.0.0.0:10003"),text.replace(&h(&[3;16]),&h(&[4;16])),
            text.replace(&h(&[3;64]),&h(&[2;64])),text.lines().take(3).collect::<Vec<_>>().join("\n")]{
            assert!(ElectionPeerMap::verify(m.clone(),changed.as_bytes(),hash(changed.as_bytes())).is_err());
        }
    }
    #[test]
    fn independent_floor_sink_rejects_durable_fork_or_missing_output(){
        let d=tempfile::tempdir().unwrap();let p=d.path();let(m,a,_,_)=keys();
        let state=p.join("state");let floor=p.join("floor");private(&state);private(&floor);
        let mut n=ElectionNode::create(&state,&[9;32],m.clone(),[1;16],a,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        let initial=n.state().unwrap().checkpoint;
        let mut sink=FloorSink::open(&floor,&n).unwrap();
        assert_eq!(read_floor(&floor_path(&floor,initial.sequence)).unwrap(),initial);
        n.start_election().unwrap();let second=n.state().unwrap().checkpoint;sink.store(second).unwrap();
        assert_eq!(read_floor(&floor_path(&floor,second.sequence)).unwrap(),second);
        // A missing last durable output cannot be silently recreated on
        // the live node; a subsequent explicit restart may reconcile it.
        let lastpath=floor_path(&floor,second.sequence);fs::remove_file(&lastpath).unwrap();assert!(sink.store(second).is_err());
        fs::write(&lastpath,second.to_bytes()).unwrap();fs::set_permissions(&lastpath,fs::Permissions::from_mode(0o600)).unwrap();
        drop(sink);
        // A forked local floor cannot be accepted just because its sequence
        // and membership look right.
        let mut fork=second;fork.tag[0]^=1;fs::write(&lastpath,fork.to_bytes()).unwrap();
        assert!(FloorSink::open(&floor,&n).is_err());
        fs::write(&lastpath,second.to_bytes()).unwrap();assert!(FloorSink::open(&floor,&n).is_ok());
        assert!(FloorSink::open(&state,&n).is_err());
    }
    #[test]
    fn exact_conditional_resolution_never_confuses_position_or_payload(){
        let d=tempfile::tempdir().unwrap();let p=d.path();let(m,a,b,_)=keys();
        let state=p.join("state");let floor=p.join("floor");let peer=p.join("peer");
        private(&state);private(&floor);private(&peer);
        let mut n=ElectionNode::create(&state,&[9;32],m.clone(),[1;16],a,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        let mut b=ElectionNode::create(&peer,&[8;32],m.clone(),[2;16],b,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        n.enable_replicated_log().unwrap();b.enable_replicated_log().unwrap();
        let (req,v)=n.start_election().unwrap();let vote=b.grant(&req).unwrap().unwrap();
        let cert=e::certificate(&m,&req,&[v,vote]).unwrap();
        let payload=b"exact logical body";let (artifact,ack)=n.propose_entry(&cert,payload).unwrap();
        let h=EntryHeader::verify(&m,&cert,&artifact[..e::ENTRY_HEADER_BYTES]).unwrap();
        let other=b.append_entry(&cert,&artifact).unwrap();
        let proof=CommitCertificate::build(&m,&cert,&artifact[..e::ENTRY_HEADER_BYTES],&[ack,other]).unwrap();
        n.commit_entry(&proof).unwrap();
        let sink=FloorSink::open(&floor,&n).unwrap();
        let inner=Inner{node:n,floor:sink,failed:false,native:None,native_failed:false,native_last_verified:0,last_heartbeat:None};
        assert!(ElectionControl::exact_committed(&inner,h.position()).unwrap());
        let mut different=h.position();different.digest[0]^=1;
        assert!(!ElectionControl::exact_committed(&inner,different).unwrap());
        assert_eq!(ElectionControl::conditional_status(&inner,LogPosition::GENESIS,payload).unwrap(),Some(ConditionalWrite::CommittedPendingApply(h.position())));
        assert_eq!(ElectionControl::conditional_status(&inner,LogPosition::GENESIS,b"other body").unwrap(),Some(ConditionalWrite::Conflict));
        assert_eq!(ElectionControl::conditional_status(&inner,different,payload).unwrap(),Some(ConditionalWrite::Conflict));
        assert_eq!(ElectionControl::conditional_status(&inner,h.position(),payload).unwrap(),None);
    }
    #[test]
    fn incoming_higher_term_supersedes_campaign_while_peer_network_waits(){
        use std::{process::Command,sync::mpsc};
        let d=tempfile::tempdir().unwrap();let p=d.path();let(m,a,b,_)=keys();
        let state=p.join("state");let floor=p.join("floor");let state2=p.join("state2");
        private(&state);private(&floor);private(&state2);
        let n=ElectionNode::create(&state,&[9;32],m.clone(),[1;16],a,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        let mut other=ElectionNode::create(&state2,&[8;32],m.clone(),[2;16],b,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        other.start_election().unwrap();let(higher,_)=other.start_election().unwrap();
        let ca=p.join("root.pem");let key=p.join("root.key");let result=Command::new("openssl").args(["req","-x509","-newkey","ML-DSA-65","-nodes","-days","1","-subj","/CN=election test root","-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign,cRLSign","-keyout"]).arg(&key).arg("-out").arg(&ca).output().unwrap();
        assert!(result.status.success(),"{}",String::from_utf8_lossy(&result.stderr));
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
        let other1=TcpListener::bind("127.0.0.1:0").unwrap();let other3=TcpListener::bind("127.0.0.1:0").unwrap();
        let bytes=map_bytes(&m,[other1.local_addr().unwrap(),addr,other3.local_addr().unwrap()],&ca);
        let peers=ElectionPeerMap::verify(m.clone(),&bytes,hash(&bytes)).unwrap();
        let floor=FloorSink::open(&floor,&n).unwrap();let control=Arc::new(ElectionControl{inner:Mutex::new(Inner{node:n,floor,failed:false,native:None,native_failed:false,native_last_verified:0,last_heartbeat:None}),peers,timeout:Duration::from_millis(500),operation:Mutex::new(())});
        let (tx,rx)=mpsc::channel();let (finish,wait)=mpsc::channel();
        let peer=thread::spawn(move||{listener.set_nonblocking(true).unwrap();let started=Instant::now();loop{
            match listener.accept(){Ok((socket,_))=>{tx.send(()).unwrap();let _=wait.recv_timeout(Duration::from_secs(5));drop(socket);break;},
                Err(e) if e.kind()==io::ErrorKind::WouldBlock&&started.elapsed()<Duration::from_secs(5)=>thread::sleep(Duration::from_millis(5)),Err(e)=>panic!("peer accept {e}")}
        }});
        let c=control.clone();let campaign=thread::spawn(move||c.campaign(false).unwrap());
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(control.grant(&higher).unwrap().is_some());assert_eq!(control.state().unwrap().term,2);
        finish.send(()).unwrap();peer.join().unwrap();
        let report=campaign.join().unwrap();assert!(report.superseded&&report.certificate.is_none());
        assert_eq!(control.state().unwrap().voted_for,Some([2;16]));
    }
}
