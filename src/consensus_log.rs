//! Bounded exact-entry and durable append receipt codec. An authenticated
//! majority commit proof is not a writable native DB capability.
use super::*;
use chacha20poly1305::{XChaCha20Poly1305,KeyInit,XNonce,aead::AeadInPlace};
pub const MAX_LOG_PAYLOAD:usize=1024*1024;
const ENTRY_MAGIC:&[u8;8]=b"ATELENT1";
const EB:usize=8+64+8+8+16+POSITION_BYTES+64+4+32+64;
pub const MAX_INHERITED_ENTRIES:usize=64;
pub const MAX_ANCESTRY_BYTES:usize=EB*MAX_INHERITED_ENTRIES;
pub const ENTRY_HEADER_BYTES:usize=EB+SIGNATURE_BYTES;
pub const MAX_ENTRY_BYTES:usize=ENTRY_HEADER_BYTES+MAX_LOG_PAYLOAD;
const ACK_MAGIC:&[u8;8]=b"ATELACK1";
const AB:usize=8+64+8+8+64+16+16+64;
pub const ACK_BYTES:usize=AB+SIGNATURE_BYTES;
const COMMIT_MAGIC:&[u8;8]=b"ATELCOM1";
pub const MAX_COMMIT_CERTIFICATE_BYTES:usize=8+4+2+MAX_CERTIFICATE_BYTES+ENTRY_HEADER_BYTES+ACK_BYTES*MAX_MEMBERS;
fn content_hash(salt:&[u8;32],b:&[u8])->[u8;64]{
    let mut h=Blake2b512::new();h.update(b"ATOMDB-REPLICATED-ENTRY-PAYLOAD-V1\0");h.update(salt);h.update(b);h.finalize().into()
}
fn position_hash(b:&[u8])->[u8;64]{
    let mut h=Blake2b512::new();h.update(b"ATOMDB-REPLICATED-ENTRY-POSITION-V1\0");h.update(b);h.finalize().into()
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct EntryHeader{
    pub membership:[u8;64],pub term:u64,pub index:u64,pub leader:NodeId,pub previous:LogPosition,
    pub election_request_digest:[u8;64],pub payload_len:u32,pub payload_salt:[u8;32],pub payload_digest:[u8;64],
}
impl EntryHeader{
    pub(super) fn body(self)->Vec<u8>{
        let mut b=Vec::with_capacity(EB);b.extend_from_slice(ENTRY_MAGIC);b.extend_from_slice(&self.membership);
        b.extend_from_slice(&self.term.to_be_bytes());b.extend_from_slice(&self.index.to_be_bytes());b.extend_from_slice(&self.leader);
        b.extend_from_slice(&self.previous.bytes());b.extend_from_slice(&self.election_request_digest);b.extend_from_slice(&self.payload_len.to_be_bytes());b.extend_from_slice(&self.payload_salt);b.extend_from_slice(&self.payload_digest);b
    }
    pub fn position(self)->LogPosition{LogPosition{term:self.term,index:self.index,digest:position_hash(&self.body())}}
    fn validate(self,m:&VerifiedMembership,r:Request)->Result<Self>{
        self.previous.validate()?;
        if self.membership!=m.pin||self.term!=r.term||self.leader!=r.candidate||self.election_request_digest!=r.request_digest()||
            self.term==0||self.term<self.previous.term||self.previous.index.checked_add(1)!=Some(self.index)||
            self.previous.index<r.last.index||self.payload_len as usize>MAX_LOG_PAYLOAD||self.payload_salt==[0;32]||self.payload_digest==[0;64]{
            return Err(invalid("replicated entry identity, term, predecessor or payload bound"));
        }
        Ok(self)
    }
    fn decode(b:&[u8])->Result<Self>{
        if b.len()!=EB||&b[..8]!=ENTRY_MAGIC{return Err(invalid("replicated entry header format"));}
        Ok(Self{membership:b[8..72].try_into().unwrap(),term:u64::from_be_bytes(b[72..80].try_into().unwrap()),
            index:u64::from_be_bytes(b[80..88].try_into().unwrap()),leader:b[88..104].try_into().unwrap(),
            previous:LogPosition::parse(&b[104..184])?,election_request_digest:b[184..248].try_into().unwrap(),
            payload_len:u32::from_be_bytes(b[248..252].try_into().unwrap()),payload_salt:b[252..284].try_into().unwrap(),payload_digest:b[284..348].try_into().unwrap()})
    }
    pub fn verify(m:&VerifiedMembership,election:&[u8],signed_header:&[u8])->Result<Self>{
        let r=verify_certificate(m,election)?;
        Self::verify_for(m,r,signed_header)
    }
    fn verify_for(m:&VerifiedMembership,r:Request,signed_header:&[u8])->Result<Self>{
        if signed_header.len()!=ENTRY_HEADER_BYTES{return Err(invalid("replicated signed header size"));}
        let h=Self::decode(&signed_header[..EB])?.validate(m,r)?;
        pq_identity::verify_election_body(4,m.key(h.leader)?,&signed_header[..EB],&signed_header[EB..])?;Ok(h)
    }
}
pub(super) fn sign_entry(m:&VerifiedMembership,r:Request,signer:&OwnerSigningKey,previous:LogPosition,payload:&[u8])->Result<Zeroizing<Vec<u8>>>{
    if payload.len()>MAX_LOG_PAYLOAD{return Err(invalid("replicated payload exceeds bound"));}
    m.verify_payload(payload)?;
    m.node_key(r.candidate,signer)?;
    let mut salt=[0;32];getrandom::getrandom(&mut salt).map_err(|_|invalid("replicated entry salt randomness"))?;
    let h=EntryHeader{membership:m.pin,term:r.term,index:previous.index.checked_add(1).ok_or(invalid("replicated log index overflow"))?,
        leader:r.candidate,previous,election_request_digest:r.request_digest(),payload_len:payload.len()as u32,payload_salt:salt,payload_digest:content_hash(&salt,payload)}.validate(m,r)?;
    let mut artifact=Zeroizing::new(h.body());let sig=signer.sign_election_body(4,&artifact)?;artifact.extend_from_slice(&sig);artifact.extend_from_slice(payload);Ok(artifact)
}
pub(super) fn entry_parts(artifact:&[u8])->Result<(&[u8],&[u8])>{
    if artifact.len()<ENTRY_HEADER_BYTES||artifact.len()>MAX_ENTRY_BYTES{return Err(invalid("replicated entry artifact length"));}
    Ok(artifact.split_at(ENTRY_HEADER_BYTES))
}
pub(super) fn verify_entry(m:&VerifiedMembership,election:&[u8],artifact:&[u8])->Result<(Request,EntryHeader)>{
    let r=verify_certificate(m,election)?;
    let (head,payload)=entry_parts(artifact)?;
    let h=EntryHeader::verify_for(m,r,head)?;
    if h.payload_len as usize!=payload.len()||h.payload_digest!=content_hash(&h.payload_salt,payload){return Err(Error::Corrupt("replicated entry payload length/digest mismatch"));}
    m.verify_payload(payload)?;
    Ok((r,h))
}

/// The current majority election fixes the exact inherited last position.
/// Hash-linked canonical entry bodies prove the original signed entry is an
/// ancestor of that certified position, without re-signing its old identity.
pub(super) fn verify_adoption(m:&VerifiedMembership,current:&[u8],old:&[u8],artifact:&[u8],chain:&[u8])->Result<(Request,Request,EntryHeader)>{
    let current=verify_certificate(m,current)?;
    let (old,h)=verify_entry(m,old,artifact)?;
    if h.index<=current.committed.index||h.index>current.last.index||h.term>=current.term||chain.len()>MAX_ANCESTRY_BYTES||
        (current.last.index-h.index).checked_mul(EB as u64)!=Some(chain.len()as u64){
        return Err(invalid("inherited entry ancestry bounds"));
    }
    let mut prior=h.position();
    for body in chain.chunks_exact(EB){
        let x=EntryHeader::decode(body)?;
        if x.membership!=m.pin||x.previous!=prior||prior.index.checked_add(1)!=Some(x.index)||x.term<prior.term||x.term>=current.term||
            x.payload_len as usize>MAX_LOG_PAYLOAD||x.payload_salt==[0;32]||x.payload_digest==[0;64]||x.election_request_digest==[0;64]{
            return Err(invalid("inherited entry ancestry link"));
        }
        m.key(x.leader)?;prior=x.position();
    }
    if prior!=current.last{return Err(invalid("inherited ancestry does not end at certified last position"));}
    Ok((current,old,h))
}
const ADOPT_MAGIC:&[u8;8]=b"ATELADP1";
const ADB:usize=8+64+16+8+64+POSITION_BYTES+CHECKPOINT_BYTES;
pub const ADOPTION_RECEIPT_BYTES:usize=ADB+SIGNATURE_BYTES;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct AdoptionReceipt{pub node:NodeId,pub term:u64,pub request_digest:[u8;64],pub entry:LogPosition,pub floor:Checkpoint}
impl AdoptionReceipt{
    fn body(self,m:&VerifiedMembership)->Vec<u8>{
        let mut b=Vec::with_capacity(ADB);b.extend_from_slice(ADOPT_MAGIC);b.extend_from_slice(&m.pin);b.extend_from_slice(&self.node);b.extend_from_slice(&self.term.to_be_bytes());
        b.extend_from_slice(&self.request_digest);b.extend_from_slice(&self.entry.bytes());b.extend_from_slice(&self.floor.to_bytes());b
    }
    fn check(self,m:&VerifiedMembership,current:Request,entry:LogPosition)->Result<Self>{
        if self.term!=current.term||self.request_digest!=current.request_digest()||self.entry!=entry||self.floor.membership!=m.pin||self.floor.node!=self.node{
            return Err(invalid("inherited adoption receipt exact term/entry/floor mismatch"));
        }
        m.key(self.node)?;Checkpoint::from_bytes(&self.floor.to_bytes())?;Ok(self)
    }
    pub fn verify(m:&VerifiedMembership,current:&[u8],entry:LogPosition,artifact:&[u8])->Result<Self>{
        if artifact.len()!=ADOPTION_RECEIPT_BYTES||&artifact[..8]!=ADOPT_MAGIC||artifact[8..72]!=m.pin{return Err(invalid("inherited adoption receipt format"));}
        let current=verify_certificate(m,current)?;
        let r=Self{node:artifact[72..88].try_into().unwrap(),term:u64::from_be_bytes(artifact[88..96].try_into().unwrap()),request_digest:artifact[96..160].try_into().unwrap(),
            entry:LogPosition::parse(&artifact[160..240])?,floor:Checkpoint::from_bytes(&artifact[240..ADB])?}.check(m,current,entry)?;
        pq_identity::verify_election_body(7,m.key(r.node)?,&artifact[..ADB],&artifact[ADB..])?;Ok(r)
    }
}
pub(super) fn sign_adoption_receipt(m:&VerifiedMembership,signer:&OwnerSigningKey,state:NodeState,current:Request,entry:LogPosition)->Result<Vec<u8>>{
    if state.term!=current.term||state.last.index<entry.index{return Err(invalid("inherited adoption receipt not current durable state"));}
    let r=AdoptionReceipt{node:state.checkpoint.node,term:current.term,request_digest:current.request_digest(),entry,floor:state.checkpoint}.check(m,current,entry)?;
    m.node_key(r.node,signer)?;let mut b=r.body(m);let sig=signer.sign_election_body(7,&b)?;b.extend_from_slice(&sig);Ok(b)
}

#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct AppendAck{pub voter:NodeId,pub leader:NodeId,pub position:LogPosition,pub election_request_digest:[u8;64]}
impl AppendAck{
    fn new(voter:NodeId,h:EntryHeader)->Self{Self{voter,leader:h.leader,position:h.position(),election_request_digest:h.election_request_digest}}
    fn body(self,m:&VerifiedMembership)->Vec<u8>{
        let mut b=Vec::with_capacity(AB);b.extend_from_slice(ACK_MAGIC);b.extend_from_slice(&m.pin);
        b.extend_from_slice(&self.position.term.to_be_bytes());b.extend_from_slice(&self.position.index.to_be_bytes());b.extend_from_slice(&self.position.digest);
        b.extend_from_slice(&self.leader);b.extend_from_slice(&self.voter);b.extend_from_slice(&self.election_request_digest);b
    }
    pub fn verify(m:&VerifiedMembership,election:&[u8],signed_header:&[u8],artifact:&[u8])->Result<Self>{
        let h=EntryHeader::verify(m,election,signed_header)?;Self::verify_for(m,h,artifact)
    }
    fn verify_for(m:&VerifiedMembership,h:EntryHeader,artifact:&[u8])->Result<Self>{
        if artifact.len()!=ACK_BYTES||&artifact[..8]!=ACK_MAGIC||artifact[8..72]!=m.pin{return Err(invalid("durable append ACK format/identity"));}
        let a=Self{position:LogPosition::parse(&artifact[72..152])?,leader:artifact[152..168].try_into().unwrap(),
            voter:artifact[168..184].try_into().unwrap(),election_request_digest:artifact[184..248].try_into().unwrap()};
        if a!=Self::new(a.voter,h){return Err(invalid("durable append ACK exact entry/election binding"));}
        pq_identity::verify_election_body(5,m.key(a.voter)?,&artifact[..AB],&artifact[AB..])?;Ok(a)
    }
}
/// Only used by the durable local journal AFTER a native append is synced.
pub(super) fn sign_ack(m:&VerifiedMembership,node:NodeId,signer:&OwnerSigningKey,h:EntryHeader)->Result<Vec<u8>>{
    m.node_key(node,signer)?;let mut b=AppendAck::new(node,h).body(m);let sig=signer.sign_election_body(5,&b)?;b.extend_from_slice(&sig);Ok(b)
}
/// Historical proof of a distinct majority of signed durable append ACKs
/// for the exact current-election-term entry. It really certifies log
/// content/position but does not itself apply data or fence writers.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct CommitCertificate{pub entry:EntryHeader,pub ack_count:usize}
impl CommitCertificate{
    pub fn build(m:&VerifiedMembership,election:&[u8],signed_header:&[u8],acks:&[Vec<u8>])->Result<Vec<u8>>{
        let h=EntryHeader::verify(m,election,signed_header)?;
        if acks.len()<m.quorum()||acks.len()>m.members().len(){return Err(invalid("replicated commit missing bounded majority"));}
        let mut unique=BTreeSet::new();let mut sorted=Vec::with_capacity(acks.len());
        for artifact in acks{let a=AppendAck::verify_for(m,h,artifact)?;if !unique.insert(a.voter){return Err(invalid("duplicate durable append ACK"));}sorted.push((a.voter,artifact));}
        if !unique.contains(&h.leader){return Err(invalid("replicated commit missing leader durable ACK"));}
        sorted.sort_unstable_by_key(|a|a.0);
        let mut proof=Vec::with_capacity(14+election.len()+signed_header.len()+acks.len()*ACK_BYTES);
        proof.extend_from_slice(COMMIT_MAGIC);proof.extend_from_slice(&(election.len()as u32).to_be_bytes());proof.extend_from_slice(&(acks.len()as u16).to_be_bytes());
        proof.extend_from_slice(election);proof.extend_from_slice(signed_header);for(_,a)in sorted{proof.extend_from_slice(a);}
        Ok(proof)
    }
    pub fn verify(m:&VerifiedMembership,proof:&[u8])->Result<Self>{
        if proof.len()<14+ENTRY_HEADER_BYTES||proof.len()>MAX_COMMIT_CERTIFICATE_BYTES||&proof[..8]!=COMMIT_MAGIC{return Err(invalid("replicated commit certificate format"));}
        let n=u32::from_be_bytes(proof[8..12].try_into().unwrap())as usize;
        let count=u16::from_be_bytes(proof[12..14].try_into().unwrap())as usize;
        if n>MAX_CERTIFICATE_BYTES||count<m.quorum()||count>m.members().len()||proof.len()!=14+n+ENTRY_HEADER_BYTES+count*ACK_BYTES{
            return Err(invalid("replicated commit certificate length/quorum"));
        }
        let election=&proof[14..14+n];let head=&proof[14+n..14+n+ENTRY_HEADER_BYTES];
        let acks:Vec<Vec<u8>>=proof[14+n+ENTRY_HEADER_BYTES..].chunks_exact(ACK_BYTES).map(|a|a.to_vec()).collect();
        if Self::build(m,election,head,&acks)?!=proof{return Err(invalid("noncanonical replicated commit certificate"));}
        Ok(Self{entry:EntryHeader::verify(m,election,head)?,ack_count:count})
    }
}
/// Prove an earlier exact signed entry is in the prefix committed by a
/// later majority proof (e.g. an inherited-tail current-term barrier).
pub(super) fn verify_covered(m:&VerifiedMembership,election:&[u8],artifact:&[u8],proof:&[u8],chain:&[u8])->Result<(Request,EntryHeader,CommitCertificate)>{
    let (request,h)=verify_entry(m,election,artifact)?;
    let terminal=CommitCertificate::verify(m,proof)?;
    if h.index>terminal.entry.index||h.term>terminal.entry.term||chain.len()>MAX_ANCESTRY_BYTES||
        (terminal.entry.index-h.index).checked_mul(EB as u64)!=Some(chain.len()as u64){
        return Err(invalid("covered historical proof ancestry bound"));
    }
    let mut prior=h.position();
    for body in chain.chunks_exact(EB){
        let x=EntryHeader::decode(body)?;
        if x.membership!=m.pin||x.previous!=prior||prior.index.checked_add(1)!=Some(x.index)||x.term<prior.term||x.term>terminal.entry.term||
            x.payload_len as usize>MAX_LOG_PAYLOAD||x.payload_salt==[0;32]||x.payload_digest==[0;64]||x.election_request_digest==[0;64]{
            return Err(invalid("covered historical ancestry link"));
        }
        m.key(x.leader)?;prior=x.position();
    }
    if prior!=terminal.entry.position(){return Err(invalid("covered ancestry does not reach exact majority-proven terminal entry"));}
    Ok((request,h,terminal))
}
const COVERED_MAGIC:&[u8;8]=b"ATELCVR1";
const CB:usize=8+64+16+POSITION_BYTES*3+64+CHECKPOINT_BYTES;
pub const COVERED_RECEIPT_BYTES:usize=CB+SIGNATURE_BYTES;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct CoveredCommitReceipt{pub node:NodeId,pub entry:LogPosition,pub terminal:LogPosition,pub committed:LogPosition,pub proof_digest:[u8;64],pub floor:Checkpoint}
impl CoveredCommitReceipt{
    fn body(self,m:&VerifiedMembership)->Vec<u8>{
        let mut b=Vec::with_capacity(CB);b.extend_from_slice(COVERED_MAGIC);b.extend_from_slice(&m.pin);b.extend_from_slice(&self.node);
        b.extend_from_slice(&self.entry.bytes());b.extend_from_slice(&self.terminal.bytes());b.extend_from_slice(&self.committed.bytes());b.extend_from_slice(&self.proof_digest);b.extend_from_slice(&self.floor.to_bytes());b
    }
    fn check(self,m:&VerifiedMembership,entry:LogPosition,proof:&[u8])->Result<Self>{
        if self.entry!=entry||self.terminal!=CommitCertificate::verify(m,proof)?.entry.position()||self.proof_digest!=digest(proof)||
            self.floor.membership!=m.pin||self.floor.node!=self.node||self.committed.index<entry.index||self.committed.term<entry.term||
            self.committed.index==entry.index&&self.committed!=entry||entry.index>self.terminal.index||entry.term>self.terminal.term{
            return Err(invalid("covered commit receipt exact entry/terminal/floor mismatch"));
        }
        m.key(self.node)?;entry.validate()?;self.committed.validate()?;Checkpoint::from_bytes(&self.floor.to_bytes())?;Ok(self)
    }
    pub fn verify(m:&VerifiedMembership,entry:LogPosition,proof:&[u8],artifact:&[u8])->Result<Self>{
        if artifact.len()!=COVERED_RECEIPT_BYTES||&artifact[..8]!=COVERED_MAGIC||artifact[8..72]!=m.pin{return Err(invalid("covered commit receipt format"));}
        let r=Self{node:artifact[72..88].try_into().unwrap(),entry:LogPosition::parse(&artifact[88..168])?,terminal:LogPosition::parse(&artifact[168..248])?,
            committed:LogPosition::parse(&artifact[248..328])?,proof_digest:artifact[328..392].try_into().unwrap(),floor:Checkpoint::from_bytes(&artifact[392..CB])?}.check(m,entry,proof)?;
        pq_identity::verify_election_body(8,m.key(r.node)?,&artifact[..CB],&artifact[CB..])?;Ok(r)
    }
}
#[cfg(feature="server-pq")]
pub(super) fn sign_covered_receipt(m:&VerifiedMembership,signer:&OwnerSigningKey,state:NodeState,entry:LogPosition,proof:&[u8])->Result<Vec<u8>>{
    let terminal=CommitCertificate::verify(m,proof)?.entry.position();
    let r=CoveredCommitReceipt{node:state.checkpoint.node,entry,terminal,committed:state.committed,proof_digest:digest(proof),floor:state.checkpoint}.check(m,entry,proof)?;
    m.node_key(r.node,signer)?;let mut b=r.body(m);let sig=signer.sign_election_body(8,&b)?;b.extend_from_slice(&sig);Ok(b)
}

// Independent encryption key derived from the local state MAC secret with
// a dedicated domain and node/member separation. No plaintext entry payload
// is written by the log journal. Nonces are fresh OS randomness.
fn payload_key(key:&[u8;32],m:[u8;64],node:NodeId)->Zeroizing<[u8;32]>{
    let mut msg=b"ATOMDB-REPLICATED-LOG-LOCAL-AEAD-KEY-V1\0".to_vec();msg.extend_from_slice(&m);msg.extend_from_slice(&node);
    Zeroizing::new(hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256,key),&msg).as_ref().try_into().unwrap())
}
pub(super) fn seal_payload(key:&[u8;32],m:[u8;64],node:NodeId,nonce:[u8;24],aad:&[u8],plain:&[u8])->Result<Vec<u8>>{
    let k=payload_key(key,m,node);let cipher=XChaCha20Poly1305::new_from_slice(k.as_ref()).expect("fixed log key");
    let mut buffer=Zeroizing::new(plain.to_vec());cipher.encrypt_in_place(XNonce::from_slice(&nonce),aad,&mut *buffer).map_err(|_|invalid("replicated log encrypt"))?;Ok(buffer.to_vec())
}
pub(super) fn open_payload(key:&[u8;32],m:[u8;64],node:NodeId,nonce:[u8;24],aad:&[u8],encrypted:&[u8])->Result<Zeroizing<Vec<u8>>>{
    if encrypted.len()<16||encrypted.len()>super::log_journal::MAX_LOCAL_LOG_BLOB+16{return Err(Error::Corrupt("replicated ciphertext size"));}
    let k=payload_key(key,m,node);let cipher=XChaCha20Poly1305::new_from_slice(k.as_ref()).expect("fixed log key");
    let mut buffer=Zeroizing::new(encrypted.to_vec());cipher.decrypt_in_place(XNonce::from_slice(&nonce),aad,&mut *buffer).map_err(|_|Error::Corrupt("replicated log payload authentication"))?;Ok(buffer)
}

