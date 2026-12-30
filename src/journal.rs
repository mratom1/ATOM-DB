//! Opt-in encrypted raw and relational commit-intent journal on COW. The journal authenticates
//! prior/next metadata and exact newly appended ciphertext frames. It is a
//! write-ahead redo intent for superblock publication, not full logical WAL.
use crate::{Db,Error,Meta,Result,Tx,VERSION,REL_VERSION,HEADER_SLOT,DEFAULT_CACHE,encode_header,decode_header};
use crate::encrypted_file::Backing;
use blake2::{Blake2b512,Digest};
use std::{fs::{self,File},io::{Read,Seek,SeekFrom,Write},path::{Path,PathBuf}};
use zeroize::Zeroizing;

const BODY_LEN:usize=2*HEADER_SLOT as usize+64;
const JOURNAL_LEN:usize=32+24+BODY_LEN+16;
const DIGEST_DOMAIN:&[u8]=b"ATOM DB journal appended ciphertext v1\0";

/// Canonical same-directory sidecar. Existing unencrypted paths do not use
/// this namespace. No hard-link aliases supported for opt-in writers.
pub fn sidecar_path(path:impl AsRef<Path>)->Result<PathBuf>{
    let p=path.as_ref();
    // The browser adapter supplies one flat, private OPFS directory with no
    // aliases or symlinks. All sidecars must be checked in that same directory.
    #[cfg(all(target_os="wasi",feature="browser-opfs"))]
    let canonical={
        if p!=Path::new("/db/entry.atomdb") {return Err(Error::Invalid("browser OPFS database path outside mount"));}
        p.to_path_buf()
    };
    #[cfg(not(all(target_os="wasi",feature="browser-opfs")))]
    let canonical=match fs::canonicalize(p){
        Ok(v)=>v,
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{
            let parent=fs::canonicalize(crate::backup::parent_of(p))?;
            parent.join(p.file_name().ok_or(Error::Invalid("journal database filename required"))?)
        }
        Err(e)=>return Err(e.into()),
    };
    let mut name=canonical.into_os_string();name.push(".wal");
    Ok(PathBuf::from(name))
}
/// Durable association filename. Presence denies ordinary opens, even malformed markers.
pub fn pitr_association_path(path:impl AsRef<Path>)->Result<PathBuf>{
    let side=sidecar_path(path)?;
    let mut name=side.into_os_string();name.push(".pitr-association");
    Ok(PathBuf::from(name))
}
#[cfg(unix)]
pub(crate) fn pitr_marker_from_journal(path:&Path)->PathBuf{
    let mut name=path.as_os_str().to_os_string();name.push(".pitr-association");
    PathBuf::from(name)
}
pub(crate) fn ensure_no_pitr_association(source:&Path)->Result<()>{
    match fs::symlink_metadata(pitr_association_path(source)?){
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(()),
        Err(e)=>Err(e.into()),
        Ok(_)=>Err(Error::Invalid("PITR-associated database requires dedicated archive open; native recovery disabled")),
    }
}
/// A shard-associated source is owned by a dedicated signed-topology server.
pub(crate) fn shard_association_path(path:impl AsRef<Path>)->Result<PathBuf>{
    let mut name=sidecar_path(path)?.into_os_string();name.push(".shard-association");
    Ok(PathBuf::from(name))
}
pub(crate) fn ensure_no_shard_association(source:&Path)->Result<()>{
    match fs::symlink_metadata(shard_association_path(source)?){
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(()),
        Err(e)=>Err(e.into()),
        Ok(_)=>Err(Error::Invalid("shard-associated database requires dedicated topology server; ordinary open/recovery disabled")),
    }
}
pub(crate) fn ensure_no_association(source:&Path)->Result<()>{
    ensure_no_pitr_association(source)?;
    ensure_no_shard_association(source)
}
fn absent(path:&Path)->Result<()>{
    match fs::symlink_metadata(path){
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(()),
        Err(e)=>Err(e.into()),
        Ok(_)=>Err(Error::Corrupt("pending encrypted commit journal; explicit journal recovery required")),
    }
}
pub(crate) fn ensure_no_pending(source:&Path)->Result<()>{
    absent(&sidecar_path(source)?)
}
pub(crate) fn pending_exists(source:&Path)->Result<bool>{
    match fs::symlink_metadata(sidecar_path(source)?){
        Ok(_)=>Ok(true),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(false),
        Err(e)=>Err(e.into()),
    }
}
fn sync_parent(path:&Path)->Result<()>{
    // Directory fsync is mandatory before publishing the data superblock.
    // This slice is intentionally unavailable on unverified non-Unix hosts.
    #[cfg(unix)]
    { File::open(crate::backup::parent_of(path))?.sync_all()?;Ok(()) }
    #[cfg(not(unix))]
    { let _=path;Err(Error::Invalid("encrypted journal directory sync unsupported on this platform")) }
}
fn link_guard(file:&File)->Result<()>{
    #[cfg(unix)]{
        use std::os::unix::fs::MetadataExt;
        if file.metadata()?.nlink()!=1{return Err(Error::Invalid("encrypted journal does not support hard-linked database files"));}
        Ok(())
    }
    #[cfg(not(unix))]
    {let _=file;Err(Error::Invalid("encrypted journal writes unsupported on this platform"))}
}
fn validate_meta(previous:Meta,next:Meta)->Result<()>{
    if !matches!(previous.version,VERSION|REL_VERSION)||next.version!=previous.version||previous.ps!=next.ps||
        previous.generation.checked_add(1)!=Some(next.generation)||next.pages<previous.pages{
        return Err(Error::Corrupt("invalid encrypted journal generation transition"));
    }
    Ok(())
}
fn appended_digest(file:&Backing,prev:Meta,next:Meta)->Result<[u8;64]>{
    validate_meta(prev,next)?;
    let lo=file.journal_boundary(prev.pages)?;
    let hi=file.journal_boundary(next.pages)?;
    let mut f=file.raw();
    if f.metadata()?.len()<hi{return Err(Error::Corrupt("journal append data truncated"));}
    f.seek(SeekFrom::Start(lo))?;
    let mut h=Blake2b512::new();
    h.update(DIGEST_DOMAIN);h.update(file.journal_header()?);h.update(encode_header(prev));h.update(encode_header(next));
    let mut remaining=hi-lo;
    let mut buffer=vec![0;1024*1024];
    while remaining>0{
        let n=remaining.min(buffer.len()as u64)as usize;
        f.read_exact(&mut buffer[..n])?;
        h.update(&buffer[..n]);remaining-=n as u64;
    }
    Ok(h.finalize().into())
}
fn intent_bytes(file:&Backing,prev:Meta,next:Meta)->Result<Vec<u8>>{
    let mut body=Zeroizing::new(Vec::with_capacity(BODY_LEN));
    body.extend_from_slice(&encode_header(prev));body.extend_from_slice(&encode_header(next));
    body.extend_from_slice(&appended_digest(file,prev,next)?);
    file.seal_journal(&body)
}
pub(crate) fn write_intent(file:&Backing,prev:Meta,next:Meta,path:&Path)->Result<()>{
    link_guard(file.raw())?;
    absent(path)?;
    let bytes=intent_bytes(file,prev,next)?;
    let mut tmp=tempfile::NamedTempFile::new_in(crate::backup::parent_of(path))?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    // Verify exact encrypted bytes actually written before publication.
    tmp.seek(SeekFrom::Start(0))?;
    let mut read=vec![0;JOURNAL_LEN];
    tmp.read_exact(&mut read)?;
    if read!=bytes{return Err(Error::Corrupt("journal staging mismatch"));}
    file.open_journal(&read,BODY_LEN)?;
    tmp.persist_noclobber(path).map_err(|e|Error::Io(e.error))?;
    sync_parent(path)
}
pub(crate) fn clear_committed(path:&Path)->Result<()>{
    // Called only after data superblock sync_all succeeded. Failure poisons
    // owner; pending intent will require explicit operator inspection.
    fs::remove_file(path)?;
    sync_parent(path)
}

