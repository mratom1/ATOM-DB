//! Non-destructive, verified offline copy-compaction into a new file.
use crate::{Db, Error, Result};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(0);
#[derive(Debug, Clone, Copy)]
pub struct CompactReport {
    pub records: u64,
    pub source_bytes: u64,
    pub destination_bytes: u64,
}
struct OwnedTemp(PathBuf);
impl Drop for OwnedTemp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
/// Validate source, stream a new packed tree, verify every destination value against source,
/// and atomically publish a new pathname using a same-filesystem no-replace hard link.
/// Never mutates source or overwrites destination. Fails if hard links are unsupported.
/// On Unix synchronizes directory metadata; if publication sync fails, destination may exist.
pub fn copy_to_new(source: &mut Db, destination: impl AsRef<Path>) -> Result<CompactReport> {
    let dest = destination.as_ref();
    let stats = source.stats()?;
    if stats.encrypted { return Err(Error::Invalid("use explicit encrypted compaction with output credentials; refusing plaintext downgrade")); }
    if stats.header_degraded {
        return Err(Error::Corrupt(
            "degraded source header; explicit recovery required",
        ));
    }
    match fs::symlink_metadata(dest) {
        Ok(_) => return Err(Error::Exists),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let expected = source.check()?;
    let (tmp, mut newdb) = loop {
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(
            ".atomdb-compact-{}-{serial}.tmp",
            std::process::id()
        ));
        match Db::create(&path, stats.page_size) {
            Ok(db) => break (OwnedTemp(path), db),
            Err(Error::Io(e)) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let mut tx = newdb.transaction()?;
    let n = tx.bulk_load_sorted(source.cursor()?)?;
    if n != expected {
        return Err(Error::Corrupt("compaction count mismatch"));
    }
    tx.commit()?;
    newdb.check()?;
    let mut a = source.cursor()?;
    let mut b = newdb.cursor()?;
    loop {
        match (a.next(), b.next()) {
            (None, None) => break,
            (Some(x), Some(y)) if x.as_ref().is_ok() && y.as_ref().is_ok() => {
                if x? != y? {
                    return Err(Error::Corrupt("compacted value mismatch"));
                }
            }
            (Some(Err(e)), _) | (_, Some(Err(e))) => return Err(e),
            _ => return Err(Error::Corrupt("compacted stream length mismatch")),
        }
    }
    drop(a);
    drop(b);
    let bytes = newdb.stats()?.file_bytes;
    drop(newdb);
    fs::hard_link(&tmp.0, dest)?; // Atomic no-replace; destination was never visible during building/checking.
    #[cfg(unix)]
    {
        fs::File::open(parent)?.sync_all()?;
    }
    drop(tmp); // Remove only our own temporary link; published destination remains.
    #[cfg(unix)]
    {
        fs::File::open(parent)?.sync_all()?;
    }
    Ok(CompactReport {
        records: n,
        source_bytes: stats.file_bytes,
        destination_bytes: bytes,
    })
}

/// Physical sizes include encryption envelope/frame overhead and any uncommitted tail.
/// Records excludes catalog entries in relational mode; tables is zero in raw mode.
#[derive(Debug,Clone,Copy)]
pub struct EncryptedCompactReport {
    pub source_generation:u64,
    pub records:u64,
    pub tables:u64,
    pub source_logical_bytes:u64,
    pub destination_logical_bytes:u64,
    pub source_physical_bytes:u64,
    pub destination_physical_bytes:u64,
}

pub(crate) fn compare_cursors(
    mut a:crate::RecordCursor<'_>,mut b:crate::RecordCursor<'_>
)->Result<()>{
    loop {
        match (a.next(),b.next()){
            (None,None)=>return Ok(()),
            (Some(x),Some(y)) if x.as_ref().is_ok() && y.as_ref().is_ok()=>{
                if x?!=y? {return Err(Error::Corrupt("compacted record byte mismatch"));}
            }
            (Some(Err(e)),_)|(_,Some(Err(e)))=>return Err(e),
            _=>return Err(Error::Corrupt("compacted record stream length mismatch")),
        }
    }
}
fn check_source(stats:crate::Stats)->Result<()>{
    if !stats.encrypted {return Err(Error::Invalid("encrypted compaction requires protected source"));}
    if stats.header_degraded {return Err(Error::Corrupt("degraded source header; explicit recovery required"));}
    Ok(())
}
fn new_staging(dest:&Path,stats:crate::Stats,password:&[u8],key:Option<&[u8;32]>,rotatable:bool)
    ->Result<(tempfile::TempPath,Db)>{
    crate::backup::require_new(dest)?;
    crate::journal::ensure_no_pending(dest)?;
    crate::journal::ensure_no_association(dest)?;
    // NamedTempFile supplies exclusive creation and restrictive defaults; only
    // encrypted bytes ever enter staging, even when the process aborts.
    let (file,path)=tempfile::NamedTempFile::new_in(crate::backup::parent_of(dest))?.into_parts();
    let storage=if rotatable{crate::encrypted_file::Backing::init_rotatable(file,stats.format_version,stats.page_size,password,key)?}
        else{crate::encrypted_file::Backing::init_encrypted(file,stats.format_version,stats.page_size,password,key)?};
    let db=Db::create_on(storage,stats.page_size,stats.format_version)?;
    Ok((path,db))
}
fn report(source:crate::Stats,dest:crate::Stats,tables:u64,records:u64)->EncryptedCompactReport{
    EncryptedCompactReport{source_generation:source.generation,records,tables,
        source_logical_bytes:source.file_bytes,destination_logical_bytes:dest.file_bytes,
        source_physical_bytes:source.physical_file_bytes,destination_physical_bytes:dest.physical_file_bytes}
}
/// Offline copy-compaction of an authenticated raw database. A fresh encrypted
/// file is built from reachable key/value pairs, reopened and fully compared.
/// Explicit destination credentials, independent random salt/identity/nonces.
/// Never deletes/overwrites source or destination, never creates plaintext staging.
pub fn encrypted_raw(source:&mut Db,destination:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)
    ->Result<EncryptedCompactReport>{
    encrypted_raw_impl(source,destination.as_ref(),password,key,false,false)
}
pub(crate) fn recover_raw_snapshot(source:&mut Db,destination:&Path,password:&[u8],key:Option<&[u8;32]>)->Result<EncryptedCompactReport>{
    encrypted_raw_impl(source,destination,password,key,true,false)
}
pub fn encrypted_raw_rotatable(source:&mut Db,destination:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)->Result<EncryptedCompactReport>{
    encrypted_raw_impl(source,destination.as_ref(),password,key,false,true)
}
pub(crate) fn recover_raw_snapshot_rotatable(source:&mut Db,destination:&Path,password:&[u8],key:Option<&[u8;32]>)->Result<EncryptedCompactReport>{
    encrypted_raw_impl(source,destination,password,key,true,true)
}
fn encrypted_raw_impl(source:&mut Db,dest:&Path,password:&[u8],key:Option<&[u8;32]>,recovering:bool,rotatable:bool)->Result<EncryptedCompactReport>{
    let stats=source.stats()?;
    if source.file.pq_only(){return Err(Error::Invalid("PQ-only source requires explicit PQ-only fresh-DEK copy"));}
    if recovering {
        if !source.file.recovery_read_only()||!stats.encrypted||!stats.header_degraded{
            return Err(Error::Invalid("explicit read-only recovery source required"));
        }
    }else{check_source(stats)?;}
    if stats.format_version!=1{return Err(Error::Invalid("raw compaction requires native raw mode"));}
    crate::backup::require_new(dest)?;
    let expected=source.check()?;
    let (path,mut target)=new_staging(dest,stats,password,key,rotatable)?;
    let mut tx=target.transaction()?;
    let records=tx.bulk_load_sorted(source.cursor()?)?;
    if records!=expected{return Err(Error::Corrupt("compacted raw count mismatch"));}
    tx.commit()?;
    drop(target);
    // Reopen the *actual persisted* encrypted staging database for authentication and verification.
    let mut target=Db::open_encrypted(&path,password,key)?;
    if target.check()?!=expected{return Err(Error::Corrupt("compacted raw verification count mismatch"));}
    compare_cursors(source.cursor()?,target.cursor()?)?;
    let result=report(stats,target.stats()?,0,records);
    drop(target);
    crate::backup::publish(path,dest)?;
    Ok(result)
}
/// Offline compaction of every visible relational table, preserving catalog IDs,
/// normalized table/column names, schema types/nullable flags, and raw row bytes.
pub fn encrypted_relational(source:&mut crate::relational::RelDb,destination:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)
    ->Result<EncryptedCompactReport>{
    encrypted_relational_impl(source,destination.as_ref(),password,key,false,false)
}
pub(crate) fn recover_relational_snapshot(source:&mut crate::relational::RelDb,dest:&Path,password:&[u8],key:Option<&[u8;32]>)->Result<EncryptedCompactReport>{
    encrypted_relational_impl(source,dest,password,key,true,false)
}
pub fn encrypted_relational_rotatable(source:&mut crate::relational::RelDb,destination:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)->Result<EncryptedCompactReport>{
    encrypted_relational_impl(source,destination.as_ref(),password,key,false,true)
}
pub(crate) fn recover_relational_snapshot_rotatable(source:&mut crate::relational::RelDb,destination:&Path,password:&[u8],key:Option<&[u8;32]>)->Result<EncryptedCompactReport>{
    encrypted_relational_impl(source,destination,password,key,true,true)
}
fn encrypted_relational_impl(source:&mut crate::relational::RelDb,dest:&Path,password:&[u8],key:Option<&[u8;32]>,recovering:bool,rotatable:bool)->Result<EncryptedCompactReport>{
    let stats=source.stats()?;
    if source.db.file.pq_only(){return Err(Error::Invalid("PQ-only source requires explicit PQ-only fresh-DEK copy"));}
    if recovering {
        if !source.db.file.recovery_read_only()||!stats.encrypted||!stats.header_degraded{
            return Err(Error::Invalid("explicit read-only recovery source required"));
        }
    }else{check_source(stats)?;}
    if stats.format_version!=2{return Err(Error::Invalid("relational compaction requires native relational mode"));}
    crate::backup::require_new(dest)?;
    let expected=source.check()?;
    let (path,db)=new_staging(dest,stats,password,key,rotatable)?;
    let mut target=crate::relational::RelDb::from_db(db)?;
    let actual=crate::relational::build_packed(source,&mut target)?;
    if actual!=expected{return Err(Error::Corrupt("compacted relational count mismatch"));}
    drop(target);
    let mut target=crate::relational::RelDb::open_encrypted(&path,password,key)?;
    if target.check()?!=expected{return Err(Error::Corrupt("compacted relational verification count mismatch"));}
    crate::relational::compare_packed(source,&mut target)?;
    let result=report(stats,target.stats()?,actual.0,actual.1);
    drop(target);
    crate::backup::publish(path,dest)?;
    Ok(result)
}

/// Verified fresh-DEK owner copy. The source identity and old file remain
/// untouched. The destination must be a new path and has a new identity,
/// new random DEK, and a mandatory owner-only envelope. Not an in-place
/// managed epoch switch or secure historical erasure.
#[cfg(feature="pq-identity")]
#[derive(Debug,Clone)]
pub struct PqCompactReport{
    pub copy:EncryptedCompactReport,
    pub anchor:crate::rollback_anchor::RollbackAnchor,
}
#[cfg(feature="pq-identity")]
fn pq_staging(dest:&Path,stats:crate::Stats,owner:&dyn crate::pq_dek_envelope::OwnerDecapsulator)->Result<(tempfile::TempPath,Db)>{
    check_source(stats)?;
    crate::backup::require_new(dest)?;
    crate::journal::ensure_no_pending(dest)?;
    crate::journal::ensure_no_association(dest)?;
    #[cfg(unix)] {
        let budget=crate::managed_rotation::disk_budget(crate::backup::parent_of(dest),stats.physical_file_bytes,64*1024*1024)?;
        if !budget.sufficient(){return Err(Error::Invalid("insufficient free space for fresh PQ DEK copy plus reserve"));}
    }
    let (file,path)=tempfile::NamedTempFile::new_in(crate::backup::parent_of(dest))?.into_parts();
    let storage=crate::encrypted_file::Backing::init_pq_only(file,stats.format_version,stats.page_size,owner.recipient_public_key())?;
    Ok((path,Db::create_on(storage,stats.page_size,stats.format_version)?))
}
#[cfg(feature="pq-identity")]
pub fn pq_only_raw(source:&mut Db,destination:impl AsRef<Path>,owner:&dyn crate::pq_dek_envelope::OwnerDecapsulator)->Result<PqCompactReport>{
    let dest=destination.as_ref();let stats=source.stats()?;
    if stats.format_version!=1{return Err(Error::Invalid("raw PQ copy requires ordinary raw mode"));}
    check_source(stats)?;let expected=source.check()?;
    let (path,mut target)=pq_staging(dest,stats,owner)?;
    let mut tx=target.transaction()?;let actual=tx.bulk_load_sorted(source.cursor()?)?;
    if actual!=expected{return Err(Error::Corrupt("PQ copied raw count mismatch"));}tx.commit()?;
    let anchor=target.capture_rollback_anchor()?;drop(target);
    let mut target=Db::open_pq_only_anchored(&path,owner,&anchor)?;
    if target.check()?!=expected{return Err(Error::Corrupt("PQ copied raw integrity mismatch"));}
    compare_cursors(source.cursor()?,target.cursor()?)?;
    let copy=report(stats,target.stats()?,0,actual);drop(target);
    crate::backup::publish(path,dest)?;Ok(PqCompactReport{copy,anchor})
}
#[cfg(feature="pq-identity")]
pub fn pq_only_relational(source:&mut crate::relational::RelDb,destination:impl AsRef<Path>,owner:&dyn crate::pq_dek_envelope::OwnerDecapsulator)->Result<PqCompactReport>{
    pq_relational_impl(source,destination.as_ref(),owner,false)
}
#[cfg(feature="pq-identity")]
pub fn pq_only_compact_relational(source:&mut crate::relational::RelDb,destination:impl AsRef<Path>,owner:&dyn crate::pq_dek_envelope::OwnerDecapsulator)->Result<PqCompactReport>{
    pq_relational_impl(source,destination.as_ref(),owner,true)
}
#[cfg(feature="pq-identity")]
fn pq_relational_impl(source:&mut crate::relational::RelDb,dest:&Path,owner:&dyn crate::pq_dek_envelope::OwnerDecapsulator,compact:bool)->Result<PqCompactReport>{
    let stats=source.stats()?;
    if !crate::is_rel_version(stats.format_version){return Err(Error::Invalid("relational PQ copy requires native relational mode"));}
    check_source(stats)?;let expected=source.check()?;
    let target_stats=crate::Stats{format_version:if compact{crate::COMPACT_REL_VERSION}else{stats.format_version},..stats};
    let (path,db)=pq_staging(dest,target_stats,owner)?;
    let mut target=crate::relational::RelDb::from_db(db)?;
    let actual=crate::relational::build_packed(source,&mut target)?;
    if actual!=expected{return Err(Error::Corrupt("PQ copied relational count mismatch"));}
    let anchor=target.capture_rollback_anchor()?;drop(target);
    let mut target=if target_stats.format_version==crate::COMPACT_REL_VERSION{crate::relational::RelDb::open_compact_pq_only_anchored(&path,owner,&anchor)?}else{crate::relational::RelDb::open_pq_only_anchored(&path,owner,&anchor)?};
    if target.check()?!=expected{return Err(Error::Corrupt("PQ copied relational integrity mismatch"));}
    crate::relational::compare_packed(source,&mut target)?;
    let copy=report(stats,target.stats()?,actual.0,actual.1);drop(target);
    crate::backup::publish(path,dest)?;Ok(PqCompactReport{copy,anchor})
}

/// Create a new verified packed relational database, preserving source protection.
/// No in-place conversion; mandatory PQ-only sources require owner-specific copy.
pub fn compact_relational_copy(source:&mut crate::relational::RelDb,destination:impl AsRef<Path>,credentials:Option<(&[u8],Option<&[u8;32]>)>)->Result<EncryptedCompactReport>{
    let dest=destination.as_ref();let stats=source.stats()?;
    if !crate::is_rel_version(stats.format_version)||stats.header_degraded||source.db.file.pq_only()||stats.encrypted!=credentials.is_some(){
        return Err(Error::Invalid("healthy relational source and matching destination protection required"));
    }
    crate::backup::require_new(dest)?;crate::journal::ensure_no_pending(dest)?;crate::journal::ensure_no_association(dest)?;
    let expected=source.check()?;
    let (file,path)=tempfile::NamedTempFile::new_in(crate::backup::parent_of(dest))?.into_parts();
    let backing=match credentials{
        Some((pw,key))=>crate::encrypted_file::Backing::init_encrypted(file,crate::COMPACT_REL_VERSION,stats.page_size,pw,key)?,
        None=>{crate::lock_file(&file)?;crate::encrypted_file::Backing::Plain(file)},
    };
    let mut target=crate::relational::RelDb::from_db(Db::create_on(backing,stats.page_size,crate::COMPACT_REL_VERSION)?)?;
    let actual=crate::relational::build_packed(source,&mut target)?;
    if actual!=expected{return Err(Error::Corrupt("compact relational count mismatch"));}
    drop(target);
    let mut target=match credentials{
        Some((pw,key))=>crate::relational::RelDb::open_compact_encrypted(&path,pw,key)?,
        None=>crate::relational::RelDb::open_compact(&path)?,
    };
    if target.check()?!=expected{return Err(Error::Corrupt("compact relational reopen mismatch"));}
    crate::relational::compare_packed(source,&mut target)?;
    let result=report(stats,target.stats()?,actual.0,actual.1);
    drop(target);crate::backup::publish(path,dest)?;Ok(result)
}
