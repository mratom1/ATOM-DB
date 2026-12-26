//! Optional authenticated, append-only Unix AUTH3 activation state.
//! Fixed bounded records are published without clobbering a prior epoch.
//! A process can refuse historical verifier stores even after restart. An
//! independently retained exact checkpoint is required to detect suffix
//! rollback or branch substitution by someone able to replay the directory.
use super::{Users,Role,Error,Result};
use aws_lc_rs::hmac;
use std::{collections::BTreeSet,fs::{self,DirBuilder,File,OpenOptions},io::{Read,Write},path::{Path,PathBuf},
    os::unix::fs::{DirBuilderExt,OpenOptionsExt,MetadataExt,PermissionsExt}};
use zeroize::Zeroizing;

const MAGIC:&[u8;8]=b"ATACJR01";
const CHECKPOINT_MAGIC:&[u8;8]=b"ATACCP01";
const LOCK:&str="ACCOUNT.LOCK";
const STAGING_PREFIX:&str=".atom-auth-stage-";
const MAX_STAGING:usize=1024;
pub(super) const MAX_PREVIOUS_CONFIGURATIONS:usize=65_536;
pub(super) const MAX_RETIRED_KEYS:usize=65_536;
const MAX_EPOCH:u64=(MAX_PREVIOUS_CONFIGURATIONS as u64)+1;
const MAX_DELTA:usize=super::MAX_USERS;
const PREFIX_BYTES:usize=8+16+16+8+32+32+4;
const MAX_RECORD_BYTES:usize=PREFIX_BYTES+32*MAX_DELTA+32;
pub const ACCOUNT_ACTIVATION_CHECKPOINT_BYTES:usize=8+16+16+8+32+32;