const RECEIPT_MAGIC:&[u8;8]=b"ATELRCP1";
const RB:usize=8+64+16+POSITION_BYTES*2+64+CHECKPOINT_BYTES;
pub const COMMIT_RECEIPT_BYTES:usize=RB+SIGNATURE_BYTES;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct CommitReceipt{pub node:NodeId,pub entry:LogPosition,pub committed:LogPosition,pub floor:Checkpoint,pub proof_digest:[u8;64]}
impl CommitReceipt{
    fn check(self,m:&VerifiedMembership,proof:&[u8])->Result<Self>{
        let c=CommitCertificate::verify(m,proof)?;
        if self.entry!=c.entry.position()||self.proof_digest!=digest(proof)||self.floor.membership!=m.pin||self.floor.node!=self.node||
            self.committed.index<self.entry.index||self.committed.term<self.entry.term||self.committed.index==self.entry.index&&self.committed!=self.entry{
            return Err(invalid("replicated commit receipt exact proof/floor mismatch"));
        }
        m.key(self.node)?;self.committed.validate()?;Checkpoint::from_bytes(&self.floor.to_bytes())?;Ok(self)
    }
    fn body(self,m:&VerifiedMembership)->Vec<u8>{
        let mut b=Vec::with_capacity(RB);b.extend_from_slice(RECEIPT_MAGIC);b.extend_from_slice(&m.pin);b.extend_from_slice(&self.node);
        b.extend_from_slice(&self.entry.bytes());b.extend_from_slice(&self.committed.bytes());b.extend_from_slice(&self.proof_digest);b.extend_from_slice(&self.floor.to_bytes());b
    }
    pub fn verify(m:&VerifiedMembership,proof:&[u8],artifact:&[u8])->Result<Self>{
        if artifact.len()!=COMMIT_RECEIPT_BYTES||&artifact[..8]!=RECEIPT_MAGIC||artifact[8..72]!=m.pin{return Err(invalid("replicated commit receipt format/membership"));}
        let r=Self{node:artifact[72..88].try_into().unwrap(),entry:LogPosition::parse(&artifact[88..168])?,committed:LogPosition::parse(&artifact[168..248])?,
            proof_digest:artifact[248..312].try_into().unwrap(),floor:Checkpoint::from_bytes(&artifact[312..RB])?}.check(m,proof)?;
        pq_identity::verify_election_body(6,m.key(r.node)?,&artifact[..RB],&artifact[RB..])?;Ok(r)
    }
}
#[cfg(feature="server-pq")]
pub(super) fn sign_commit_receipt(m:&VerifiedMembership,signer:&OwnerSigningKey,state:NodeState,proof:&[u8])->Result<Vec<u8>>{
    let c=CommitCertificate::verify(m,proof)?;
    let r=CommitReceipt{node:state.checkpoint.node,entry:c.entry.position(),committed:state.committed,floor:state.checkpoint,proof_digest:digest(proof)}.check(m,proof)?;
    m.node_key(r.node,signer)?;
    let mut b=r.body(m);let sig=signer.sign_election_body(6,&b)?;b.extend_from_slice(&sig);Ok(b)
}

