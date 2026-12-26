//! Automatic strict-PQ follower of independently authorized, immutable target
//! checkpoints. This is asynchronous replica advancement, not consensus,
//! automatic promotion, or an independent signing authority implementation.
use super::*;
use crate::{pitr::{self,PitrCheckpoint,ReplicaBundleReport,MAX_BUNDLE_BYTES,MAX_BUNDLE_SEGMENTS},
    pq_identity::{self,OwnerSigningKey,PUBLIC_KEY_BYTES,REPLICA_TARGET_BYTES}};
use std::{path::PathBuf,os::unix::fs::{MetadataExt,PermissionsExt}};

const MANIFEST_LIMIT:usize=1024;
const STAGE_PREFIX:&str=".atom-replica-pin-stage-";

fn private_directory(path:&Path)->Result<PathBuf>{
    let m=fs::symlink_metadata(path)?;
    if !m.is_dir()||m.file_type().is_symlink()||m.permissions().mode()&0o077!=0{
        return Err(Error::Invalid("replica checkpoint directory must be private real directory"));
    }
    let resolved=fs::canonicalize(path)?;
    let check=fs::symlink_metadata(&resolved)?;
    if !check.is_dir()||check.permissions().mode()&0o077!=0||(m.dev(),m.ino())!=(check.dev(),check.ino()){
        return Err(Error::Invalid("replica directory changed during open"));
    }
    Ok(resolved)
}
fn publication_pending()->Error{
    io::Error::new(io::ErrorKind::WouldBlock,"replica checkpoint publication staging present").into()
}
fn file_name(g:u64)->String{format!("generation-{g:020}.pin")}
fn private_manifest(path:&Path)->Result<File>{
    let before=fs::symlink_metadata(path)?;
    if !before.is_file()||before.file_type().is_symlink()||before.permissions().mode()&0o077!=0{
        return Err(Error::Invalid("replica manifest must be a private regular single-link file"));
    }
    // Some Unix no-clobber implementations use link/unlink. A brief
    // two-link final file is not yet eligible for reading; bounded retry
    // also fails closed on a permanent hard link.
    if before.nlink()==2{return Err(publication_pending());}
    if before.nlink()!=1{return Err(Error::Invalid("replica manifest must be a private regular single-link file"));}
    let file=File::open(path)?;let opened=file.metadata()?;
    if !opened.is_file()||opened.permissions().mode()&0o077!=0||
        (before.dev(),before.ino())!=(opened.dev(),opened.ino()){
        return Err(Error::Invalid("replica manifest replaced during open"));
    }
    if opened.nlink()==2{return Err(publication_pending());}
    if opened.nlink()!=1{return Err(Error::Invalid("replica manifest replaced during open"));}
    Ok(file)
}
/// Publish a signed checkpoint chosen on the separately trusted authority
/// device. The caller obtains the exact native checkpoint via its trusted
/// operator channel; this signer does not itself discover primary state.
pub fn publish_replica_target(dir:impl AsRef<Path>,signer:&OwnerSigningKey,policy:[u8;16],target:PitrCheckpoint)->Result<PathBuf>{
    let dir=private_directory(dir.as_ref())?;
    for (i,entry) in fs::read_dir(&dir)?.enumerate(){
        entry?;
        if i>=MANIFEST_LIMIT-1{return Err(Error::Invalid("replica manifest directory count limit"));}
    }
    let artifact=signer.sign_replica_target(policy,target)?;
    let path=dir.join(file_name(target.generation));
    let mut temp=tempfile::Builder::new().prefix(STAGE_PREFIX).tempfile_in(&dir)?;
    temp.write_all(&artifact)?;temp.as_file().sync_all()?;
    temp.persist_noclobber(&path).map_err(|e|Error::Io(e.error))?;
    File::open(&dir)?.sync_all()?;Ok(path)
}

