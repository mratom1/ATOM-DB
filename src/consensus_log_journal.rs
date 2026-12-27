//! Versioned extension to the same authenticated election-state journal.
//! No split-file publication: accepted ciphertext and exact metadata share
//! one immutable no-clobber state record; commit proof likewise.
use super::*;
use std::collections::BTreeMap;

pub(super) const MAGIC:&[u8;8]=b"ATELLOG2";
const ENABLE:u8=1;
const ELECTION:u8=2;
const APPEND:u8=3;
const COMMIT:u8=4;
const HISTORICAL:u8=5;
const ADOPT:u8=6;
const COVERED:u8=7;
pub(super) const MAX_HISTORICAL_BLOB:usize=12+MAX_CERTIFICATE_BYTES+MAX_ENTRY_BYTES+MAX_COMMIT_CERTIFICATE_BYTES;
pub(super) const MAX_ADOPTION_BLOB:usize=16+2*MAX_CERTIFICATE_BYTES+MAX_ENTRY_BYTES+MAX_ANCESTRY_BYTES;
pub(super) const MAX_COVERED_BLOB:usize=16+MAX_CERTIFICATE_BYTES+MAX_ENTRY_BYTES+MAX_COMMIT_CERTIFICATE_BYTES+MAX_ANCESTRY_BYTES;
pub(super) const MAX_LOCAL_LOG_BLOB:usize=if MAX_ADOPTION_BLOB>MAX_COVERED_BLOB{MAX_ADOPTION_BLOB}else{MAX_COVERED_BLOB};
pub(super) const MAX_LOG_RECORD_BYTES:usize=RECORD_BODY+1+4+24+MAX_LOCAL_LOG_BLOB+16+32;