#[cfg(test)]
mod raw_policy_tests{
    use super::*;
    #[test]
    fn signed_invalid_raw_payload_rejected_by_receiver_and_legacy_membership_pin_differs(){
        let owner=OwnerSigningKey::generate().unwrap();let leader=OwnerSigningKey::generate().unwrap();
        let peer=OwnerSigningKey::generate().unwrap();let third=OwnerSigningKey::generate().unwrap();
        let members=vec![Member{id:[1;16],public_key:leader.public_key().unwrap()},Member{id:[2;16],public_key:peer.public_key().unwrap()},Member{id:[3;16],public_key:third.public_key().unwrap()}];
        let cluster=[0x74;32];let generic=Membership::new(cluster,1,members.clone()).unwrap().sign(&owner).unwrap();
        let raw=Membership::new_raw(cluster,1,members).unwrap().sign(&owner).unwrap();
        assert_eq!(&generic[..8],b"ATELECT1");assert_eq!(&raw[..8],b"ATELECT2");
        let pin=VerifiedMembership::artifact_digest(&raw);
        assert!(VerifiedMembership::verify(&generic,&owner.public_key().unwrap(),cluster,1,pin).is_err());
        let m=VerifiedMembership::verify(&raw,&owner.public_key().unwrap(),cluster,1,pin).unwrap();assert!(m.raw_payloads());
        let d=tempfile::tempdir().unwrap();let a=d.path().join("a");let b=d.path().join("b");
        for path in [&a,&b]{std::fs::create_dir(path).unwrap();std::fs::set_permissions(path,std::fs::Permissions::from_mode(0o700)).unwrap();}
        // Keep the leader signing object separately to deliberately construct a
        // correctly signed but invalid payload, bypassing normal propose.
        let req=Request{membership:m.pin,term:1,candidate:[1;16],last:LogPosition::GENESIS,committed:LogPosition::GENESIS};
        let req_bytes=req.sign(&m,&leader).unwrap();
        let mut follower=ElectionNode::create(&b,&[0x43;32],m.clone(),[2;16],peer,LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
        follower.enable_replicated_log().unwrap();
        let vote=follower.grant(&req_bytes).unwrap().unwrap();
        let self_vote=Vote{term:1,candidate:[1;16],voter:[1;16],request_digest:req.request_digest()}.sign(&m,&leader).unwrap();
        let cert=certificate(&m,&req_bytes,&[self_vote,vote]).unwrap();
        let payload=b"not canonical raw operations";let salt=[7;32];
        let h=EntryHeader{membership:m.pin,term:1,index:1,leader:[1;16],previous:LogPosition::GENESIS,election_request_digest:req.request_digest(),payload_len:payload.len()as u32,payload_salt:salt,payload_digest:content_hash(&salt,payload)};
        let mut signed=h.body();signed.extend_from_slice(&leader.sign_election_body(4,&signed).unwrap());signed.extend_from_slice(payload);
        assert!(EntryHeader::verify(&m,&cert,&signed[..ENTRY_HEADER_BYTES]).is_ok());
        let before=follower.state().unwrap();assert!(follower.append_entry(&cert,&signed).is_err());assert_eq!(follower.state().unwrap(),before);
        assert!(follower.committed_payload(1).is_err());
    }
}