/// Retain this exact checkpoint in independently trusted monotonic storage.
/// A later journal is accepted only if its authenticated chain contains
/// exactly this record at this epoch (not simply an equal or larger number).
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct AccountActivationCheckpoint{
    pub journal_identity:[u8;16],
    pub database_identity:[u8;16],
    pub epoch:u64,
    pub fingerprint:[u8;32],
    pub record_tag:[u8;32],
}
impl AccountActivationCheckpoint{
    pub fn to_bytes(self)->[u8;ACCOUNT_ACTIVATION_CHECKPOINT_BYTES]{
        let mut b=[0u8;ACCOUNT_ACTIVATION_CHECKPOINT_BYTES];
        b[..8].copy_from_slice(CHECKPOINT_MAGIC);b[8..24].copy_from_slice(&self.journal_identity);
        b[24..40].copy_from_slice(&self.database_identity);b[40..48].copy_from_slice(&self.epoch.to_be_bytes());
        b[48..80].copy_from_slice(&self.fingerprint);b[80..112].copy_from_slice(&self.record_tag);b
    }
    pub fn from_bytes(b:&[u8])->Result<Self>{
        if b.len()!=ACCOUNT_ACTIVATION_CHECKPOINT_BYTES||&b[..8]!=CHECKPOINT_MAGIC{
            return Err(Error::Invalid("invalid AUTH3 activation checkpoint format"));
        }
        let c=Self{journal_identity:b[8..24].try_into().unwrap(),database_identity:b[24..40].try_into().unwrap(),
            epoch:u64::from_be_bytes(b[40..48].try_into().unwrap()),fingerprint:b[48..80].try_into().unwrap(),record_tag:b[80..112].try_into().unwrap()};
        validate_checkpoint(&c)?;Ok(c)
    }
}
fn validate_checkpoint(c:&AccountActivationCheckpoint)->Result<()>{
    if c.journal_identity==[0;16]||c.database_identity==[0;16]||!(1..=MAX_EPOCH).contains(&c.epoch){
        return Err(Error::Invalid("invalid AUTH3 activation checkpoint identity/epoch"));
    }
    Ok(())
}
struct Record{
    checkpoint:AccountActivationCheckpoint,
    previous_tag:[u8;32],
    retired:BTreeSet<[u8;32]>,
}
fn key_policy(key:&[u8;32])->Result<()>{
    if key==&[0;32]{return Err(Error::Invalid("independent nonzero AUTH3 management key required"));}
    Ok(())
}
fn encode(c:AccountActivationCheckpoint,previous_tag:[u8;32],retired:&BTreeSet<[u8;32]>,key:&[u8;32])->Result<(Vec<u8>,AccountActivationCheckpoint)>{
    validate_checkpoint(&c)?;
    if retired.len()>MAX_DELTA{return Err(Error::Invalid("AUTH3 activation retirement delta bound"));}
    let mut b=Vec::with_capacity(PREFIX_BYTES+32*retired.len()+32);
    b.extend_from_slice(MAGIC);b.extend_from_slice(&c.journal_identity);b.extend_from_slice(&c.database_identity);
    b.extend_from_slice(&c.epoch.to_be_bytes());b.extend_from_slice(&c.fingerprint);b.extend_from_slice(&previous_tag);
    b.extend_from_slice(&(retired.len()as u32).to_be_bytes());for hash in retired{b.extend_from_slice(hash);}
    let mac=hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256,key),&b);
    let record_tag:[u8;32]=mac.as_ref().try_into().unwrap();b.extend_from_slice(&record_tag);
    Ok((b,AccountActivationCheckpoint{record_tag,..c}))
}
fn decode(b:&[u8],key:&[u8;32])->Result<Record>{
    if !(PREFIX_BYTES+32..=MAX_RECORD_BYTES).contains(&b.len())||&b[..8]!=MAGIC{
        return Err(Error::Corrupt("AUTH3 activation record format/length"));
    }
    let tag_offset=b.len()-32;
    hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256,key),&b[..tag_offset],&b[tag_offset..])
        .map_err(|_|Error::Corrupt("AUTH3 activation record authentication failed"))?;
    let c=AccountActivationCheckpoint{journal_identity:b[8..24].try_into().unwrap(),database_identity:b[24..40].try_into().unwrap(),
        epoch:u64::from_be_bytes(b[40..48].try_into().unwrap()),fingerprint:b[48..80].try_into().unwrap(),record_tag:b[tag_offset..].try_into().unwrap()};
    validate_checkpoint(&c)?;
    let count=u32::from_be_bytes(b[112..116].try_into().unwrap())as usize;
    if count>MAX_DELTA||tag_offset!=PREFIX_BYTES+32*count{return Err(Error::Corrupt("AUTH3 activation retirement delta length"));}
    let mut retired=BTreeSet::new();let mut prior:Option<[u8;32]>=None;
    for piece in b[PREFIX_BYTES..tag_offset].chunks_exact(32){
        let hash:[u8;32]=piece.try_into().unwrap();
        if prior.is_some_and(|p|p>=hash)||!retired.insert(hash){return Err(Error::Corrupt("AUTH3 activation retirement delta order"));}
        prior=Some(hash);
    }
    Ok(Record{checkpoint:c,previous_tag:b[80..112].try_into().unwrap(),retired})
}
fn directory(path:&Path)->Result<PathBuf>{
    let m=fs::symlink_metadata(path)?;
    if !m.is_dir()||m.file_type().is_symlink()||m.permissions().mode()&0o077!=0{
        return Err(Error::Invalid("AUTH3 activation directory must be private real directory"));
    }
    Ok(fs::canonicalize(path)?)
}
fn private_open(path:&Path,max_len:u64,require_single_link:bool,writable:bool)->Result<File>{
    let m=fs::symlink_metadata(path)?;
    if !m.is_file()||m.file_type().is_symlink()||m.permissions().mode()&0o077!=0||m.len()>max_len||
        require_single_link&&m.nlink()!=1{
        return Err(Error::Invalid("AUTH3 activation file must be private regular bounded file"));
    }
    let f=OpenOptions::new().read(true).write(writable).open(path)?;
    let opened=f.metadata()?;
    if !opened.is_file()||opened.permissions().mode()&0o077!=0||opened.len()>max_len||
        (m.dev(),m.ino())!=(opened.dev(),opened.ino())||require_single_link&&opened.nlink()!=1{
        return Err(Error::Invalid("AUTH3 activation file changed during open"));
    }
    Ok(f)
}
fn dirsync(path:&Path)->Result<()>{File::open(path)?.sync_all()?;Ok(())}
fn lock_directory(path:&Path,create:bool)->Result<File>{
    let p=path.join(LOCK);
    let lock=if create{OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(p)?}
        else{private_open(&p,0,true,true)?};
    crate::lock_file(&lock)?;
    Ok(lock)
}
fn record_path(dir:&Path,epoch:u64)->PathBuf{dir.join(format!("epoch-{epoch:020}.auth3"))}
fn read_record(dir:&Path,epoch:u64,key:&[u8;32])->Result<Record>{
    let mut b=Vec::new();
    // persist_noclobber's hard-link fallback can leave a private staging alias
    // on abrupt exit; record integrity is MAC verified regardless of nlink.
    private_open(&record_path(dir,epoch),MAX_RECORD_BYTES as u64,false,false)?.take(MAX_RECORD_BYTES as u64+1).read_to_end(&mut b)?;
    decode(&b,key)
}
fn scan_records(dir:&Path,key:&[u8;32],minimum:Option<AccountActivationCheckpoint>)->Result<(AccountActivationCheckpoint,BTreeSet<[u8;32]>,BTreeSet<[u8;32]>)>{
    if let Some(c)=minimum{validate_checkpoint(&c)?;}
    let mut epochs=BTreeSet::new();let mut staging=0usize;
    for entry in fs::read_dir(dir)?{
        let entry=entry?;let name=entry.file_name();
        let name=name.to_str().ok_or(Error::Corrupt("non-UTF8 AUTH3 activation filename"))?;
        if name==LOCK{continue;}
        if name.starts_with(STAGING_PREFIX){
            staging+=1;if staging>MAX_STAGING{return Err(Error::Corrupt("AUTH3 activation staging file bound"));}
            private_open(&entry.path(),MAX_RECORD_BYTES as u64,false,false)?;
            continue; // unpublished orphan, never authoritative
        }
        let digits=name.strip_prefix("epoch-").and_then(|s|s.strip_suffix(".auth3"))
            .filter(|s|s.len()==20&&s.bytes().all(|b|b.is_ascii_digit())).ok_or(Error::Corrupt("unexpected AUTH3 activation directory entry"))?;
        let epoch=digits.parse::<u64>().map_err(|_|Error::Corrupt("AUTH3 activation epoch filename"))?;
        if !(1..=MAX_EPOCH).contains(&epoch)||!epochs.insert(epoch){return Err(Error::Corrupt("invalid/duplicate AUTH3 activation epoch"));}
    }
    if epochs.is_empty(){return Err(Error::Corrupt("no authenticated AUTH3 activation record"));}
    let mut head:Option<AccountActivationCheckpoint>=None;
    let mut previous=BTreeSet::new();let mut retired_keys=BTreeSet::new();let mut minimum_seen=minimum.is_none();
    for (i,epoch) in epochs.into_iter().enumerate(){
        if epoch!=(i as u64)+1{return Err(Error::Corrupt("gap in AUTH3 activation journal"));}
        let r=read_record(dir,epoch,key)?;
        if r.checkpoint.epoch!=epoch{return Err(Error::Corrupt("AUTH3 activation epoch/path mismatch"));}
        if let Some(old)=head{
            if r.checkpoint.database_identity!=old.database_identity||r.checkpoint.journal_identity!=old.journal_identity||r.previous_tag!=old.record_tag{
                return Err(Error::Corrupt("AUTH3 activation chain mismatch"));
            }
            previous.insert(old.fingerprint);
            if previous.contains(&r.checkpoint.fingerprint){return Err(Error::Corrupt("AUTH3 activation configuration replay"));}
        }else if r.previous_tag!=[0;32]||!r.retired.is_empty(){return Err(Error::Corrupt("AUTH3 activation initial record"));}
        for key_hash in r.retired{
            if retired_keys.len()>=MAX_RETIRED_KEYS||!retired_keys.insert(key_hash){return Err(Error::Corrupt("AUTH3 activation retired key history"));}
        }
        if minimum.is_some_and(|c|c.epoch==epoch){
            if minimum!=Some(r.checkpoint){return Err(Error::Invalid("externally trusted AUTH3 checkpoint mismatch"));}
            minimum_seen=true;
        }
        head=Some(r.checkpoint);
    }
    if !minimum_seen{return Err(Error::Invalid("AUTH3 activation journal older than trusted checkpoint"));}
    Ok((head.unwrap(),previous,retired_keys))
}
pub(super) enum PersistError{Before(Error),Uncertain}
impl From<Error> for PersistError{fn from(e:Error)->Self{Self::Before(e)}}
fn publish(dir:&Path,epoch:u64,b:&[u8])->std::result::Result<(),PersistError>{
    let mut tmp=tempfile::Builder::new().prefix(STAGING_PREFIX).tempfile_in(dir).map_err(Error::Io)?;
    tmp.write_all(b).map_err(Error::Io)?;tmp.as_file().sync_all().map_err(Error::Io)?;
    #[cfg(test)]{
        match std::env::var("ATOMDB_TEST_AUTH_ACTIVATION_FAULT").as_deref(){
            Ok("crash_before_publish")=>std::process::exit(91),
            Ok("fail_before_publish")=>return Err(PersistError::Before(Error::Invalid("injected AUTH3 prepublication failure"))),
            _=>(),
        }
    }
    // A failure attempting no-clobber publication or subsequent directory
    // sync is conservative uncertainty; callers must never resume old auth.
    tmp.persist_noclobber(record_path(dir,epoch)).map_err(|_|PersistError::Uncertain)?;
    #[cfg(test)]{
        match std::env::var("ATOMDB_TEST_AUTH_ACTIVATION_FAULT").as_deref(){
            Ok("crash_after_publish")=>std::process::exit(92),
            Ok("fail_after_publish")=>return Err(PersistError::Uncertain),
            _=>(),
        }
    }
    dirsync(dir).map_err(|_|PersistError::Uncertain)
}
/// Initialize an independent private activation directory from the exact
/// staged AUTH3 store. No existing directory or verifier file is overwritten.
pub fn create_account_activation_journal(dir:impl AsRef<Path>,users_file:impl AsRef<Path>,management_key:&[u8;32])->Result<AccountActivationCheckpoint>{
    key_policy(management_key)?;
    let users=Users::load(users_file)?;users.validate_key_store(true)?;
    if !users.users.values().any(|u|u.role==Role::Admin){return Err(Error::Invalid("AUTH3 activation requires an administrator"));}
    let id=users.db_identity.ok_or(Error::Invalid("strict AUTH3 database pin required"))?;
    let fp=users.configuration_fingerprint()?;
    let mut journal_id=[0u8;16];getrandom::getrandom(&mut journal_id).map_err(|_|Error::Invalid("secure randomness unavailable"))?;
    let initial=AccountActivationCheckpoint{journal_identity:journal_id,database_identity:id,epoch:1,fingerprint:fp,record_tag:[0;32]};
    let (bytes,c)=encode(initial,[0;32],&BTreeSet::new(),management_key)?;
    DirBuilder::new().mode(0o700).create(dir.as_ref())?;
    let dir=directory(dir.as_ref())?;
    dirsync(crate::backup::parent_of(&dir))?;
    let _lock=lock_directory(&dir,true)?;dirsync(&dir)?;
    publish(&dir,1,&bytes).map_err(|e|match e{PersistError::Before(e)=>e,PersistError::Uncertain=>Error::Poisoned})?;
    Ok(c)
}
/// Read/verify the exact authoritative head; refuses while a server holds
/// the journal lock. No verifier file contents or credentials are returned.
pub fn inspect_account_activation_journal(dir:impl AsRef<Path>,management_key:&[u8;32],minimum:Option<AccountActivationCheckpoint>)->Result<AccountActivationCheckpoint>{
    key_policy(management_key)?;let dir=directory(dir.as_ref())?;let _lock=lock_directory(&dir,false)?;
    let head=scan_records(&dir,management_key,minimum)?.0;dirsync(&dir)?;Ok(head)
}