#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub(super) struct Stored{pub sequence:u64,pub tag:[u8;32],pub header:EntryHeader}
#[derive(Clone,Debug,Default,Eq,PartialEq)]
pub(super) struct Journal{pub entries:BTreeMap<u64,Stored>,pub proofs:BTreeMap<u64,Stored>}
impl Journal{
    fn position(&self,index:u64)->Option<LogPosition>{
        if index==0{Some(LogPosition::GENESIS)}else{self.entries.get(&index).map(|e|e.header.position())}
    }
    pub(super) fn check_election_prefix(&self,r:Request,h:EntryHeader)->Result<()>{
        if self.position(r.last.index)!=Some(r.last)||self.position(r.committed.index)!=Some(r.committed)||
            self.position(h.previous.index)!=Some(h.previous){
            return Err(invalid("replicated log election/entry prefix missing or conflicting"));
        }
        Ok(())
    }
    pub(super) fn matches(&self,h:EntryHeader)->bool{self.entries.get(&h.index).is_some_and(|e|e.header==h)}
    pub(super) fn stored(&self,index:u64)->Result<Stored>{self.entries.get(&index).copied().ok_or(Error::NotFound)}
}
pub(super) enum Event{
    Enable,
    Election,
    Append{request:Request,header:EntryHeader,election:Vec<u8>,artifact:Zeroizing<Vec<u8>>},
    Commit{certificate:CommitCertificate,artifact:Zeroizing<Vec<u8>>},
    Historical{request:Request,header:EntryHeader,election:Vec<u8>,artifact:Zeroizing<Vec<u8>>,proof:Zeroizing<Vec<u8>>},
    Adopt{current:Request,request:Request,header:EntryHeader,election:Vec<u8>,artifact:Zeroizing<Vec<u8>>},
    Covered{request:Request,header:EntryHeader,election:Vec<u8>,artifact:Zeroizing<Vec<u8>>,terminal:CommitCertificate,proof:Zeroizing<Vec<u8>>,chain:Zeroizing<Vec<u8>>},
}
fn auth(mut b:Vec<u8>,key:&[u8;32])->Vec<u8>{
    let tag=hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256,key),&b);b.extend_from_slice(tag.as_ref());b
}
fn prefix(s:NodeState,previous:[u8;32],kind:u8)->Vec<u8>{
    let mut b=state_body(s,previous);b[..8].copy_from_slice(MAGIC);b.push(kind);b
}
pub(super) fn enable_record(s:NodeState,previous:[u8;32],key:&[u8;32])->Vec<u8>{auth(prefix(s,previous,ENABLE),key)}
pub(super) fn election_record(s:NodeState,previous:[u8;32],key:&[u8;32])->Vec<u8>{auth(prefix(s,previous,ELECTION),key)}
pub(super) fn append_record(s:NodeState,previous:[u8;32],key:&[u8;32],election:&[u8],artifact:&[u8])->Result<Vec<u8>>{
    if election.len()>MAX_CERTIFICATE_BYTES||artifact.len()>MAX_ENTRY_BYTES{return Err(invalid("replicated append record length"));}
    let mut b=prefix(s,previous,APPEND);let mut nonce=[0;24];
    getrandom::getrandom(&mut nonce).map_err(|_|invalid("replicated log nonce randomness"))?;
    b.extend_from_slice(&(election.len()as u32).to_be_bytes());b.extend_from_slice(&((artifact.len()+16)as u32).to_be_bytes());
    b.extend_from_slice(&nonce);b.extend_from_slice(election);
    let encrypted=seal_payload(key,s.checkpoint.membership,s.checkpoint.node,nonce,&b,artifact)?;
    b.extend_from_slice(&encrypted);Ok(auth(b,key))
}
pub(super) fn commit_record(s:NodeState,previous:[u8;32],key:&[u8;32],proof:&[u8])->Result<Vec<u8>>{
    if proof.len()>MAX_COMMIT_CERTIFICATE_BYTES{return Err(invalid("replicated commit proof bound"));}
    // Keep signed entry headers (including secret random payload salts)
    // and ACK proof out of plaintext persistent records as well.
    let mut b=prefix(s,previous,COMMIT);let mut nonce=[0;24];
    getrandom::getrandom(&mut nonce).map_err(|_|invalid("replicated commit nonce randomness"))?;
    b.extend_from_slice(&((proof.len()+16)as u32).to_be_bytes());b.extend_from_slice(&nonce);
    let encrypted=seal_payload(key,s.checkpoint.membership,s.checkpoint.node,nonce,&b,proof)?;
    b.extend_from_slice(&encrypted);Ok(auth(b,key))
}
pub(super) fn historical_record(s:NodeState,previous:[u8;32],key:&[u8;32],election:&[u8],artifact:&[u8],proof:&[u8])->Result<Vec<u8>>{
    if election.len()>MAX_CERTIFICATE_BYTES||artifact.len()>MAX_ENTRY_BYTES||proof.len()>MAX_COMMIT_CERTIFICATE_BYTES{return Err(invalid("historical committed artifact bound"));}
    let mut payload=Zeroizing::new(Vec::with_capacity(12+election.len()+artifact.len()+proof.len()));
    for size in [election.len(),artifact.len(),proof.len()]{payload.extend_from_slice(&(size as u32).to_be_bytes());}
    payload.extend_from_slice(election);payload.extend_from_slice(artifact);payload.extend_from_slice(proof);
    let mut b=prefix(s,previous,HISTORICAL);let mut nonce=[0;24];
    getrandom::getrandom(&mut nonce).map_err(|_|invalid("historical log nonce randomness"))?;
    b.extend_from_slice(&((payload.len()+16)as u32).to_be_bytes());b.extend_from_slice(&nonce);
    let encrypted=seal_payload(key,s.checkpoint.membership,s.checkpoint.node,nonce,&b,&payload)?;
    b.extend_from_slice(&encrypted);Ok(auth(b,key))
}
pub(super) fn adopt_record(s:NodeState,previous:[u8;32],key:&[u8;32],current:&[u8],old:&[u8],artifact:&[u8],chain:&[u8])->Result<Vec<u8>>{
    if current.len()>MAX_CERTIFICATE_BYTES||old.len()>MAX_CERTIFICATE_BYTES||artifact.len()>MAX_ENTRY_BYTES||chain.len()>MAX_ANCESTRY_BYTES{return Err(invalid("inherited adoption record bounds"));}
    let mut payload=Zeroizing::new(Vec::with_capacity(16+current.len()+old.len()+artifact.len()+chain.len()));
    for size in [current.len(),old.len(),artifact.len(),chain.len()]{payload.extend_from_slice(&(size as u32).to_be_bytes());}
    payload.extend_from_slice(current);payload.extend_from_slice(old);payload.extend_from_slice(artifact);payload.extend_from_slice(chain);
    let mut b=prefix(s,previous,ADOPT);let mut nonce=[0;24];
    getrandom::getrandom(&mut nonce).map_err(|_|invalid("inherited log nonce randomness"))?;
    b.extend_from_slice(&((payload.len()+16)as u32).to_be_bytes());b.extend_from_slice(&nonce);
    let encrypted=seal_payload(key,s.checkpoint.membership,s.checkpoint.node,nonce,&b,&payload)?;
    b.extend_from_slice(&encrypted);Ok(auth(b,key))
}
pub(super) fn covered_record(s:NodeState,previous:[u8;32],key:&[u8;32],election:&[u8],artifact:&[u8],proof:&[u8],chain:&[u8])->Result<Vec<u8>>{
    if election.len()>MAX_CERTIFICATE_BYTES||artifact.len()>MAX_ENTRY_BYTES||proof.len()>MAX_COMMIT_CERTIFICATE_BYTES||chain.len()>MAX_ANCESTRY_BYTES{return Err(invalid("covered committed artifact bound"));}
    let mut payload=Zeroizing::new(Vec::with_capacity(16+election.len()+artifact.len()+proof.len()+chain.len()));
    for size in [election.len(),artifact.len(),proof.len(),chain.len()]{payload.extend_from_slice(&(size as u32).to_be_bytes());}
    payload.extend_from_slice(election);payload.extend_from_slice(artifact);payload.extend_from_slice(proof);payload.extend_from_slice(chain);
    let mut b=prefix(s,previous,COVERED);let mut nonce=[0;24];getrandom::getrandom(&mut nonce).map_err(|_|invalid("covered log nonce randomness"))?;
    b.extend_from_slice(&((payload.len()+16)as u32).to_be_bytes());b.extend_from_slice(&nonce);
    let encrypted=seal_payload(key,s.checkpoint.membership,s.checkpoint.node,nonce,&b,&payload)?;b.extend_from_slice(&encrypted);Ok(auth(b,key))
}
/// HMAC and state identity have already been verified by decode. Append
/// ciphertext is decrypted only into bounded zeroizing memory; exact entry
/// signature, election certificate and payload digest verified on every scan.
pub(super) fn decode_event(b:&[u8],key:&[u8;32],m:&VerifiedMembership,node:NodeId)->Result<Event>{
    if b.len()<RECORD_BODY+1+32||b.len()>MAX_LOG_RECORD_BYTES||&b[..8]!=MAGIC{return Err(Error::Corrupt("replicated state record format"));}
    let end=b.len()-32;let ext=&b[RECORD_BODY+1..end];
    match b[RECORD_BODY]{
        ENABLE if ext.is_empty()=>Ok(Event::Enable),
        ELECTION if ext.is_empty()=>Ok(Event::Election),
        APPEND=>{
            if ext.len()<32{return Err(Error::Corrupt("replicated append record short"));}
            let nc=u32::from_be_bytes(ext[..4].try_into().unwrap())as usize;
            let ne=u32::from_be_bytes(ext[4..8].try_into().unwrap())as usize;
            if nc>MAX_CERTIFICATE_BYTES||!(16..=MAX_ENTRY_BYTES+16).contains(&ne)||ext.len()!=32+nc+ne{return Err(Error::Corrupt("replicated append record lengths"));}
            let nonce=ext[8..32].try_into().unwrap();
            let cert=&ext[32..32+nc];let aad=&b[..RECORD_BODY+1+32+nc];
            let artifact=open_payload(key,m.pin,node,nonce,aad,&ext[32+nc..])?;
            let (request,header)=verify_entry(m,cert,&artifact)?;
            Ok(Event::Append{request,header,election:cert.to_vec(),artifact})
        }
        COMMIT=>{
            if ext.len()<28{return Err(Error::Corrupt("replicated commit record short"));}
            let n=u32::from_be_bytes(ext[..4].try_into().unwrap())as usize;
            if !(16..=MAX_COMMIT_CERTIFICATE_BYTES+16).contains(&n)||ext.len()!=28+n{return Err(Error::Corrupt("replicated commit record length"));}
            let nonce=ext[4..28].try_into().unwrap();
            let proof=open_payload(key,m.pin,node,nonce,&b[..RECORD_BODY+1+28],&ext[28..])?;
            Ok(Event::Commit{certificate:CommitCertificate::verify(m,&proof)?,artifact:proof})
        }
        HISTORICAL=>{
            if ext.len()<28{return Err(Error::Corrupt("historical commit record short"));}
            let n=u32::from_be_bytes(ext[..4].try_into().unwrap())as usize;
            if !(16..=MAX_HISTORICAL_BLOB+16).contains(&n)||ext.len()!=28+n{return Err(Error::Corrupt("historical commit record length"));}
            let nonce=ext[4..28].try_into().unwrap();
            let payload=open_payload(key,m.pin,node,nonce,&b[..RECORD_BODY+1+28],&ext[28..])?;
            if payload.len()<12{return Err(Error::Corrupt("historical bundle lengths"));}
            let nc=u32::from_be_bytes(payload[0..4].try_into().unwrap())as usize;
            let ne=u32::from_be_bytes(payload[4..8].try_into().unwrap())as usize;
            let np=u32::from_be_bytes(payload[8..12].try_into().unwrap())as usize;
            if nc>MAX_CERTIFICATE_BYTES||ne>MAX_ENTRY_BYTES||np>MAX_COMMIT_CERTIFICATE_BYTES||payload.len()!=12+nc+ne+np{return Err(Error::Corrupt("historical bundle bounds"));}
            let election=payload[12..12+nc].to_vec();let artifact=Zeroizing::new(payload[12+nc..12+nc+ne].to_vec());let proof=Zeroizing::new(payload[12+nc+ne..].to_vec());
            let (request,header)=verify_entry(m,&election,&artifact)?;
            if CommitCertificate::verify(m,&proof)?.entry!=header{return Err(Error::Corrupt("historical proof differs from exact entry"));}
            Ok(Event::Historical{request,header,election,artifact,proof})
        }
        ADOPT=>{
            if ext.len()<28{return Err(Error::Corrupt("inherited adoption record short"));}
            let n=u32::from_be_bytes(ext[..4].try_into().unwrap())as usize;
            if !(16..=MAX_ADOPTION_BLOB+16).contains(&n)||ext.len()!=28+n{return Err(Error::Corrupt("inherited adoption record length"));}
            let nonce=ext[4..28].try_into().unwrap();
            let payload=open_payload(key,m.pin,node,nonce,&b[..RECORD_BODY+1+28],&ext[28..])?;
            if payload.len()<16{return Err(Error::Corrupt("inherited adoption lengths"));}
            let nc=u32::from_be_bytes(payload[0..4].try_into().unwrap())as usize;
            let no=u32::from_be_bytes(payload[4..8].try_into().unwrap())as usize;
            let ne=u32::from_be_bytes(payload[8..12].try_into().unwrap())as usize;
            let na=u32::from_be_bytes(payload[12..16].try_into().unwrap())as usize;
            if nc>MAX_CERTIFICATE_BYTES||no>MAX_CERTIFICATE_BYTES||ne>MAX_ENTRY_BYTES||na>MAX_ANCESTRY_BYTES||payload.len()!=16+nc+no+ne+na{return Err(Error::Corrupt("inherited adoption bounds"));}
            let current=&payload[16..16+nc];let election=payload[16+nc..16+nc+no].to_vec();
            let artifact=Zeroizing::new(payload[16+nc+no..16+nc+no+ne].to_vec());let chain=&payload[16+nc+no+ne..];
            let (current,request,header)=verify_adoption(m,current,&election,&artifact,chain)?;
            Ok(Event::Adopt{current,request,header,election,artifact})
        }
        COVERED=>{
            if ext.len()<28{return Err(Error::Corrupt("covered commit record short"));}
            let n=u32::from_be_bytes(ext[..4].try_into().unwrap())as usize;
            if !(16..=MAX_COVERED_BLOB+16).contains(&n)||ext.len()!=28+n{return Err(Error::Corrupt("covered commit record length"));}
            let nonce=ext[4..28].try_into().unwrap();
            let payload=open_payload(key,m.pin,node,nonce,&b[..RECORD_BODY+1+28],&ext[28..])?;
            if payload.len()<16{return Err(Error::Corrupt("covered bundle lengths"));}
            let nc=u32::from_be_bytes(payload[0..4].try_into().unwrap())as usize;
            let ne=u32::from_be_bytes(payload[4..8].try_into().unwrap())as usize;
            let np=u32::from_be_bytes(payload[8..12].try_into().unwrap())as usize;
            let na=u32::from_be_bytes(payload[12..16].try_into().unwrap())as usize;
            if nc>MAX_CERTIFICATE_BYTES||ne>MAX_ENTRY_BYTES||np>MAX_COMMIT_CERTIFICATE_BYTES||na==0||na>MAX_ANCESTRY_BYTES||payload.len()!=16+nc+ne+np+na{return Err(Error::Corrupt("covered bundle bounds"));}
            let election=payload[16..16+nc].to_vec();let artifact=Zeroizing::new(payload[16+nc..16+nc+ne].to_vec());
            let proof=Zeroizing::new(payload[16+nc+ne..16+nc+ne+np].to_vec());let chain=Zeroizing::new(payload[16+nc+ne+np..].to_vec());
            let (request,header,terminal)=verify_covered(m,&election,&artifact,&proof,&chain)?;
            Ok(Event::Covered{request,header,election,artifact,terminal,proof,chain})
        }
        _=>Err(Error::Corrupt("replicated unknown/noncanonical journal event")),
    }
}
fn same_vote(a:NodeState,b:NodeState)->bool{a.term==b.term&&a.voted_for==b.voted_for&&a.request_digest==b.request_digest}
fn same_log(a:NodeState,b:NodeState)->bool{a.last==b.last&&a.committed==b.committed}
fn election_transition(old:NodeState,new:NodeState)->Result<()>{
    if !same_log(old,new)||new.term<old.term||
        (new.term==old.term&&(old.voted_for.is_some()||new.voted_for.is_none())){
        return Err(Error::Corrupt("election state chain or same-term vote conflict"));
    }
    Ok(())
}
pub(super) fn apply(log:&mut Option<Journal>,old:NodeState,next:NodeState,event:Option<&Event>)->Result<()>{
    match event{
        None=>{
            if log.is_some(){return Err(Error::Corrupt("legacy election record after replicated log activation"));}
            election_transition(old,next)
        }
        Some(Event::Enable)=>{
            if log.is_some()||old.last!=LogPosition::GENESIS||old.committed!=LogPosition::GENESIS||!same_log(old,next)||!same_vote(old,next){
                return Err(Error::Corrupt("replicated log activation requires exact empty genesis"));
            }
            *log=Some(Journal::default());Ok(())
        }
        Some(Event::Election)=>{
            if log.is_none(){return Err(Error::Corrupt("replicated log not activated"));}
            election_transition(old,next)
        }
        Some(Event::Append{request,header,..})=>{
            let l=log.as_mut().ok_or(Error::Corrupt("replicated log not activated"))?;
            l.check_election_prefix(*request,*header)?;
            if header.previous!=old.last||next.last!=header.position()||next.committed!=old.committed||
                next.term!=header.term||header.term<old.term||
                (header.term==old.term&&!same_vote(old,next))||
                (header.term>old.term&&(next.voted_for.is_some()||next.request_digest!=[0;64]))||
                l.entries.contains_key(&header.index){
                return Err(Error::Corrupt("replicated append state/term/exact predecessor mismatch"));
            }
            l.entries.insert(header.index,Stored{sequence:next.checkpoint.sequence,tag:next.checkpoint.tag,header:*header});Ok(())
        }
        Some(Event::Commit{certificate:proof,..})=>{
            let l=log.as_mut().ok_or(Error::Corrupt("replicated log not activated"))?;
            if !l.matches(proof.entry)||!same_vote(old,next)||next.last!=old.last||next.committed!=proof.entry.position()||
                proof.entry.term!=old.term||next.committed.index<=old.committed.index||next.committed.index>old.last.index{
                return Err(Error::Corrupt("replicated commit proof/state/term mismatch"));
            }
            l.proofs.insert(proof.entry.index,Stored{sequence:next.checkpoint.sequence,tag:next.checkpoint.tag,header:proof.entry});Ok(())
        }
        Some(Event::Historical{request,header,..})=>{
            let l=log.as_mut().ok_or(Error::Corrupt("replicated log not activated"))?;
            l.check_election_prefix(*request,*header)?;
            let existing=l.entries.get(&header.index).copied();
            let replace=existing.is_some_and(|e|e.header!=*header);
            let expected_last=if existing.is_some()&&!replace{old.last}else{header.position()};
            if header.previous!=old.committed||old.committed.index.checked_add(1)!=Some(header.index)||next.committed!=header.position()||
                next.last!=expected_last||header.term>old.term&&next.term!=header.term||
                header.term<=old.term&&!same_vote(old,next)||header.term>old.term&&(next.voted_for.is_some()||next.request_digest!=[0;64])||
                replace&&(header.term<=old.last.term||l.proofs.range(header.index..).next().is_some())||
                existing.is_none()&&old.last!=old.committed{
                return Err(Error::Corrupt("historical commit exact contiguous prefix or conflicting tail"));
            }
            let stored=Stored{sequence:next.checkpoint.sequence,tag:next.checkpoint.tag,header:*header};
            // Logical suffix replacement only. The authenticated original
            // state records, including its old floor, remain immutable.
            if replace{l.entries.split_off(&header.index);}
            if existing.is_none()||replace{l.entries.insert(header.index,stored);}
            l.proofs.insert(header.index,stored);Ok(())
        }
        Some(Event::Adopt{current,request,header,..})=>{
            let l=log.as_mut().ok_or(Error::Corrupt("replicated log not activated"))?;
            l.check_election_prefix(*request,*header)?;
            let existing=l.entries.get(&header.index).copied();
            if current.committed!=old.committed||header.index<=old.committed.index||header.previous.index<old.committed.index||
                next.committed!=old.committed||next.last!=header.position()||current.term<old.term||next.term!=current.term||
                current.term==old.term&&!same_vote(old,next)||current.term>old.term&&(next.voted_for.is_some()||next.request_digest!=[0;64])||
                existing.is_some_and(|e|e.header==*header||e.header.term==header.term)||
                existing.is_some()&&(current.term<=old.last.term||l.proofs.range(header.index..).next().is_some())||
                existing.is_none()&&header.previous!=old.last{
                return Err(Error::Corrupt("inherited adoption exact prefix/term/conflicting suffix"));
            }
            if existing.is_some(){let _=l.entries.split_off(&header.index);}
            l.entries.insert(header.index,Stored{sequence:next.checkpoint.sequence,tag:next.checkpoint.tag,header:*header});Ok(())
        }
        Some(Event::Covered{request,header,terminal,..})=>{
            let l=log.as_mut().ok_or(Error::Corrupt("replicated log not activated"))?;
            l.check_election_prefix(*request,*header)?;
            let existing=l.entries.get(&header.index).copied();let replace=existing.is_some_and(|e|e.header!=*header);
            let expected_last=if existing.is_some()&&!replace{old.last}else{header.position()};let term=terminal.entry.term;
            if header.previous!=old.committed||old.committed.index.checked_add(1)!=Some(header.index)||next.committed!=header.position()||
                next.last!=expected_last||term>old.term&&next.term!=term||term<=old.term&&!same_vote(old,next)||
                term>old.term&&(next.voted_for.is_some()||next.request_digest!=[0;64])||
                replace&&(term<=old.last.term||existing.is_some_and(|e|e.header.term==header.term)||l.proofs.range(header.index..).next().is_some())||
                existing.is_none()&&old.last!=old.committed{
                return Err(Error::Corrupt("covered historical exact successor/term/conflicting suffix"));
            }
            let stored=Stored{sequence:next.checkpoint.sequence,tag:next.checkpoint.tag,header:*header};
            if replace{let _=l.entries.split_off(&header.index);}
            if existing.is_none()||replace{l.entries.insert(header.index,stored);}
            l.proofs.insert(header.index,stored);Ok(())
        }
    }
}
