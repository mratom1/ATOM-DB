//! Offline non-destructive copy migration and encrypted snapshot validation.
use crate::{Db, Error, Result, Stats, relational::RelDb, encrypted_file::SnapshotWriter};
use std::{io::{SeekFrom, Write}, path::Path};
use tempfile::NamedTempFile;
use zeroize::Zeroizing;
use crate::backup::{BackupReport, require_new, parent_of, publish};

pub(crate) fn validate(path:&Path, mode:u32, expected:u64, password:&[u8],key:Option<&[u8;32]>)->Result<BackupReport>{
    let (stats,records): (Stats,u64)=match mode {
        1=>{let mut db=Db::open_encrypted(path,password,key)?;(db.stats()?,db.check()?)},
        2=>{let mut db=RelDb::open_encrypted(path,password,key)?;(db.stats()?,db.check()?.1)},
        7=>{let mut db=RelDb::open_compact_encrypted(path,password,key)?;(db.stats()?,db.check()?.1)},
        _=>return Err(Error::Corrupt("unsupported encrypted snapshot mode"))
    };
    if stats.header_degraded||!stats.encrypted||stats.file_bytes!=expected||stats.committed_bytes!=expected {
        return Err(Error::Corrupt("encrypted snapshot integrity/length mismatch"));
    }
    Ok(BackupReport{format_version:mode,database_bytes:expected,records})
}
fn copy(db:&mut Db, expected_records:u64, dest:&Path,password:&[u8],key:Option<&[u8;32]>)->Result<BackupReport>{
    if db.file.pq_only(){return Err(Error::Invalid("PQ-only source requires fresh owner-encrypted copy"));}
    let stats=db.stats()?;
    if stats.header_degraded{return Err(Error::Corrupt("degraded source header"));}
    require_new(dest)?;
    let (file,path)=NamedTempFile::new_in(parent_of(dest))?.into_parts();
    let mut writer=SnapshotWriter::new(file,stats.format_version,password,key);
    let mut buffer=Zeroizing::new(vec![0u8;1024*1024]);
    db.file.seek(SeekFrom::Start(0))?;
    let mut left=stats.committed_bytes;
    while left>0{
        let n=left.min(buffer.len() as u64) as usize;
        db.file.read_exact(&mut buffer[..n])?;
        writer.write_all(&buffer[..n])?;
        left-=n as u64;
    }
    writer.finish(stats.committed_bytes)?;
    let report=validate(&path,stats.format_version,stats.committed_bytes,password,key)?;
    if report.records!=expected_records{return Err(Error::Corrupt("encrypted snapshot record mismatch"));}
    publish(path,dest)?;
    Ok(report)
}
/// Copy a verified raw snapshot into a new encrypted database. Source retained.
/// Source may already be encrypted: this makes a new independent key/file identity,
/// suitable for offline non-destructive rekeying. Destination must not exist.
pub fn copy_raw(db:&mut Db,dest:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)->Result<BackupReport>{
    let n=db.check()?;
    copy(db,n,dest.as_ref(),password,key)
}
/// Relational version of copy_raw, checking table/schema/row structure.
pub fn copy_relational(db:&mut RelDb,dest:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)->Result<BackupReport>{
    let (_,n)=db.check()?;
    copy(&mut db.db,n,dest.as_ref(),password,key)
}
