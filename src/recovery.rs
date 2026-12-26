//! Explicit authenticated-header inspection and non-destructive selected-generation
//! recovery. Ordinary encrypted open stays fail-closed. No source writes.
use crate::{
    Db,Error,Result,Meta,HEADER_SLOT,DEFAULT_CACHE,VERSION,REL_VERSION,
    decode_header,end_offset,encrypted_file::Backing,compact::EncryptedCompactReport,
};
use std::{collections::{BTreeMap,BTreeSet},io::SeekFrom,path::Path};
use zeroize::Zeroizing;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum DatabaseMode { Raw, Relational }
impl DatabaseMode { fn native(self)->u32{match self{Self::Raw=>VERSION,Self::Relational=>REL_VERSION}} }

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum HeaderStatus {
    /// Authentication, native metadata and available committed length validated.
    /// Reachable pages are NOT yet verified until explicit recovery.
    Candidate,
    UnreadableOrUnauthenticated,
    InvalidNativeMetadata,
    WrongSlot,
    ModeOrPageSizeMismatch,
    TruncatedCommittedData,
}
#[derive(Debug,Clone,Copy)]
pub struct HeaderInspection{
    pub slot:u8,
    pub status:HeaderStatus,
    /// Only present if native authenticated header and metadata decode succeeded.
    pub generation:Option<u64>,
    pub native_count:Option<u64>,
}
#[derive(Debug,Clone,Copy)]
pub struct RecoveryInspection{
    pub mode:DatabaseMode,
    pub page_size:u32,
    pub physical_bytes:u64,
    pub headers:[HeaderInspection;2],
    /// Pending journal may contain a newer intended commit than these headers.
    pub pending_journal:bool,
}
#[derive(Debug,Clone,Copy)]
pub struct RecoveryReport{
    pub selected_generation:u64,
    pub inspection:RecoveryInspection,
    /// True if a slot is unavailable or a newer authenticated generation
    /// exists than the one explicitly selected. Even false is not an
    /// adversarial replay/rollback guarantee.
    pub possible_later_commit_loss:bool,
    pub copy:EncryptedCompactReport,
}
pub(crate) fn inspect_file(file:&mut Backing,mode:DatabaseMode)->Result<(RecoveryInspection,[Option<Meta>;2])>{
    let page_size=file.expected_page_size().ok_or(Error::Invalid("encrypted recovery envelope required"))?;
    let logical_len=file.logical_len()?;
    let physical_bytes=file.physical_len()?;
    let mut buffer=Zeroizing::new(vec![0u8;HEADER_SLOT as usize]);
    let mut slots=[HeaderInspection{slot:0,status:HeaderStatus::UnreadableOrUnauthenticated,generation:None,native_count:None};2];
    let mut candidates=[None,None];
    for slot in 0..2 {
        let item=&mut slots[slot];
        item.slot=slot as u8;
        file.seek(SeekFrom::Start(slot as u64*HEADER_SLOT))?;
        if file.read_exact(&mut buffer).is_err(){continue;}
        let Ok(m)=decode_header(&buffer)else{item.status=HeaderStatus::InvalidNativeMetadata;continue;};
        item.generation=Some(m.generation);
        item.native_count=Some(m.count);
        if (m.generation!=0 && m.generation%2!=slot as u64) || (m.generation==0 && (m.root!=0||m.pages!=0||m.count!=0)){
            item.status=HeaderStatus::WrongSlot;continue;
        }
        if m.version!=mode.native()||m.ps!=page_size{
            item.status=HeaderStatus::ModeOrPageSizeMismatch;continue;
        }
        match end_offset(m.pages,m.ps){
            Ok(end) if end<=logical_len=>{},
            _=>{item.status=HeaderStatus::TruncatedCommittedData;continue;},
        }
        item.status=HeaderStatus::Candidate;
        candidates[slot]=Some(m);
    }
    Ok((RecoveryInspection{mode,page_size,physical_bytes,headers:slots,pending_journal:false},candidates))
}
/// Authenticates the envelope and examines each header slot independently under
/// an exclusive read-only source lock. No snapshot is automatically selected.
pub fn inspect(source:impl AsRef<Path>,mode:DatabaseMode,password:&[u8],key:Option<&[u8;32]>)->Result<RecoveryInspection>{
    let mut file=Backing::open_encrypted_recovery(source.as_ref(),mode.native(),password,key)?;
    let (mut report,_)=inspect_file(&mut file,mode)?;
    report.pending_journal=crate::journal::pending_exists(source.as_ref())?;
    Ok(report)
}
fn selected(source:&Path,mode:DatabaseMode,password:&[u8],key:Option<&[u8;32]>,generation:u64)
    ->Result<(Db,RecoveryInspection,bool)>{
    let mut file=Backing::open_encrypted_recovery(source,mode.native(),password,key)?;
    let (mut inspection,candidates)=inspect_file(&mut file,mode)?;
    inspection.pending_journal=crate::journal::pending_exists(source)?;
    // Require the caller's explicit generation. Identical initial generation-0
    // headers are equivalent; parity makes other duplicate generations invalid.
    let mut matching=candidates.iter().flatten().filter(|m|m.generation==generation);
    let m=*matching.next().ok_or(Error::Invalid("selected generation is not an authenticated candidate"))?;
    if let Some(other)=matching.next(){
        if m.generation!=0||m.version!=other.version||m.ps!=other.ps||m.root!=other.root||m.pages!=other.pages||m.count!=other.count{
            return Err(Error::Corrupt("ambiguous selected generation"));
        }
    }
    let possible_loss=inspection.pending_journal||inspection.headers.iter().any(|h|h.status!=HeaderStatus::Candidate||h.generation.is_some_and(|g|g>generation));
    // Never expose this internal source as a public mutable Db. The OS handle
    // is read-only, Backing rejects writes, and header_degraded blocks Tx.
    let db=Db{
        file,m,poisoned:false,header_degraded:true,
        cache:BTreeMap::new(),cache_lru:BTreeSet::new(),cache_clock:0,
        cache_pages:DEFAULT_CACHE/m.ps as usize,dirty_budget_pages:DEFAULT_CACHE/m.ps as usize,
        cache_hits:0,cache_misses:0,
        #[cfg(unix)]
        pitr:None,
    };
    Ok((db,inspection,possible_loss))
}
/// Recover exactly the explicitly selected authenticated raw generation into a
/// NEW protected database. Full reachable-value check/comparison is mandatory.
/// Source is never repaired, truncated or opened for write.
pub fn raw(source:impl AsRef<Path>,destination:impl AsRef<Path>,generation:u64,
           source_password:&[u8],source_key:Option<&[u8;32]>,dest_password:&[u8],dest_key:Option<&[u8;32]>)
    ->Result<RecoveryReport>{
    crate::journal::ensure_no_pitr_association(source.as_ref())?;
    crate::backup::require_new(destination.as_ref())?;
    let (mut db,inspection,possible_later_commit_loss)=selected(source.as_ref(),DatabaseMode::Raw,source_password,source_key,generation)?;
    crate::journal::ensure_no_pitr_association(source.as_ref())?;
    let copy=crate::compact::recover_raw_snapshot(&mut db,destination.as_ref(),dest_password,dest_key)?;
    Ok(RecoveryReport{selected_generation:generation,inspection,possible_later_commit_loss,copy})
}
/// Relational variant: preserve all visible table IDs/names/schemas/row bytes.
pub fn relational(source:impl AsRef<Path>,destination:impl AsRef<Path>,generation:u64,
           source_password:&[u8],source_key:Option<&[u8;32]>,dest_password:&[u8],dest_key:Option<&[u8;32]>)
    ->Result<RecoveryReport>{
    crate::journal::ensure_no_pitr_association(source.as_ref())?;
    crate::backup::require_new(destination.as_ref())?;
    let (db,inspection,possible_later_commit_loss)=selected(source.as_ref(),DatabaseMode::Relational,source_password,source_key,generation)?;
    crate::journal::ensure_no_pitr_association(source.as_ref())?;
    let mut rel=crate::relational::RelDb::from_db(db)?;
    let copy=crate::compact::recover_relational_snapshot(&mut rel,destination.as_ref(),dest_password,dest_key)?;
    Ok(RecoveryReport{selected_generation:generation,inspection,possible_later_commit_loss,copy})
}
