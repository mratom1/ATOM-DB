//! Authenticated bounded current-term contact evidence. A heartbeat does
//! not constitute a writable leader lease, quorum commit or linearizable read.
use super::*;
const MAGIC:&[u8;8]=b"ATELHBT1";
const HB:usize=8+64+8+16+64+8+32+2*POSITION_BYTES;
pub const HEARTBEAT_BYTES:usize=HB+SIGNATURE_BYTES;
const RECEIPT:&[u8;8]=b"ATELHBR1";
const RB:usize=8+64+16+8+64+2*POSITION_BYTES+CHECKPOINT_BYTES;
pub const HEARTBEAT_RECEIPT_BYTES:usize=RB+SIGNATURE_BYTES;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Heartbeat{pub term:u64,pub leader:NodeId,pub request_digest:[u8;64],pub sequence:u64,pub nonce:[u8;32],pub last:LogPosition,pub committed:LogPosition}
impl Heartbeat{
    fn check(self,r:Request)->Result<Self>{
        validate_log(self.last,self.committed)?;
        if self.term!=r.term||self.leader!=r.candidate||self.request_digest!=r.request_digest()||self.sequence==0||self.nonce==[0;32]||
            self.last.term>self.term||self.last.index<r.last.index||self.last.index==r.last.index&&self.last!=r.last||
            self.committed.index<r.committed.index||self.committed.index==r.committed.index&&self.committed!=r.committed{
            return Err(invalid("heartbeat certificate, sequence or position mismatch"));
        }Ok(self)
    }
    fn body(self,m:&VerifiedMembership)->Vec<u8>{
        let mut b=Vec::with_capacity(HB);b.extend_from_slice(MAGIC);b.extend_from_slice(&m.pin);b.extend_from_slice(&self.term.to_be_bytes());b.extend_from_slice(&self.leader);
        b.extend_from_slice(&self.request_digest);b.extend_from_slice(&self.sequence.to_be_bytes());b.extend_from_slice(&self.nonce);
        b.extend_from_slice(&self.last.bytes());b.extend_from_slice(&self.committed.bytes());b
    }
    pub fn verify(m:&VerifiedMembership,election:&[u8],artifact:&[u8])->Result<Self>{
        if artifact.len()!=HEARTBEAT_BYTES||&artifact[..8]!=MAGIC||artifact[8..72]!=m.pin{return Err(invalid("heartbeat format or membership"));}
        let r=verify_certificate(m,election)?;
        let h=Self{term:u64::from_be_bytes(artifact[72..80].try_into().unwrap()),leader:artifact[80..96].try_into().unwrap(),
            request_digest:artifact[96..160].try_into().unwrap(),sequence:u64::from_be_bytes(artifact[160..168].try_into().unwrap()),
            nonce:artifact[168..200].try_into().unwrap(),last:LogPosition::parse(&artifact[200..280])?,committed:LogPosition::parse(&artifact[280..360])?}.check(r)?;
        pq_identity::verify_election_body(9,m.key(h.leader)?,&artifact[..HB],&artifact[HB..])?;Ok(h)
    }
}
pub(super) fn sign_heartbeat(m:&VerifiedMembership,key:&OwnerSigningKey,s:NodeState,r:Request,sequence:u64)->Result<Vec<u8>>{
    let mut nonce=[0;32];getrandom::getrandom(&mut nonce).map_err(|_|invalid("heartbeat nonce randomness"))?;
    let h=Heartbeat{term:s.term,leader:s.checkpoint.node,request_digest:s.request_digest,sequence,nonce,last:s.last,committed:s.committed}.check(r)?;
    m.node_key(h.leader,key)?;let mut b=h.body(m);let sig=key.sign_election_body(9,&b)?;b.extend_from_slice(&sig);Ok(b)
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct HeartbeatReceipt{pub node:NodeId,pub term:u64,pub heartbeat_digest:[u8;64],pub last:LogPosition,pub committed:LogPosition,pub floor:Checkpoint}
impl HeartbeatReceipt{
    fn check(self,m:&VerifiedMembership,h:Heartbeat,artifact:&[u8])->Result<Self>{
        validate_log(self.last,self.committed)?;
        if self.term!=h.term||self.heartbeat_digest!=digest(artifact)||self.floor.membership!=m.pin||self.floor.node!=self.node||self.last.term>self.term{
            return Err(invalid("heartbeat receipt exact request/term/floor mismatch"));
        }
        m.key(self.node)?;Checkpoint::from_bytes(&self.floor.to_bytes())?;Ok(self)
    }
    fn body(self,m:&VerifiedMembership)->Vec<u8>{
        let mut b=Vec::with_capacity(RB);b.extend_from_slice(RECEIPT);b.extend_from_slice(&m.pin);b.extend_from_slice(&self.node);b.extend_from_slice(&self.term.to_be_bytes());
        b.extend_from_slice(&self.heartbeat_digest);b.extend_from_slice(&self.last.bytes());b.extend_from_slice(&self.committed.bytes());b.extend_from_slice(&self.floor.to_bytes());b
    }
    pub fn verify(m:&VerifiedMembership,election:&[u8],heartbeat:&[u8],artifact:&[u8])->Result<Self>{
        let h=Heartbeat::verify(m,election,heartbeat)?;
        if artifact.len()!=HEARTBEAT_RECEIPT_BYTES||&artifact[..8]!=RECEIPT||artifact[8..72]!=m.pin{return Err(invalid("heartbeat receipt format"));}
        let r=Self{node:artifact[72..88].try_into().unwrap(),term:u64::from_be_bytes(artifact[88..96].try_into().unwrap()),heartbeat_digest:artifact[96..160].try_into().unwrap(),
            last:LogPosition::parse(&artifact[160..240])?,committed:LogPosition::parse(&artifact[240..320])?,floor:Checkpoint::from_bytes(&artifact[320..RB])?}.check(m,h,heartbeat)?;
        pq_identity::verify_election_body(10,m.key(r.node)?,&artifact[..RB],&artifact[RB..])?;Ok(r)
    }
}
pub(super) fn sign_receipt(m:&VerifiedMembership,key:&OwnerSigningKey,s:NodeState,h:Heartbeat,artifact:&[u8])->Result<Vec<u8>>{
    let r=HeartbeatReceipt{node:s.checkpoint.node,term:s.term,heartbeat_digest:digest(artifact),last:s.last,committed:s.committed,floor:s.checkpoint}.check(m,h,artifact)?;
    m.node_key(r.node,key)?;let mut b=r.body(m);let sig=key.sign_election_body(10,&b)?;b.extend_from_slice(&sig);Ok(b)
}