/// A raw encrypted database opened for optional journaled commits. Journal
/// is per transaction and is not a persistent WAL mode flag. Normal legacy
/// commits remain COW-only when no intent exists. No in-place recovery.
pub struct JournalDb{db:Db,path:PathBuf}
impl JournalDb{
    pub fn create(path:impl AsRef<Path>,ps:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        let path=path.as_ref();let side=sidecar_path(path)?;
        sync_parent(&side)?;absent(&side)?;
        let db=Db::create_encrypted(path,ps,password,key)?;
        link_guard(db.file.raw())?;
        sync_parent(&side)?; // persist the newly created database directory entry
        Ok(Self{db,path:side})
    }
    pub fn open(path:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        let path=path.as_ref();let side=sidecar_path(path)?;
        sync_parent(&side)?;
        let db=Db::open_encrypted(path,password,key)?;
        link_guard(db.file.raw())?;
        Ok(Self{db,path:side})
    }
    #[cfg(unix)]
    pub(crate) fn open_for_pitr(path:&Path,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        let side=sidecar_path(path)?;sync_parent(&side)?;
        let db=Db::open_encrypted_for_pitr(path,VERSION,password,key)?;
        link_guard(db.file.raw())?;
        Ok(Self{db,path:side})
    }
    #[cfg(unix)]
    pub(crate) fn pitr_journal_path(&self)->&Path{&self.path}
    pub fn write<T>(&mut self,op:impl FnOnce(&mut Tx<'_>)->Result<T>)->Result<T>{
        absent(&self.path)?;link_guard(self.db.file.raw())?;
        let mut tx=self.db.transaction()?;
        let result=op(&mut tx)?;
        tx.commit_journal(&self.path)?;
        Ok(result)
    }
    pub fn put(&mut self,key:u64,data:&[u8])->Result<()>{self.write(|t|t.put(key,data))}
    pub fn delete(&mut self,key:u64)->Result<bool>{self.write(|t|t.delete(key))}
    pub fn get(&mut self,key:u64)->Result<Option<Vec<u8>>>{self.db.get(key)}
    pub fn check(&mut self)->Result<u64>{self.db.check()}
    pub fn stats(&self)->Result<crate::Stats>{self.db.stats()}
    #[cfg(unix)]
    pub(crate) fn pitr_inner(&self)->&Db{&self.db}
    #[cfg(unix)]
    pub(crate) fn pitr_inner_mut(&mut self)->&mut Db{&mut self.db}

}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum JournalState{PendingHeaderPublication,HeaderAlreadyCommitted}
#[derive(Clone,Copy,Debug)]
pub struct JournalInspection{
    pub previous_generation:u64,pub intended_generation:u64,
    pub records:u64,pub state:JournalState,
}
#[derive(Clone,Copy,Debug)]
pub struct JournalRecoveryReport{
    pub inspection:JournalInspection,pub copy:crate::compact::EncryptedCompactReport,
}
fn read_intent(file:&Backing,path:&Path)->Result<(Meta,Meta)>{
    let m=fs::symlink_metadata(path)?;
    if !m.file_type().is_file()||m.len()!=JOURNAL_LEN as u64{return Err(Error::Corrupt("invalid encrypted journal file length/type"));}
    let mut f=File::open(path)?;let mut bytes=vec![0;JOURNAL_LEN];
    f.read_exact(&mut bytes)?;
    let mut extra=[0];if f.read(&mut extra)?!=0{return Err(Error::Corrupt("trailing journal bytes"));}
    let body=file.open_journal(&bytes,BODY_LEN)?;
    let prev=decode_header(&body[..HEADER_SLOT as usize])?;
    let next=decode_header(&body[HEADER_SLOT as usize..2*HEADER_SLOT as usize])?;
    validate_meta(prev,next)?;
    if file.expected_page_size()!=Some(prev.ps){return Err(Error::Corrupt("journal page size mismatch"));}
    let digest=appended_digest(file,prev,next)?;
    if body[2*HEADER_SLOT as usize..]!=digest{return Err(Error::Corrupt("journal appended ciphertext digest mismatch"));}
    Ok((prev,next))
}
fn selected(source:&Path,password:&[u8],key:Option<&[u8;32]>,mode:crate::recovery::DatabaseMode)->Result<(Db,JournalInspection)>{
    let side=sidecar_path(source)?;
    let version=match mode{crate::recovery::DatabaseMode::Raw=>VERSION,crate::recovery::DatabaseMode::Relational=>REL_VERSION};
    let mut file=Backing::open_encrypted_recovery(source,version,password,key)?;
    let (prev,next)=read_intent(&file,&side)?;
    if prev.version!=version||next.version!=version{return Err(Error::Corrupt("journal database mode mismatch"));}
    let (_,headers)=crate::recovery::inspect_file(&mut file,mode)?;
    if !headers.iter().flatten().any(|m|*m==prev){
        return Err(Error::Corrupt("journal previous generation not authenticated"));
    }
    let current=headers.iter().flatten().max_by_key(|m|m.generation).ok_or(Error::Corrupt("no authenticated journal predecessor"))?;
    let state=if *current==prev{JournalState::PendingHeaderPublication}
        else if *current==next{JournalState::HeaderAlreadyCommitted}
        else{return Err(Error::Corrupt("stale or mismatched encrypted journal"));};
    let db=Db{file,m:next,poisoned:false,header_degraded:true,
        cache:crate::PointCache::default(),private_run_read_floor:None,
        cache_pages:DEFAULT_CACHE/next.ps as usize,dirty_budget_pages:DEFAULT_CACHE/next.ps as usize,
        cache_hits:0,cache_misses:0,reuse:None,relational_compression:false,
        #[cfg(unix)]
        pitr:None};
    let inspection=JournalInspection{previous_generation:prev.generation,intended_generation:next.generation,records:next.count,state};
    Ok((db,inspection))
}
/// Inspect authenticated intent and verify every reachable intended record.
/// Source database and journal remain byte-for-byte untouched.
pub fn inspect(source:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)->Result<JournalInspection>{
    let (mut db,report)=selected(source.as_ref(),password,key,crate::recovery::DatabaseMode::Raw)?;
    if db.check()?!=report.records{return Err(Error::Corrupt("journal intended count mismatch"));}
    Ok(report)
}
/// Explicitly recover the authenticated intended snapshot to a NEW protected
/// database. Requires supplied expected generation, fresh destination
/// credentials, full verification and byte comparison. Never modifies source
/// or sidecar, never automatically selects a stale generation.
pub fn recover_raw(source:impl AsRef<Path>,destination:impl AsRef<Path>,generation:u64,password:&[u8],key:Option<&[u8;32]>,dest_password:&[u8],dest_key:Option<&[u8;32]>)->Result<JournalRecoveryReport>{
    ensure_no_association(source.as_ref())?;
    crate::backup::require_new(destination.as_ref())?;
    let (mut db,inspection)=selected(source.as_ref(),password,key,crate::recovery::DatabaseMode::Raw)?;
    ensure_no_association(source.as_ref())?;
    if generation!=inspection.intended_generation{return Err(Error::Invalid("explicit journal intended generation mismatch"));}
    let copy=crate::compact::recover_raw_snapshot(&mut db,destination.as_ref(),dest_password,dest_key)?;
    Ok(JournalRecoveryReport{inspection,copy})
}

/// Validate directory durability and unique link before opt-in relational creation/open.
pub(crate) fn prepare_relational_journal(path:&Path)->Result<PathBuf>{
    let side=sidecar_path(path)?;sync_parent(&side)?;absent(&side)?;Ok(side)
}
pub(crate) fn guard_relational_journal(db:&Db,path:&Path)->Result<()>{
    if !db.file.encrypted(){return Err(Error::Invalid("journal requires encryption"));}
    absent(path)?;link_guard(db.file.raw())?;Ok(())
}
pub(crate) fn sync_relational_journal_parent(path:&Path)->Result<()>{sync_parent(path)}

#[derive(Clone,Copy,Debug)]
pub struct RelJournalInspection{
    pub previous_generation:u64,pub intended_generation:u64,pub tables:u64,pub records:u64,pub state:JournalState,
}
#[derive(Clone,Copy,Debug)]
pub struct RelJournalRecoveryReport{pub inspection:RelJournalInspection,pub copy:crate::compact::EncryptedCompactReport}
pub(crate) fn selected_relational(source:&Path,password:&[u8],key:Option<&[u8;32]>)->Result<(crate::relational::RelDb,RelJournalInspection)>{
    let (db,report)=selected(source,password,key,crate::recovery::DatabaseMode::Relational)?;
    let mut rel=crate::relational::RelDb::from_db(db)?;
    let (tables,records)=rel.check()?;
    Ok((rel,RelJournalInspection{previous_generation:report.previous_generation,intended_generation:report.intended_generation,tables,records,state:report.state}))
}
pub fn inspect_relational(source:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)->Result<RelJournalInspection>{
    let (_,report)=selected_relational(source.as_ref(),password,key)?;Ok(report)
}
pub fn recover_relational(source:impl AsRef<Path>,destination:impl AsRef<Path>,generation:u64,password:&[u8],key:Option<&[u8;32]>,dest_password:&[u8],dest_key:Option<&[u8;32]>)->Result<RelJournalRecoveryReport>{
    ensure_no_association(source.as_ref())?;
    crate::backup::require_new(destination.as_ref())?;
    let (mut db,inspection)=selected_relational(source.as_ref(),password,key)?;
    ensure_no_association(source.as_ref())?;
    if generation!=inspection.intended_generation{return Err(Error::Invalid("explicit journal intended generation mismatch"));}
    let copy=crate::compact::recover_relational_snapshot(&mut db,destination.as_ref(),dest_password,dest_key)?;
    if (copy.tables,copy.records)!=(inspection.tables,inspection.records){return Err(Error::Corrupt("journal relational recovery totals mismatch"));}
    Ok(RelJournalRecoveryReport{inspection,copy})
}

#[cfg(test)]
pub(crate) fn crash_at(stage:&str){
    // Test binaries only; no environment-based crash hook in shipped library.
    if std::env::var("ATOMDB_JOURNAL_TEST_CRASH").as_deref()==Ok(stage){std::process::abort();}
}

#[cfg(all(test,unix))]
mod tests{
    use super::*;
    use std::process::Command;
    const PW:&[u8]=b"fixture password";
    const DEST:&[u8]=b"fixture recovered password";
    const SECRET:&[u8]=b"SECRET ONLY IN ENCRYPTED FRAMES fixture";
    fn base(path:&Path){
        let mut db=JournalDb::create(path,4096,PW,None).unwrap();
        db.put(1,b"base").unwrap();assert_eq!(db.stats().unwrap().generation,1);
        assert!(!sidecar_path(path).unwrap().exists());
    }
    fn crash(path:&Path,point:&str){
        let r=Command::new(std::env::current_exe().unwrap())
            .args(["--exact","journal::tests::journal_crash_child","--ignored"])
            .env("ATOMDB_JOURNAL_TEST_CRASH",point).env("ATOMDB_JOURNAL_TEST_PATH",path)
            .current_dir(path.parent().unwrap()).status().unwrap();
        assert!(!r.success());
    }
    #[test]
    #[ignore="intentional child abortion"]
    fn journal_crash_child(){
        let path=std::env::var_os("ATOMDB_JOURNAL_TEST_PATH").unwrap();
        let mut db=JournalDb::open(&path,PW,None).unwrap();
        db.write(|tx|{
            tx.put(1,b"changed")?;
            tx.put(2,&SECRET.repeat(800))?;
            Ok(())
        }).unwrap();
        panic!("crash hook not triggered");
    }
    #[test]
    fn real_process_crashes_before_intent_after_intent_after_header(){
        for (stage,state) in [
            ("before_intent",None),
            ("after_intent",Some(JournalState::PendingHeaderPublication)),
            ("after_header",Some(JournalState::HeaderAlreadyCommitted)),
        ]{
            let d=tempfile::tempdir().unwrap();let p=d.path().join("source.atomdb");base(&p);crash(&p,stage);
            let side=sidecar_path(&p).unwrap();
            if let Some(state)=state{
                let source=fs::read(&p).unwrap();let journal=fs::read(&side).unwrap();
                assert_eq!(journal.len(),JOURNAL_LEN);
                assert!(!source.windows(SECRET.len()).any(|v|v==SECRET));
                assert!(!journal.windows(SECRET.len()).any(|v|v==SECRET));
                assert!(Db::open_encrypted(&p,PW,None).is_err());
                assert!(JournalDb::open(&p,PW,None).is_err());
                let report=inspect(&p,PW,None).unwrap();
                assert_eq!(report.state,state);assert_eq!((report.previous_generation,report.intended_generation,report.records),(1,2,2));
                let ordinary=crate::recovery::inspect(&p,crate::recovery::DatabaseMode::Raw,PW,None).unwrap();
                assert!(ordinary.pending_journal);
                let out=d.path().join("out.atomdb");
                assert!(recover_raw(&p,&out,1,PW,None,DEST,None).is_err());assert!(!out.exists());
                let report=recover_raw(&p,&out,2,PW,None,DEST,None).unwrap();assert_eq!(report.copy.records,2);
                let mut db=Db::open_encrypted(&out,DEST,None).unwrap();
                assert_eq!(db.get(1).unwrap().unwrap(),b"changed");assert_eq!(db.get(2).unwrap().unwrap(),SECRET.repeat(800));
                drop(db);
                assert!(recover_raw(&p,&out,2,PW,None,DEST,None).is_err());
                assert!(recover_raw(&p,&p,2,PW,None,DEST,None).is_err());
                assert_eq!(fs::read(&p).unwrap(),source);assert_eq!(fs::read(&side).unwrap(),journal);
                // Explicit older header selection remains available, but it
                // carries an additional possible-later-intent loss warning.
                let previous=d.path().join("previous.atomdb");
                let old=crate::recovery::raw(&p,&previous,1,PW,None,DEST,None).unwrap();
                assert!(old.possible_later_commit_loss);assert_eq!(old.copy.records,1);
            }else{
                assert!(!side.exists());let mut db=Db::open_encrypted(&p,PW,None).unwrap();
                assert_eq!(db.get(1).unwrap().unwrap(),b"base");assert!(db.get(2).unwrap().is_none());assert_eq!(db.check().unwrap(),1);
            }
        }
    }
    #[test]
    fn journal_tamper_identity_truncation_and_torn_header(){
        let d=tempfile::tempdir().unwrap();let p=d.path().join("source.atomdb");base(&p);crash(&p,"after_intent");
        let side=sidecar_path(&p).unwrap();let good_j=fs::read(&side).unwrap();let good_db=fs::read(&p).unwrap();
        assert!(inspect(&p,b"wrong",None).is_err());
        let mut damaged=good_j.clone();damaged[100]^=1;fs::write(&side,&damaged).unwrap();
        let out=d.path().join("refused.atomdb");assert!(recover_raw(&p,&out,2,PW,None,DEST,None).is_err());assert!(!out.exists());
        assert!(Db::open_encrypted(&p,PW,None).is_err());
        fs::write(&side,&good_j[..good_j.len()-1]).unwrap();assert!(inspect(&p,PW,None).is_err());
        let mut extra=good_j.clone();extra.push(0);fs::write(&side,&extra).unwrap();assert!(inspect(&p,PW,None).is_err());
        fs::write(&side,&good_j).unwrap();
        let foreign=d.path().join("foreign.atomdb");base(&foreign);
        fs::write(sidecar_path(&foreign).unwrap(),&good_j).unwrap();
        assert!(inspect(&foreign,PW,None).is_err());
        let mut trunc=good_db.clone();trunc.pop();fs::write(&p,&trunc).unwrap();assert!(inspect(&p,PW,None).is_err());
        let mut tamper=good_db.clone();tamper[good_db.len()-50]^=1;fs::write(&p,&tamper).unwrap();
        assert!(inspect(&p,PW,None).is_err());
        // Header slot zero was the target for generation 2. Simulate torn
        // publish; authenticated previous slot 1 and exact intent still valid.
        let mut torn=good_db.clone();torn[4096+50]^=1;fs::write(&p,&torn).unwrap();
        assert!(Db::open_encrypted(&p,PW,None).is_err());
        let r=inspect(&p,PW,None).unwrap();assert_eq!(r.state,JournalState::PendingHeaderPublication);
        let output=d.path().join("torn-out.atomdb");recover_raw(&p,&output,2,PW,None,DEST,None).unwrap();
        assert_eq!(fs::read(&p).unwrap(),torn);assert_eq!(fs::read(&side).unwrap(),good_j);
    }
    #[test]
    fn stale_intent_refused_on_current_newer_generation_and_normal_noop_rollback(){
        let d=tempfile::tempdir().unwrap();let p=d.path().join("source.atomdb");base(&p);
        crash(&p,"after_header");let side=sidecar_path(&p).unwrap();let saved=fs::read(&side).unwrap();
        // Test fixture emulates explicit operator cleanup of already committed
        // intent in a disposable copy, then later valid commits.
        fs::remove_file(&side).unwrap();
        let mut db=JournalDb::open(&p,PW,None).unwrap();
        db.put(3,b"later").unwrap();assert_eq!(db.stats().unwrap().generation,3);
        db.write(|_|Ok(())).unwrap();assert_eq!(db.stats().unwrap().generation,3);
        let rollback:Result<()>=db.write(|tx|{tx.put(4,b"rollback")?;Err(Error::Invalid("rollback"))});
        assert!(rollback.is_err());assert!(db.get(4).unwrap().is_none());
        assert_eq!(db.check().unwrap(),3);drop(db);assert!(!side.exists());
        fs::write(&side,&saved).unwrap();
        assert!(Db::open_encrypted(&p,PW,None).is_err());
        assert!(inspect(&p,PW,None).is_err());
        let out=d.path().join("stale-out.atomdb");assert!(recover_raw(&p,&out,2,PW,None,DEST,None).is_err());assert!(!out.exists());
    }
    #[test]
    fn valid_older_appended_frame_replay_is_rejected_by_intent_digest(){
        let d=tempfile::tempdir().unwrap();let p=d.path().join("source.atomdb");base(&p);
        let mut db=JournalDb::open(&p,PW,None).unwrap();
        let start=db.stats().unwrap().physical_file_bytes as usize;
        db.db.configure_buffers(0,4096).unwrap();
        let rollback:Result<()>=db.write(|tx|{
            tx.put(1,b"changed")?;
            tx.put(2,&vec![0x41;SECRET.len()*800])?;
            Err(Error::Invalid("fixture rollback"))
        });
        assert!(rollback.is_err());drop(db);
        let aborted=fs::read(&p).unwrap();assert!(aborted.len()>=start+4136);
        crash(&p,"after_intent");
        let mut replay=fs::read(&p).unwrap();
        replay[start..start+4136].copy_from_slice(&aborted[start..start+4136]);
        fs::write(&p,&replay).unwrap();
        assert!(matches!(inspect(&p,PW,None),Err(Error::Corrupt("journal appended ciphertext digest mismatch"))));
        let out=d.path().join("replay-out.atomdb");
        assert!(recover_raw(&p,&out,2,PW,None,DEST,None).is_err());assert!(!out.exists());
    }
    #[test]
    fn hard_link_guard_and_key_file_journal_commit(){
        let d=tempfile::tempdir().unwrap();let p=d.path().join("key.atomdb");
        let key=[5;32];let mut db=JournalDb::create(&p,8192,PW,Some(&key)).unwrap();
        db.put(1,b"one").unwrap();drop(db);
        assert!(!sidecar_path(&p).unwrap().exists());assert!(JournalDb::open(&p,PW,None).is_err());
        let alias=d.path().join("hardlink.atomdb");fs::hard_link(&p,&alias).unwrap();
        assert!(JournalDb::open(&p,PW,Some(&key)).is_err());fs::remove_file(&alias).unwrap();
        let mut db=JournalDb::open(&p,PW,Some(&key)).unwrap();db.put(2,b"two").unwrap();
        assert_eq!(db.check().unwrap(),2);drop(db);
        assert_eq!(Db::open_encrypted(&p,PW,Some(&key)).unwrap().check().unwrap(),2);
    }
}

#[cfg(all(test,unix))]
mod relational_tests{
    use super::*;
    use crate::{relational::{RelDb,Value},sql};
    use std::process::Command;
    const PW:&[u8]=b"rel journal fixture password";
    const DEST:&[u8]=b"rel restored password";
    fn base(path:&Path)->u64{
        let mut db=RelDb::create_encrypted_journaled(path,4096,PW,None).unwrap();
        sql::execute_script(&mut db,"CREATE TABLE words (id UNSIGNED PRIMARY KEY, word TEXT NOT NULL, n INTEGER); INSERT INTO words VALUES(1,'base',1); CREATE UNIQUE INDEX ix_n ON words(n);",|_|Ok(())).unwrap();
        assert_eq!(db.check().unwrap(),(1,1));
        assert!(!sidecar_path(path).unwrap().exists());db.stats().unwrap().generation
    }
    fn crash(path:&Path,point:&str){
        let r=Command::new(std::env::current_exe().unwrap()).args(["--exact","journal::relational_tests::relational_crash_child","--ignored"])
            .env("ATOMDB_JOURNAL_TEST_CRASH",point).env("ATOMDB_REL_JOURNAL_TEST_PATH",path).current_dir(path.parent().unwrap()).status().unwrap();
        assert!(!r.success());
    }
    #[test]
    #[ignore="intentional relational journal crash child"]
    fn relational_crash_child(){
        let path=std::env::var_os("ATOMDB_REL_JOURNAL_TEST_PATH").unwrap();
        let mut db=RelDb::open_encrypted_journaled(&path,PW,None).unwrap();
        sql::execute_script(&mut db,"BEGIN; SAVEPOINT discard; UPDATE words SET word='discarded row', n=8 WHERE id=1; INSERT INTO words VALUES(3,'discarded',3); ROLLBACK TO discard; UPDATE words SET word='မြန်မာ SECRET fixture', n=9 WHERE id=1; INSERT INTO words VALUES(2,'new row',2); COMMIT;",|_|Ok(())).unwrap();
        panic!("crash hook not triggered");
    }
    #[test]
    fn relational_real_crash_recover_exact_rows_schema_and_indexes(){
        for (stage,state) in [("before_intent",None),("after_intent",Some(JournalState::PendingHeaderPublication)),("after_header",Some(JournalState::HeaderAlreadyCommitted))]{
            let d=tempfile::tempdir().unwrap();let src=d.path().join("source.atomdb");let previous=base(&src);
            crash(&src,stage);let wal=sidecar_path(&src).unwrap();
            if let Some(state)=state{
                let old=fs::read(&src).unwrap();let intent=fs::read(&wal).unwrap();
                assert!(!old.windows(b"SECRET fixture".len()).any(|v|v==b"SECRET fixture"));assert!(!intent.windows(b"SECRET fixture".len()).any(|v|v==b"SECRET fixture"));
                assert!(RelDb::open_encrypted(&src,PW,None).is_err());assert!(RelDb::open_encrypted_journaled(&src,PW,None).is_err());
                assert!(inspect(&src,PW,None).is_err());
                let r=inspect_relational(&src,PW,None).unwrap();
                assert_eq!((r.previous_generation,r.intended_generation,r.tables,r.records,r.state),(previous,previous+1,1,2,state));
                let dest=d.path().join("recover.atomdb");
                assert!(recover_relational(&src,&dest,previous,PW,None,DEST,None).is_err());assert!(!dest.exists());
                let copy=recover_relational(&src,&dest,previous+1,PW,None,DEST,None).unwrap();assert_eq!((copy.copy.tables,copy.copy.records),(1,2));
                let mut db=RelDb::open_encrypted(&dest,DEST,None).unwrap();assert_eq!(db.check().unwrap(),(1,2));
                assert_eq!(db.get("words",1).unwrap().unwrap().values,vec![Value::Text("မြန်မာ SECRET fixture".into()),Value::Integer(9)]);
                assert_eq!(db.get("words",2).unwrap().unwrap().values,vec![Value::Text("new row".into()),Value::Integer(2)]);
                assert!(sql::execute_script(&mut db,"INSERT INTO words VALUES(3,'duplicate',9);",|_|Ok(())).is_err());drop(db);
                assert_eq!(fs::read(&src).unwrap(),old);assert_eq!(fs::read(&wal).unwrap(),intent);
                assert!(recover_relational(&src,&dest,previous+1,PW,None,DEST,None).is_err());
                let mut corrupt=intent.clone();let last=corrupt.len()-1;corrupt[last]^=1;fs::write(&wal,&corrupt).unwrap();assert!(inspect_relational(&src,PW,None).is_err());
            }else{
                assert!(!wal.exists());let mut db=RelDb::open_encrypted_journaled(&src,PW,None).unwrap();assert_eq!(db.check().unwrap(),(1,1));
                assert_eq!(db.get("words",1).unwrap().unwrap().values,vec![Value::Text("base".into()),Value::Integer(1)]);
            }
        }
    }
    #[test]
    fn relational_journal_clean_commits_and_rollbacks_no_sidecar(){
        let d=tempfile::tempdir().unwrap();let src=d.path().join("db.atomdb");base(&src);
        let mut db=RelDb::open_encrypted_journaled(&src,PW,None).unwrap();
        sql::execute_script(&mut db,"INSERT INTO words VALUES(2,'ok',2);",|_|Ok(())).unwrap();
        assert!(!sidecar_path(&src).unwrap().exists());let generation=db.stats().unwrap().generation;
        assert!(sql::execute_script(&mut db,"INSERT INTO words VALUES(3,'bad',2);",|_|Ok(())).is_err());
        assert_eq!(db.stats().unwrap().generation,generation);
        assert!(!sidecar_path(&src).unwrap().exists());assert_eq!(db.check().unwrap(),(1,2));
        drop(db);let alias=d.path().join("alias.atomdb");fs::hard_link(&src,&alias).unwrap();
        assert!(RelDb::open_encrypted_journaled(&src,PW,None).is_err());
    }
}