#[derive(Clone)]
pub struct ReplicaFollowPolicy{
    id:[u8;16], authority:[u8;PUBLIC_KEY_BYTES], floor:PitrCheckpoint,
}
impl ReplicaFollowPolicy{
    pub fn new(id:[u8;16],authority:&[u8],floor:PitrCheckpoint)->Result<Self>{
        if id==[0;16]||authority.len()!=PUBLIC_KEY_BYTES||authority.iter().all(|b|*b==0){
            return Err(Error::Invalid("replica checkpoint authority or policy identity"));
        }
        PitrCheckpoint::from_bytes(&floor.to_bytes())?;
        Ok(Self{id,authority:authority.try_into().unwrap(),floor})
    }
    pub fn floor(&self)->PitrCheckpoint{self.floor}
    fn manifests(&self,dir:&Path)->Result<Vec<PitrCheckpoint>>{
        let dir=private_directory(dir)?;
        let mut targets=Vec::new();let mut staging=false;
        for (i,entry) in fs::read_dir(dir)?.enumerate(){
            if i>=MANIFEST_LIMIT{return Err(Error::Invalid("replica manifest directory count limit"));}
            let entry=entry?;let name=entry.file_name();
            let name=name.to_str().ok_or(Error::Invalid("invalid replica manifest name"))?;
            if name.starts_with(STAGE_PREFIX){
                // An authority may be writing a private atomic temp file.
                // Count it but do not read or trust uncommitted staging.
                let m=match fs::symlink_metadata(entry.path()){
                    Ok(m)=>m,Err(e) if e.kind()==io::ErrorKind::NotFound=>continue,Err(e)=>return Err(e.into()),
                };
                if !m.is_file()||m.file_type().is_symlink()||m.permissions().mode()&0o077!=0{
                    return Err(Error::Invalid("invalid replica manifest staging file"));
                }
                staging=true;continue;
            }
            let digits=name.strip_prefix("generation-").and_then(|n|n.strip_suffix(".pin"))
                .filter(|n|n.len()==20&&n.bytes().all(|b|b.is_ascii_digit()))
                .ok_or(Error::Invalid("replica manifest filename format"))?;
            let generation=digits.parse::<u64>().map_err(|_|Error::Invalid("replica manifest filename generation"))?;
            if file_name(generation)!=name{return Err(Error::Invalid("replica manifest filename not canonical"));}
            let mut file=private_manifest(&entry.path())?;
            let mut artifact=[0u8;REPLICA_TARGET_BYTES];file.read_exact(&mut artifact)?;
            if file.read(&mut [0])?!=0{return Err(Error::Invalid("replica manifest trailing data"));}
            let cp=pq_identity::verify_replica_target(&artifact,&self.authority,self.id,self.floor)?;
            if cp.generation!=generation{return Err(Error::Invalid("replica manifest filename differs from signed generation"));}
            targets.push(cp);
        }
        if staging{return Err(publication_pending());}
        targets.sort_unstable_by_key(|p|p.generation);
        if targets.windows(2).any(|w|w[0].generation==w[1].generation){return Err(Error::Invalid("replica duplicate manifest generation"));}
        Ok(targets)
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum ReplicaFollowStep{Idle{last_verified:PitrCheckpoint},Applied(ReplicaBundleReport)}
/// Watch state on an already enrolled replica. The protected floor must come
/// from the operator independently of both the archive and manifest channel.
/// Archive key is local. Idle polls never contact the primary; previously
/// authenticated historical pins only need rechecking when manifests change
/// or before applying a new transfer.
pub struct ReplicaFollower{
    replica:PathBuf, manifests:PathBuf, key:Zeroizing<[u8;32]>,
    policy:ReplicaFollowPolicy, head:PitrCheckpoint,
    checked_history:Vec<PitrCheckpoint>,
    observed:BTreeMap<u64,PitrCheckpoint>,
}
impl ReplicaFollower{
    pub fn open(replica:impl AsRef<Path>,manifest_dir:impl AsRef<Path>,archive_key:&[u8;32],policy:ReplicaFollowPolicy)->Result<Self>{
        let replica=private_directory(replica.as_ref())?;
        let manifests=private_directory(manifest_dir.as_ref())?;
        if replica.starts_with(&manifests)||manifests.starts_with(&replica){
            return Err(Error::Invalid("replica archive and manifest directories must be disjoint"));
        }
        let head=pitr::inspect_replica(&replica,archive_key,policy.floor,&[])?.head;
        Ok(Self{replica,manifests,key:Zeroizing::new(*archive_key),policy,head,checked_history:vec![],observed:BTreeMap::new()})
    }
    /// Exact last verified head, not an assertion of current disk state.
    pub fn head(&self)->PitrCheckpoint{self.head}
    /// Observe future signed targets within a bounded window and reject
    /// conflicting signatures for the same generation, including if a
    /// previously observed future manifest later disappears from its directory.
    fn select(&mut self,pins:&[PitrCheckpoint])->Result<Option<PitrCheckpoint>>{
        self.observed.retain(|g,_|*g>self.head.generation);
        let mut selected=None;let mut future=false;
        for &cp in pins{
            if cp.generation==self.head.generation&&cp!=self.head{
                return Err(Error::Invalid("signed replica checkpoint conflicts with current head"));
            }
            if cp.generation<=self.head.generation{continue;}
            future=true;
            if let Some(old)=self.observed.get(&cp.generation){
                if *old!=cp{return Err(Error::Invalid("conflicting signed replica checkpoints observed"));}
            }else{
                if self.observed.len()>=MANIFEST_LIMIT{return Err(Error::Invalid("unapplied signed checkpoint count limit"));}
                self.observed.insert(cp.generation,cp);
            }
            if cp.generation-self.head.generation<=MAX_BUNDLE_SEGMENTS{
                selected=Some(cp);
            }
        }
        if future&&selected.is_none(){return Err(Error::Invalid("signed replica checkpoint bridge missing within bundle segment limit"));}
        Ok(selected)
    }
    /// One deterministic polling step. The connector closure is invoked only
    /// after verifying policy, signed manifests, enrolled role and exact head.
    /// It must create a strict-PQ ReplicaClient with independently pinned TLS
    /// leaf and database, and the login key must differ from the authority.
    pub fn step(&mut self,max_bytes:u64,connect:impl FnOnce()->Result<ReplicaClient>)->Result<ReplicaFollowStep>{
        if !(256..=MAX_BUNDLE_BYTES).contains(&max_bytes){return Err(Error::Invalid("replica follower byte budget"));}
        let pins=self.policy.manifests(&self.manifests)?;
        let historical:Vec<_>=pins.iter().copied().filter(|p|p.generation<=self.head.generation).collect();
        let target=self.select(&pins)?;
        if target.is_some()||historical!=self.checked_history{
            let actual=pitr::inspect_replica(&self.replica,&self.key,self.head,&historical)?;
            if actual.head!=self.head{return Err(Error::Invalid("replica changed outside automatic follower"));}
            self.checked_history=historical;
        }
        let Some(target)=target else{return Ok(ReplicaFollowStep::Idle{last_verified:self.head});};
        let previous=self.head;
        let client=connect()?;client.verify_independent_authority(&self.policy.authority)?;
        // Include all observed intermediate pins, even if a manifest later
        // disappeared. The native importer checks these before publishing
        // any segment, so authority equivocation cannot partially apply.
        let incoming:Vec<_>=self.observed.range((std::ops::Bound::Excluded(previous.generation),std::ops::Bound::Included(target.generation)))
            .map(|(_,cp)|*cp).collect();
        match client.pull_pinned(&self.replica,&self.key,Some(previous),target,max_bytes,&incoming){
            Ok(report)=>{
                if report.target!=target||report.previous!=Some(previous){return Err(Error::Corrupt("replica transfer report did not match trusted transition"));}
                // Native import authenticated all intermediate signed
                // pins before publication, and the final exact head after.
                let historical:Vec<_>=pins.iter().copied().filter(|p|p.generation<=target.generation).collect();
                self.head=target;self.checked_history=historical;
                self.observed.retain(|g,_|*g>target.generation);
                Ok(ReplicaFollowStep::Applied(report))
            }
            Err(error)=>{
                // A publication I/O error can leave a verified contiguous
                // prefix. The existing native importer checks the full
                // signed terminal chain before publishing any segment.
                // Re-authenticate the prefix against our old trusted head,
                // and never shorten or silently accept a conflicting pin.
                let actual=pitr::inspect_replica(&self.replica,&self.key,previous,&self.checked_history)?.head;
                if actual.generation>target.generation||(actual.generation==target.generation&&actual!=target){
                    return Err(Error::Invalid("unexpected replica prefix after interrupted pull"));
                }
                if actual!=previous{
                    let historical:Vec<_>=pins.iter().copied().filter(|p|p.generation<=actual.generation).collect();
                    let verified=pitr::inspect_replica(&self.replica,&self.key,actual,&historical)?;
                    if verified.head!=actual{return Err(Error::Invalid("replica changed while checking interrupted prefix"));}
                    self.head=actual;self.checked_history=historical;
                    self.observed.retain(|g,_|*g>actual.generation);
                }
                Err(error)
            }
        }
    }
}
/// Only explicit transient transport/I/O errors merit a bounded retry.
/// Authentication, signature, malformed-data and rollback errors never do.
pub fn retryable_replica_follow_error(error:&Error)->bool{
    matches!(error,Error::Io(e) if matches!(e.kind(),
        io::ErrorKind::ConnectionRefused|io::ErrorKind::ConnectionReset|io::ErrorKind::ConnectionAborted|
        io::ErrorKind::TimedOut|io::ErrorKind::WouldBlock|io::ErrorKind::BrokenPipe|io::ErrorKind::Interrupted))
}