pub(super) struct AccountActivationJournal{
    dir:PathBuf,_lock:File,key:Zeroizing<[u8;32]>,head:AccountActivationCheckpoint,
}
pub(super) struct ActivationHistory{
    pub previous:BTreeSet<[u8;32]>,pub retired_keys:BTreeSet<[u8;32]>,
}
impl AccountActivationJournal{
    pub(super) fn open(dir:&Path,key:&[u8;32],minimum:Option<AccountActivationCheckpoint>,users:&Users)->Result<(Self,ActivationHistory)>{
        key_policy(key)?;let dir=directory(dir)?;let lock=lock_directory(&dir,false)?;
        let (head,previous,retired_keys)=scan_records(&dir,key,minimum)?;
        if users.db_identity!=Some(head.database_identity)||users.configuration_fingerprint()?!=head.fingerprint{
            return Err(Error::Invalid("AUTH3 verifier store does not match authoritative activation head"));
        }
        dirsync(&dir)?; // establish durability of any visible post-crash head
        Ok((Self{dir,_lock:lock,key:Zeroizing::new(*key),head},ActivationHistory{previous,retired_keys}))
    }
    pub(super) fn checkpoint(&self)->AccountActivationCheckpoint{self.head}
    pub(super) fn append(&mut self,old_fp:[u8;32],epoch:u64,new_fp:[u8;32],retiring:&BTreeSet<[u8;32]>)->std::result::Result<AccountActivationCheckpoint,PersistError>{
        if self.head.fingerprint!=old_fp||self.head.epoch.checked_add(1)!=Some(epoch){
            return Err(PersistError::Before(Error::Invalid("AUTH3 activation journal head changed")));
        }
        let (bytes,next)=encode(AccountActivationCheckpoint{epoch,fingerprint:new_fp,record_tag:[0;32],..self.head},self.head.record_tag,retiring,&self.key)?;
        publish(&self.dir,epoch,&bytes)?;
        self.head=next;Ok(next)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{Db,pq_identity::OwnerSigningKey,server::{self,Client,Options,Server},snapshot::SharedDb};
    use std::{process::Command,sync::{Arc,atomic::{AtomicBool,Ordering}},thread,time::Duration};
    const KEY:&[u8;32]=&[0x5d;32];
    const DB_PASSWORD:&[u8]=b"fixture native storage password";
    const ADMIN_PASSWORD:&[u8]=b"fixture administrator password";
    const WRITER_PASSWORD:&[u8]=b"fixture writer password";
    fn openssl(args:&[&str]){let out=Command::new("openssl").args(args).output().unwrap();assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));}
    fn certificates_and_keys(root:&Path){
        let ca=root.join("ca.pem");let ca_key=root.join("ca.key");let cert=root.join("server.pem");let private=root.join("server.key");let csr=root.join("server.csr");let ext=root.join("ext");
        let s=|p:&Path|p.to_str().unwrap().to_owned();
        openssl(&["req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=AUTH3 Fault QA CA","-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign,cRLSign","-keyout",&s(&ca_key),"-out",&s(&ca)]);
        openssl(&["req","-newkey","rsa:2048","-nodes","-subj","/CN=localhost","-keyout",&s(&private),"-out",&s(&csr)]);
        fs::write(&ext,"subjectAltName=DNS:localhost\nbasicConstraints=critical,CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n").unwrap();
        openssl(&["x509","-req","-in",&s(&csr),"-CA",&s(&ca),"-CAkey",&s(&ca_key),"-CAcreateserial","-days","1","-extfile",&s(&ext),"-out",&s(&cert)]);
        for n in ["owner","writer"]{openssl(&["genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",&s(&root.join(format!("{n}.der")))]);}
    }
    fn signer(root:&Path,name:&str)->OwnerSigningKey{OwnerSigningKey::from_pkcs8(&fs::read(root.join(format!("{name}.der"))).unwrap()).unwrap()}
    #[test]
    #[ignore="child process fault fixture, run by activation_publication_crash_and_uncertainty"]
    fn activation_fault_child(){
        let Ok(root)=std::env::var("ATOMDB_TEST_AUTH_ACTIVATION_ROOT")else{return};
        let root=Path::new(&root);let dir=PathBuf::from(std::env::var("ATOMDB_TEST_AUTH_ACTIVATION_FIXTURE").unwrap());
        let mode=std::env::var("ATOMDB_TEST_AUTH_ACTIVATION_FAULT").unwrap();
        let db=SharedDb::new(Db::open_encrypted(dir.join("db"),DB_PASSWORD,None).unwrap()).unwrap();
        let id=db.capture_rollback_anchor().unwrap().identity();
        let mut opts=Options::default();opts.require_owner_keys=true;opts.io_timeout=Duration::from_secs(10);
        let mut srv=Server::bind("127.0.0.1:0".parse().unwrap(),db.clone(),Users::load(dir.join("initial")).unwrap(),
            server::tls_config(root.join("server.pem"),root.join("server.key")).unwrap(),dir.join("audit-child"),opts).unwrap();
        let first=srv.enable_durable_account_activation(dir.join("journal"),KEY,None).unwrap();
        let handle=srv.account_reload_handle().unwrap();let addr=srv.local_addr().unwrap();let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();let thread=thread::spawn(move||srv.serve(flag));
        let mut writer=Client::connect(addr,"localhost",root.join("ca.pem"),Duration::from_secs(10)).unwrap();
        assert_eq!(writer.authenticate_with_key("writer",WRITER_PASSWORD,id,&signer(root,"writer")).unwrap().status,server::OK);
        assert_eq!(writer.put(1,b"pre-activation").unwrap().status,server::OK);
        let result=handle.reload_from_file(first.fingerprint,dir.join("revoked"));
        match mode.as_str(){
            "fail_before_publish"=>{
                assert!(result.is_err());assert!(!handle.is_failed_closed());assert_eq!(handle.status().unwrap().epoch,1);
                assert_eq!(writer.put(2,b"old still active after definite failure").unwrap().status,server::OK);
                writer.quit().unwrap();
            }
            "fail_after_publish"=>{
                assert!(matches!(result,Err(Error::Poisoned)));assert!(handle.is_failed_closed());assert!(handle.status().is_err());assert!(handle.durable_checkpoint().is_err());
                assert_eq!(writer.put(2,b"unsafe old write").unwrap().status,server::AUTH_REQUIRED);
                let mut fresh=Client::connect(addr,"localhost",root.join("ca.pem"),Duration::from_secs(10)).unwrap();
                assert!(!fresh.authenticate_with_key("writer",WRITER_PASSWORD,id,&signer(root,"writer")).is_ok_and(|r|r.status==server::OK));
            }
            _=>panic!("crash hook returned to live server"),
        }
        drop(writer);stop.store(true,Ordering::Release);thread.join().unwrap().unwrap();
    }

    #[test]
    fn activation_publication_crash_and_uncertainty(){
        let temp=tempfile::tempdir().unwrap();let root=temp.path();certificates_and_keys(root);
        for mode in ["crash_before_publish","crash_after_publish","fail_before_publish","fail_after_publish"]{
            let dir=root.join(mode);fs::create_dir(&dir).unwrap();
            let id={let db=SharedDb::new(Db::create_encrypted(dir.join("db"),4096,DB_PASSWORD,None).unwrap()).unwrap();db.capture_rollback_anchor().unwrap().identity()};
            let mut users=Users::new().unwrap();users.pin_database_identity(id).unwrap();
            users.add("owner",Role::Admin,ADMIN_PASSWORD).unwrap();users.require_signing_key("owner",&signer(root,"owner").public_key().unwrap()).unwrap();
            users.add("writer",Role::Writer,WRITER_PASSWORD).unwrap();users.require_signing_key("writer",&signer(root,"writer").public_key().unwrap()).unwrap();
            users.save_new(dir.join("initial")).unwrap();
            let first=create_account_activation_journal(dir.join("journal"),dir.join("initial"),KEY).unwrap();
            users.revoke_account_key("writer").unwrap();users.save_new(dir.join("revoked")).unwrap();
            let output=Command::new(std::env::current_exe().unwrap())
                .args(["--ignored","--exact","server::account_activation::tests::activation_fault_child","--nocapture"])
                .env("ATOMDB_TEST_AUTH_ACTIVATION_ROOT",root).env("ATOMDB_TEST_AUTH_ACTIVATION_FIXTURE",&dir).env("ATOMDB_TEST_AUTH_ACTIVATION_FAULT",mode).output().unwrap();
            let code=match mode{"crash_before_publish"=>91,"crash_after_publish"=>92,_=>0};
            assert_eq!(output.status.code(),Some(code),"{mode}: {} {}",String::from_utf8_lossy(&output.stdout),String::from_utf8_lossy(&output.stderr));
            // After-publication process termination/fault can leave a visible
            // valid new head. Inspection syncs its directory before reporting.
            // Before publication only the old head is authoritative; an orphan
            // temp file is ignored, never selected as a newer configuration.
            let head=inspect_account_activation_journal(dir.join("journal"),KEY,Some(first)).unwrap();
            let published=mode.ends_with("after_publish");
            assert_eq!(head.epoch,if published{2}else{1});
            let old=Users::load(dir.join("initial")).unwrap();let new=Users::load(dir.join("revoked")).unwrap();
            if published{
                assert!(AccountActivationJournal::open(&dir.join("journal"),KEY,Some(first),&old).is_err());
                let (opened,history)=AccountActivationJournal::open(&dir.join("journal"),KEY,Some(head),&new).unwrap();
                assert_eq!(opened.checkpoint(),head);assert_eq!(history.previous.len(),1);assert_eq!(history.retired_keys.len(),1);
            }else{
                assert!(AccountActivationJournal::open(&dir.join("journal"),KEY,None,&new).is_err());
                let (opened,_)=AccountActivationJournal::open(&dir.join("journal"),KEY,Some(first),&old).unwrap();assert_eq!(opened.checkpoint(),first);
            }
            let db=SharedDb::new(Db::open_encrypted(dir.join("db"),DB_PASSWORD,None).unwrap()).unwrap();
            assert_eq!(db.get(1).unwrap().unwrap(),b"pre-activation");
            if mode=="fail_before_publish"{assert_eq!(db.get(2).unwrap().unwrap(),b"old still active after definite failure");}
            else{assert!(db.get(2).unwrap().is_none());}
        }
    }
}
