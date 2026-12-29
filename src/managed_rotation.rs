//! Managed on-disk relational database generations. A fresh independent DEK
//! re-encrypts every committed native page before an atomic, authenticated
//! CURRENT manifest switch. Unix only: directory sync and lock requirements
//! are mandatory. The server/clients can retain SharedRelDb clones; all
//! operations are serialized during cutover, not lock-free online rotation.
use crate::{Db,Error,Result,REL_VERSION,HEADER_SLOT,DATA_BASE,encode_header,end_offset,lock_file};
use crate::{encrypted_file::{Backing,random},relational::RelDb,snapshot::SharedRelDb};
use chacha20poly1305::{XChaCha20Poly1305,KeyInit,XNonce,Tag,aead::AeadInPlace};
use std::{fs::{self,File,OpenOptions,DirBuilder},io::{Read,Write,SeekFrom},path::{Path,PathBuf},
    os::unix::fs::{DirBuilderExt,OpenOptionsExt,MetadataExt,PermissionsExt}};
use zeroize::Zeroizing;

const MAGIC:&[u8;8]=b"ATMGDEK1";
const MANIFEST_LEN:usize=104; // magic + 24 nonce + 56 ciphertext + 16 tag
const CURRENT:&str="CURRENT";
const LOCK:&str="MANAGED.LOCK";

const DEFAULT_REKEY_RESERVE_BYTES:u64=64*1024*1024;

/// Additional available bytes required for a new epoch while retaining the
/// old file. The filesystem reports currently available blocks, not a
/// reservation or quota guarantee; later writes can still fail safely.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct RekeyDiskBudget{
    pub candidate_bytes:u64,pub reserve_bytes:u64,pub required_bytes:u64,pub available_bytes:u64,
}
impl RekeyDiskBudget{
    pub fn sufficient(&self)->bool{self.available_bytes>=self.required_bytes}
}
pub(crate) fn disk_budget(parent:&Path,candidate_bytes:u64,reserve_bytes:u64)->Result<RekeyDiskBudget>{
    use std::os::unix::ffi::OsStrExt;
    let path=std::ffi::CString::new(parent.as_os_str().as_bytes()).map_err(|_|Error::Invalid("invalid rekey directory"))?;
    let mut data=std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: NUL-terminated path and writable correctly sized struct.
    if unsafe{libc::statvfs(path.as_ptr(),data.as_mut_ptr())}!=0{return Err(Error::Io(std::io::Error::last_os_error()));}
    let v=unsafe{data.assume_init()};
    let available_u128=(v.f_bavail as u128).checked_mul(v.f_frsize as u128).ok_or(Error::Invalid("filesystem capacity overflow"))?;
    if v.f_frsize==0{return Err(Error::Invalid("unknown filesystem block size"));}
    let available_bytes=u64::try_from(available_u128).map_err(|_|Error::Invalid("filesystem capacity overflow"))?;
    let required_bytes=candidate_bytes.checked_add(reserve_bytes).ok_or(Error::Invalid("rekey budget overflow"))?;
    Ok(RekeyDiskBudget{candidate_bytes,reserve_bytes,required_bytes,available_bytes})
}


/// Externally retained epoch/identity can reject a replayed older manifest.
/// It is not a substitute for an exact externally trusted rollback anchor.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct ManagedCheckpoint{pub identity:[u8;16],pub epoch:u64}
impl ManagedCheckpoint{
    pub fn to_bytes(self)->[u8;24]{
        let mut b=[0;24];b[..16].copy_from_slice(&self.identity);b[16..].copy_from_slice(&self.epoch.to_le_bytes());b
    }
    pub fn from_bytes(b:&[u8])->Result<Self>{
        if b.len()!=24||b[..16]==[0;16]{return Err(Error::Invalid("invalid managed checkpoint format"));}
        Ok(Self{identity:b[..16].try_into().unwrap(),epoch:u64::from_le_bytes(b[16..].try_into().unwrap())})
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Manifest{
    identity:[u8;16],file_id:[u8;16],epoch:u64,data_floor:u64,credential_floor:u64,
}
impl Manifest{
    fn checkpoint(self)->ManagedCheckpoint{ManagedCheckpoint{identity:self.identity,epoch:self.epoch}}
    fn file(self,dir:&Path)->PathBuf{
        let suffix=self.file_id.iter().map(|x|format!("{x:02x}")).collect::<String>();
        dir.join(format!("epoch-{:016x}-{suffix}.atomdb",self.epoch))
    }
    fn body(self)->[u8;56]{
        let mut b=[0;56];b[..16].copy_from_slice(&self.identity);b[16..32].copy_from_slice(&self.file_id);
        b[32..40].copy_from_slice(&self.epoch.to_le_bytes());b[40..48].copy_from_slice(&self.data_floor.to_le_bytes());
        b[48..56].copy_from_slice(&self.credential_floor.to_le_bytes());b
    }
    fn from_body(b:&[u8;56])->Result<Self>{
        let m=Self{identity:b[..16].try_into().unwrap(),file_id:b[16..32].try_into().unwrap(),
            epoch:u64::from_le_bytes(b[32..40].try_into().unwrap()),
            data_floor:u64::from_le_bytes(b[40..48].try_into().unwrap()),
            credential_floor:u64::from_le_bytes(b[48..56].try_into().unwrap())};
        if m.identity==[0;16]||m.file_id==[0;16]||m.data_floor<m.epoch||m.credential_floor<m.epoch{
            return Err(Error::Corrupt("invalid managed manifest bounds"));
        }
        Ok(m)
    }
}
fn policy_key(key:&[u8;32],db_key:Option<&[u8;32]>)->Result<()>{
    if key==&[0;32]||db_key.is_some_and(|k|k==key){return Err(Error::Invalid("independent nonzero management key required"));}
    Ok(())
}
fn cipher(key:&[u8;32])->XChaCha20Poly1305{XChaCha20Poly1305::new_from_slice(key).expect("fixed 32-byte key")}
fn encode(m:Manifest,key:&[u8;32])->Result<[u8;MANIFEST_LEN]>{
    let mut out=[0u8;MANIFEST_LEN];out[..8].copy_from_slice(MAGIC);random(&mut out[8..32])?;
    let (header,last)=out.split_at_mut(32);
    let (body,tag)=last.split_at_mut(56);body.copy_from_slice(&m.body());
    let t=cipher(key).encrypt_in_place_detached(XNonce::from_slice(&header[8..]),MAGIC,body)
        .map_err(|_|Error::Corrupt("managed manifest encryption failed"))?;
    tag.copy_from_slice(&t);Ok(out)
}
fn decode(mut b:[u8;MANIFEST_LEN],key:&[u8;32])->Result<Manifest>{
    if &b[..8]!=MAGIC{return Err(Error::Corrupt("managed manifest format"));}
    let (header,last)=b.split_at_mut(32);let(body,tag)=last.split_at_mut(56);
    cipher(key).decrypt_in_place_detached(XNonce::from_slice(&header[8..]),MAGIC,body,Tag::from_slice(tag))
        .map_err(|_|Error::Corrupt("managed manifest authentication failed"))?;
    Manifest::from_body((&*body).try_into().unwrap())
}
fn private_dir(p:&Path)->Result<PathBuf>{
    let m=fs::symlink_metadata(p)?;
    if !m.is_dir()||m.file_type().is_symlink()||m.permissions().mode()&0o077!=0{
        return Err(Error::Invalid("managed directory must be a private real directory (mode 0700)"));
    }
    Ok(fs::canonicalize(p)?)
}
fn private_regular(p:&Path)->Result<()>{
    let m=fs::symlink_metadata(p)?;
    if !m.is_file()||m.file_type().is_symlink()||m.nlink()!=1||m.permissions().mode()&0o077!=0{
        return Err(Error::Invalid("managed file must be private regular single-link file"));
    }
    Ok(())
}
fn dirsync(dir:&Path)->Result<()>{File::open(dir)?.sync_all()?;Ok(())}
fn get_lock(dir:&Path,create:bool)->Result<File>{
    let p=dir.join(LOCK);
    if !create{private_regular(&p)?;}
    let mut opts=OpenOptions::new();opts.read(true).write(true).mode(0o600);
    if create{opts.create_new(true);}
    let f=opts.open(&p)?;lock_file(&f)?;Ok(f)
}
fn read_current(dir:&Path,key:&[u8;32])->Result<Manifest>{
    let p=dir.join(CURRENT);private_regular(&p)?;
    let mut f=File::open(p)?;
    if f.metadata()?.len()!=MANIFEST_LEN as u64{return Err(Error::Corrupt("managed manifest length"));}
    let mut b=[0;MANIFEST_LEN];f.read_exact(&mut b)?;decode(b,key)
}
fn publish_current(dir:&Path,m:Manifest,key:&[u8;32],initial:bool)->Result<()>{
    let mut tmp=tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&encode(m,key)?)?;tmp.as_file().sync_all()?;
    let dest=dir.join(CURRENT);
    if initial{
        tmp.persist_noclobber(dest).map_err(|e|Error::Io(e.error))?;
    }else{
        private_regular(&dest)?;
        tmp.persist(dest).map_err(|e|Error::Io(e.error))?; // Unix atomic rename
    }
    #[cfg(test)] if !initial{crash_at("after_manifest_rename");}
    dirsync(dir)
}
fn fresh_file_id()->Result<[u8;16]>{let mut v=[0;16];random(&mut v)?;if v==[0;16]{return Err(Error::Invalid("random file identity was zero"));}Ok(v)}
fn verify_manifest_db(db:&RelDb,m:Manifest)->Result<()>{
    let s=db.stats()?;
    let (identity,_)=db.db.file.anchor_metadata(db.db.m.pages)?;
    let c=db.credential_status()?.ok_or(Error::Invalid("managed database requires wrapped DEK"))?;
    if identity!=m.identity||s.generation<m.data_floor||c.generation<m.credential_floor||!c.redundant{
        return Err(Error::Corrupt("managed manifest database identity/generation mismatch"));
    }
    Ok(())
}

/// A live in-process relational owner. Keep this manager alive while using
/// SharedRelDb clones; those clones keep the currently selected DB handle
/// alive. Dropping the manager releases the management lock but the existing
/// file lock still prevents another managed owner from opening that epoch.
pub struct ManagedRelDb{dir:PathBuf,_lock:File,key:Zeroizing<[u8;32]>,current:Manifest,shared:SharedRelDb}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct DekRotationReport{
    pub previous:ManagedCheckpoint,pub current:ManagedCheckpoint,
    pub previous_path:PathBuf,pub active_path:PathBuf,
    pub pages:u64,pub previous_generation:u64,pub generation:u64,
    pub credential_generation:u64,pub physical_bytes:u64,
}
#[derive(Clone,Copy,Debug)]
pub struct ManagedRecoveryInspection{pub checkpoint:ManagedCheckpoint,pub intent:crate::journal::RelJournalInspection}
#[derive(Clone,Debug)]
pub struct ManagedRecoveryReport{pub inspection:ManagedRecoveryInspection,pub rotation:DekRotationReport}
impl ManagedRelDb{
    /// Create a new private directory, rotatable encrypted relational DB and
    /// durable authenticated manifest. Existing destination is never reused.
    pub fn create(dir:impl AsRef<Path>,ps:u32,password:&[u8],db_key:Option<&[u8;32]>,management_key:&[u8;32])->Result<Self>{
        policy_key(management_key,db_key)?;
        if !crate::valid_page_size(ps)||password.is_empty()||password.len()>1024{return Err(Error::Invalid("invalid page size or password"));}
        let p=dir.as_ref();
        DirBuilder::new().mode(0o700).create(p)?;
        let dir=private_dir(p)?;
        dirsync(crate::backup::parent_of(&dir))?;
        let lock=get_lock(&dir,true)?;
        let file_id=fresh_file_id()?;
        let mut m=Manifest{identity:[0;16],file_id,epoch:0,data_floor:0,credential_floor:0};
        let path=m.file(&dir);
        let db=RelDb::create_encrypted_rotatable(&path,ps,password,db_key)?.enable_managed_journal(&path)?;
        m.identity=db.db.file.anchor_metadata(0)?.0;
        verify_manifest_db(&db,m)?;
        dirsync(&dir)?;
        publish_current(&dir,m,management_key,true)?;
        let shared=SharedRelDb::new(db)?;
        Ok(Self{dir,_lock:lock,key:Zeroizing::new(*management_key),current:m,shared})
    }
    /// Adopt an existing encrypted relational database into a new managed
    /// directory with a fresh DEK. The source stays untouched, including its
    /// filename and credentials. Retire it from service explicitly afterward.
    pub fn import_existing(source:impl AsRef<Path>,dir:impl AsRef<Path>,old_password:&[u8],old_key:Option<&[u8;32]>,
        new_password:&[u8],new_key:Option<&[u8;32]>,management_key:&[u8;32])->Result<Self>{
        policy_key(management_key,new_key)?;
        if new_password.is_empty()||new_password.len()>1024{return Err(Error::Invalid("invalid new password"));}
        let mut source=RelDb::open_encrypted(source,old_password,old_key)?;
        let expected=source.check()?;
        let identity=source.db.file.anchor_metadata(source.db.m.pages)?.0;
        let data_floor=source.db.m.generation.checked_add(1).ok_or(Error::Invalid("data generation exhausted"))?;
        let credential_floor=source.credential_status()?.map_or(0,|s|s.generation).checked_add(1).ok_or(Error::Invalid("credential generation exhausted"))?;
        DirBuilder::new().mode(0o700).create(dir.as_ref())?;
        let dir=private_dir(dir.as_ref())?;dirsync(crate::backup::parent_of(&dir))?;
        let lock=get_lock(&dir,true)?;
        let m=Manifest{identity,file_id:fresh_file_id()?,epoch:0,data_floor,credential_floor};
        let p=m.file(&dir);
        let mut target=copy_rekeyed(&mut source.db,&p,m,new_password,new_key,false,DEFAULT_REKEY_RESERVE_BYTES)?;
        if target.check()?!=expected{return Err(Error::Corrupt("managed import exact semantic verification mismatch"));}
        verify_manifest_db(&target,m)?;target.guard_managed_journal()?;
        dirsync(&dir)?;publish_current(&dir,m,management_key,true)?;
        Ok(Self{dir,_lock:lock,key:Zeroizing::new(*management_key),current:m,shared:SharedRelDb::new(target)?})
    }
    /// Open the authenticated current path; never fall back to an earlier epoch.
    pub fn open(dir:impl AsRef<Path>,password:&[u8],db_key:Option<&[u8;32]>,management_key:&[u8;32])->Result<Self>{
        Self::open_with_checkpoint(dir,password,db_key,management_key,None)
    }
    /// A checkpoint from independently trusted storage rejects old manifest
    /// epochs and substituted database identities. Exact ciphertext rollback
    /// checking remains available on SharedRelDb via rollback anchors.
    pub fn open_with_checkpoint(dir:impl AsRef<Path>,password:&[u8],db_key:Option<&[u8;32]>,management_key:&[u8;32],minimum:Option<ManagedCheckpoint>)->Result<Self>{
        policy_key(management_key,db_key)?;
        let dir=private_dir(dir.as_ref())?;
        let lock=get_lock(&dir,false)?;
        let m=read_current(&dir,management_key)?;
        if minimum.is_some_and(|c|c.identity!=m.identity||c.epoch>m.epoch){
            return Err(Error::Corrupt("managed checkpoint replay or identity mismatch"));
        }
        let p=m.file(&dir);private_regular(&p)?;
        let db=RelDb::open_encrypted_journaled(&p,password,db_key)?;
        verify_manifest_db(&db,m)?;
        Ok(Self{dir,_lock:lock,key:Zeroizing::new(*management_key),current:m,shared:SharedRelDb::new(db)?})
    }
    /// Inspect the authenticated intended commit when regular managed open is
    /// fail-closed due to a pending journal. No source or manifest writes.
    pub fn inspect_pending(dir:impl AsRef<Path>,password:&[u8],db_key:Option<&[u8;32]>,management_key:&[u8;32])->Result<ManagedRecoveryInspection>{
        policy_key(management_key,db_key)?;
        let dir=private_dir(dir.as_ref())?;let _lock=get_lock(&dir,false)?;
        let m=read_current(&dir,management_key)?;
        let p=m.file(&dir);private_regular(&p)?;
        let (db,intent)=crate::journal::selected_relational(&p,password,db_key)?;
        validate_recovery_source(&db,m)?;
        Ok(ManagedRecoveryInspection{checkpoint:m.checkpoint(),intent})
    }
    /// Explicitly recover only an authenticated pending journal's intended
    /// generation into a fresh-DEK managed epoch. Retain original DB and WAL
    /// byte-for-byte. Caller must supply exact inspected identity/epoch and
    /// intended generation; refuse stale or changed manifests.
    pub fn recover_pending(dir:impl AsRef<Path>,expected:ManagedCheckpoint,intended_generation:u64,
        password:&[u8],db_key:Option<&[u8;32]>,management_key:&[u8;32],new_password:&[u8],new_db_key:Option<&[u8;32]>)
        ->Result<ManagedRecoveryReport>{
        policy_key(management_key,db_key)?;policy_key(management_key,new_db_key)?;
        if new_password.is_empty()||new_password.len()>1024{return Err(Error::Invalid("invalid recovery password"));}
        let dir=private_dir(dir.as_ref())?;let _lock=get_lock(&dir,false)?;
        let old=read_current(&dir,management_key)?;
        if old.checkpoint()!=expected{return Err(Error::Invalid("managed recovery identity/epoch changed"));}
        let p=old.file(&dir);private_regular(&p)?;
        let (mut db,intent)=crate::journal::selected_relational(&p,password,db_key)?;
        crate::journal::ensure_no_association(&p)?;
        validate_recovery_source(&db,old)?;
        if intent.intended_generation!=intended_generation{return Err(Error::Invalid("managed recovery intended generation mismatch"));}
        let data_floor=intended_generation.checked_add(1).ok_or(Error::Invalid("recovery data generation exhausted"))?;
        let credential_floor=db.credential_status()?.ok_or(Error::Invalid("missing managed credential status"))?.generation.checked_add(1).ok_or(Error::Invalid("recovery credential generation exhausted"))?;
        let epoch=old.epoch.checked_add(1).ok_or(Error::Invalid("managed recovery epoch exhausted"))?;
        let m=Manifest{epoch,identity:old.identity,file_id:fresh_file_id()?,data_floor,credential_floor};
        let destination=m.file(&dir);
        let mut candidate=copy_rekeyed(&mut db.db,&destination,m,new_password,new_db_key,true,DEFAULT_REKEY_RESERVE_BYTES)?;
        if candidate.check()?!=(intent.tables,intent.records){return Err(Error::Corrupt("managed recovery row count mismatch"));}
        verify_manifest_db(&candidate,m)?;candidate.guard_managed_journal()?;dirsync(&dir)?;
        let report=DekRotationReport{previous:old.checkpoint(),current:m.checkpoint(),previous_path:p,
            active_path:destination,pages:candidate.db.m.pages,previous_generation:intended_generation,
            generation:data_floor,credential_generation:credential_floor,physical_bytes:candidate.stats()?.physical_file_bytes};
        // No open mutable source exists. If publication errors, the manager
        // must explicitly inspect the authenticated manifest on restart.
        publish_current(&dir,m,management_key,false)?;
        Ok(ManagedRecoveryReport{inspection:ManagedRecoveryInspection{checkpoint:old.checkpoint(),intent},rotation:report})
    }
    pub fn shared(&self)->SharedRelDb{self.shared.clone()}
    pub fn checkpoint(&self)->ManagedCheckpoint{self.current.checkpoint()}
    pub fn active_path(&self)->PathBuf{self.current.file(&self.dir)}

    /// Actual DEK change. Quiesce I/O under the shared DB lock, rewrite all
    /// committed native pages (including historical COW versions) with a
    /// randomly generated independent DEK, authenticate and compare every
    /// byte after reopening, then publish CURRENT by atomic rename+dirsync.
    /// Old ciphertext remains untouched in its old epoch file. Any failure
    /// of CURRENT publication poisons the live handle to prevent writes to
    /// an uncertain epoch; reopen explicitly using the authenticated pointer.
    pub fn rotation_disk_budget(&self,reserve_bytes:u64)->Result<RekeyDiskBudget>{
        self.shared.managed_access(|db|{
            let bytes=db.db.file.journal_boundary(db.db.m.pages)?;
            disk_budget(&self.dir,bytes,reserve_bytes)
        })
    }
    pub fn rotate_data_key(&mut self,new_password:&[u8],new_db_key:Option<&[u8;32]>)->Result<DekRotationReport>{
        self.rotate_data_key_with_reserve(new_password,new_db_key,DEFAULT_REKEY_RESERVE_BYTES)
    }
    pub fn rotate_data_key_with_reserve(&mut self,new_password:&[u8],new_db_key:Option<&[u8;32]>,reserve_bytes:u64)->Result<DekRotationReport>{
        policy_key(&self.key,new_db_key)?;
        if new_password.is_empty()||new_password.len()>1024{return Err(Error::Invalid("invalid replacement password"));}
        let old=self.current;
        let epoch=old.epoch.checked_add(1).ok_or(Error::Invalid("managed epoch exhausted"))?;
        let file_id=fresh_file_id()?;
        let dir=&self.dir;let key=&self.key;
        let result=self.shared.managed_access(|db|{
            crate::journal::ensure_no_association(&old.file(dir))?;
            verify_manifest_db(db,old)?;
            db.guard_managed_journal()?;
            if read_current(dir,key)?!=old{return Err(Error::Corrupt("managed manifest changed outside locked owner"));}
            let budget=disk_budget(dir,db.db.file.journal_boundary(db.db.m.pages)?,reserve_bytes)?;
            if !budget.sufficient(){return Err(Error::Invalid("insufficient free disk for fresh DEK epoch and reserve"));}
            let expected=db.check()?;
            let previous_generation=db.db.m.generation;
            let generation=previous_generation.checked_add(1).ok_or(Error::Invalid("data generation exhausted"))?;
            let credential_generation=db.credential_status()?.ok_or(Error::Invalid("missing DEK envelope"))?.generation.checked_add(1).ok_or(Error::Invalid("credential generation exhausted"))?;
            let m=Manifest{identity:old.identity,file_id,epoch,data_floor:generation,credential_floor:credential_generation};
            let destination=m.file(dir);
            let mut candidate=copy_rekeyed(&mut db.db,&destination,m,new_password,new_db_key,false,reserve_bytes)?;
            if candidate.check()?!=expected{return Err(Error::Corrupt("managed target semantic verification mismatch"));}
            verify_manifest_db(&candidate,m)?;
            candidate.guard_managed_journal()?;
            dirsync(dir)?; // candidate file must be durable before pointer switch
            let report=DekRotationReport{previous:old.checkpoint(),current:m.checkpoint(),previous_path:old.file(dir),
                active_path:destination,pages:candidate.db.m.pages,previous_generation,generation,credential_generation,
                physical_bytes:candidate.stats()?.physical_file_bytes};
            #[cfg(test)] crash_at("before_manifest_rename");
            // Any publication error is ambiguous if rename succeeded. Never
            // permit continued in-process mutations of the former active file.
            db.db.poisoned=true;
            publish_current(dir,m,key,false)?;
            #[cfg(test)] crash_at("after_manifest_sync");
            *db=candidate;
            Ok((m,report))
        })?;
        self.current=result.0;Ok(result.1)
    }
}

fn validate_recovery_source(db:&RelDb,m:Manifest)->Result<()>{
    let s=db.stats()?;
    let c=db.credential_status()?.ok_or(Error::Invalid("managed recovery requires wrapped DEK"))?;
    if db.db.file.managed_identity()?!=m.identity||s.generation<m.data_floor||c.generation<m.credential_floor||!c.redundant||
        !db.db.file.recovery_read_only()||!s.header_degraded{
        return Err(Error::Corrupt("managed recovery manifest/source mismatch"));
    }
    Ok(())
}
fn logical_copy_read(source:&mut Db,meta:crate::Meta,updated:crate::Meta,pos:u64,buf:&mut [u8],recovery:bool)->Result<()>{
    if recovery&&pos<DATA_BASE{
        // An authenticated journal provides exact intended Meta even if the
        // latest physical superblock was torn. Never copy an unauthenticated
        // old superblock. New file contains intended and intended+1 headers.
        let header=if pos==(updated.generation%2)*HEADER_SLOT{updated}else{meta};
        buf.copy_from_slice(&encode_header(header));return Ok(());
    }
    source.file.seek(SeekFrom::Start(pos))?;source.file.read_exact(buf)?;
    if pos==(updated.generation%2)*HEADER_SLOT{buf.copy_from_slice(&encode_header(updated));}
    Ok(())
}
fn copy_rekeyed(source:&mut Db,dest:&Path,m:Manifest,password:&[u8],key:Option<&[u8;32]>,recovery:bool,reserve_bytes:u64)->Result<RelDb>{
    source.usable()?;
    if source.m.version!=REL_VERSION||source.header_degraded!=recovery||source.file.recovery_read_only()!=recovery{return Err(Error::Corrupt("invalid managed source state"));}
    crate::backup::require_new(dest)?;
    let stats=source.stats()?;
    let meta=source.m;let mut updated=meta;updated.generation=m.data_floor;
    let len=end_offset(meta.pages,meta.ps)?;
    if stats.committed_bytes!=len{return Err(Error::Corrupt("managed source length mismatch"));}
    let parent=crate::backup::parent_of(dest);
    let budget=disk_budget(parent,source.file.journal_boundary(meta.pages)?,reserve_bytes)?;
    if !budget.sufficient(){return Err(Error::Invalid("insufficient free disk for fresh DEK epoch and reserve"));}
    let temp=tempfile::NamedTempFile::new_in(parent)?;
    let temp_path=temp.into_temp_path();
    let f=OpenOptions::new().read(true).write(true).open(&temp_path)?;
    let mut target=Backing::init_rekeyed(f,REL_VERSION,meta.ps,m.identity,m.credential_floor,password,key)?;
    let mut buf=Zeroizing::new(vec![0u8;meta.ps.max(HEADER_SLOT as u32)as usize]);
    let mut pos=0u64;
    while pos<len{
        let size=if pos<DATA_BASE{HEADER_SLOT as usize}else{meta.ps as usize};
        logical_copy_read(source,meta,updated,pos,&mut buf[..size],recovery)?;
        target.seek(SeekFrom::Start(pos))?;target.write_all(&buf[..size])?;
        pos=pos.checked_add(size as u64).ok_or(Error::Corrupt("managed copy size overflow"))?;
    }
    target.sync_all()?;drop(target);
    // Reopen persisted staging, authenticate both envelope slots and every
    // data frame again; compare against source instead of trusting RAM/cache.
    let mut target=Db::open_encrypted_mode(&temp_path,REL_VERSION,password,key)?;
    if target.m!=updated||target.stats()?.committed_bytes!=len{return Err(Error::Corrupt("managed rekey metadata mismatch"));}
    let mut other=Zeroizing::new(vec![0u8;buf.len()]);let mut pos=0u64;
    while pos<len{
        let size=if pos<DATA_BASE{HEADER_SLOT as usize}else{meta.ps as usize};
        logical_copy_read(source,meta,updated,pos,&mut buf[..size],recovery)?;
        target.file.seek(SeekFrom::Start(pos))?;target.file.read_exact(&mut other[..size])?;
        if buf[..size]!=other[..size]{return Err(Error::Corrupt("managed rekey byte verification mismatch"));}
        pos=pos.checked_add(size as u64).ok_or(Error::Corrupt("managed verification size overflow"))?;
    }
    // Retain source configured bounds; target cache starts empty.
    target.cache_pages=source.cache_pages;target.dirty_budget_pages=source.dirty_budget_pages;
    let target=RelDb::from_db(target)?;
    crate::backup::publish(temp_path,dest)?; // keep target OS lock across rename
    target.enable_managed_journal(dest)
}

#[cfg(test)]
fn crash_at(stage:&str){if std::env::var("ATOMDB_MANAGED_CRASH_STAGE").as_deref()==Ok(stage){std::process::abort();}}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::relational::{Row,Value};
    use crate::sql::Event;
    use std::process::Command;
    const OLD:&[u8]=b"managed old fixture";
    const NEW:&[u8]=b"managed new fixture";
    const MG:[u8;32]=[91;32];
    const EXTERNAL:[u8;32]=[88;32];

    fn seed(db:&SharedRelDb){
        db.sql("CREATE TABLE parent(id UNSIGNED PRIMARY KEY, name TEXT NOT NULL); CREATE TABLE child(id UNSIGNED PRIMARY KEY, pid UNSIGNED NOT NULL REFERENCES parent(id), label TEXT); INSERT INTO parent VALUES(1,'မြန်မာ'); INSERT INTO child VALUES(1,1,'old'); CREATE UNIQUE INDEX ix_label ON child(label);",|_|Ok(())).unwrap();
    }
    #[test]
    fn insufficient_disk_reserve_refuses_epoch_before_publication(){
        let temp=tempfile::tempdir().unwrap();let root=temp.path().join("managed");
        let mut manager=ManagedRelDb::create(&root,4096,OLD,None,&MG).unwrap();
        let db=manager.shared();seed(&db);
        let active=manager.active_path();
        let current=manager.checkpoint();
        let before=fs::read(&active).unwrap();
        let files=fs::read_dir(&root).unwrap().count();
        let measured=manager.rotation_disk_budget(0).unwrap();
        assert!(measured.candidate_bytes>0);
        assert_eq!(measured.required_bytes,measured.candidate_bytes);
        assert!(manager.rotate_data_key_with_reserve(NEW,None,measured.available_bytes.saturating_add(1)).is_err());
        assert_eq!(manager.checkpoint(),current);
        assert_eq!(manager.active_path(),active);
        assert_eq!(fs::read(&active).unwrap(),before);
        assert_eq!(fs::read_dir(&root).unwrap().count(),files);
        assert_eq!(db.get("parent",1).unwrap().unwrap().values[0],Value::Text("မြန်မာ".into()));
        let r=manager.rotate_data_key(NEW,None).unwrap();
        assert_eq!(r.current.epoch,1);
        assert_eq!(fs::read(&active).unwrap(),before);
    }
    #[test]
    fn actual_new_dek_identity_preserved_snapshot_write_conflict_and_reopen(){
        let temp=tempfile::tempdir().unwrap();let root=temp.path().join("managed");
        let mut manager=ManagedRelDb::create(&root,4096,OLD,None,&MG).unwrap();
        assert!(ManagedRelDb::open(&root,OLD,None,&MG).is_err());
        let db=manager.shared();seed(&db);let snap=db.snapshot().unwrap();
        db.sql("UPDATE child SET label='new' WHERE id=1;",|_|Ok(())).unwrap();
        let previous=manager.active_path();let before=fs::read(&previous).unwrap();
        let old_anchor=db.capture_rollback_anchor().unwrap();
        let old_journal=db.managed_access(|r|r.db.file.seal_journal(b"old key witness")).unwrap();
        let before_dek=crate::rotatable_envelope::open_envelope(before[..4096].try_into().unwrap(),OLD,None).unwrap().1.dek;
        let report=manager.rotate_data_key(NEW,Some(&EXTERNAL)).unwrap();
        assert_eq!(report.current.epoch,1);assert_eq!(report.current.identity,report.previous.identity);
        assert_eq!(report.generation,report.previous_generation+1);
        assert_eq!(report.previous_path,previous);assert_eq!(report.active_path,manager.active_path());
        assert_eq!(fs::read(&previous).unwrap(),before);
        let after=fs::read(&report.active_path).unwrap();
        let after_dek=crate::rotatable_envelope::open_envelope(after[..4096].try_into().unwrap(),NEW,Some(&EXTERNAL)).unwrap().1.dek;
        assert_ne!(*before_dek,*after_dek);assert_ne!(&before[4096..],&after[4096..]);
        assert!(db.managed_access(|r|r.db.file.open_journal(&old_journal,b"old key witness".len())).is_err());
        assert!(db.verify_rollback_anchor(&old_anchor).is_err());
        assert_eq!(snap.get("child",1).unwrap().unwrap().values[1],Value::Text("old".into()));
        assert_eq!(db.get("child",1).unwrap().unwrap().values[1],Value::Text("new".into()));
        assert!(snap.commit_if_current::<()>(|_|panic!("stale optimistic write called")).unwrap().is_none());
        db.write(|tx|tx.insert("child",Row{id:2,values:vec![Value::Unsigned(1),Value::Text("next".into())]})).unwrap();
        assert_eq!(db.check().unwrap(),(2,3));
        let checkpoint=manager.checkpoint();let anchor=db.capture_rollback_anchor().unwrap();
        drop(snap);drop(db);drop(manager);
        assert!(ManagedRelDb::open(&root,OLD,None,&MG).is_err());
        assert!(ManagedRelDb::open(&root,NEW,Some(&EXTERNAL),&[92;32]).is_err());
        let reopened=ManagedRelDb::open_with_checkpoint(&root,NEW,Some(&EXTERNAL),&MG,Some(checkpoint)).unwrap();
        assert_eq!(reopened.shared().check().unwrap(),(2,3));reopened.shared().verify_rollback_anchor(&anchor).unwrap();
        assert_eq!(RelDb::open_encrypted(previous,OLD,None).unwrap().check().unwrap(),(2,2));
    }
    #[test]
    fn import_existing_legacy_and_replay_guard(){
        let temp=tempfile::tempdir().unwrap();let source=temp.path().join("old.atomdb");
        let mut db=RelDb::create_encrypted(&source,4096,OLD,None).unwrap();
        crate::sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, v TEXT); INSERT INTO t VALUES(1,'မြန်မာ');",|_|Ok(())).unwrap();
        let old_id=db.capture_rollback_anchor().unwrap().identity();drop(db);
        let before=fs::read(&source).unwrap();let root=temp.path().join("managed");
        let mut manager=ManagedRelDb::import_existing(&source,&root,OLD,None,NEW,None,&MG).unwrap();
        assert_eq!(manager.checkpoint().identity,old_id);
        assert_eq!(manager.shared().check().unwrap(),(1,1));assert_eq!(fs::read(&source).unwrap(),before);
        assert!(ManagedRelDb::import_existing(&source,&root,OLD,None,NEW,None,&MG).is_err());
        let original=fs::read(root.join(CURRENT)).unwrap();
        manager.rotate_data_key(b"third credential",None).unwrap();let newest=manager.checkpoint();
        let latest=fs::read(root.join(CURRENT)).unwrap();drop(manager);
        // A trusted external checkpoint detects a replay even though an
        // old manifest is itself correctly authenticated.
        fs::write(root.join(CURRENT),original).unwrap();
        assert!(ManagedRelDb::open_with_checkpoint(&root,NEW,None,&MG,Some(newest)).is_err());
        fs::write(root.join(CURRENT),latest).unwrap();
        assert!(ManagedRelDb::open_with_checkpoint(&root,b"third credential",None,&MG,Some(newest)).is_ok());
    }
    #[test]
    fn malformed_manifest_rejected_and_existing_destination_untouched(){
        let dir=tempfile::tempdir().unwrap();let root=dir.path().join("managed");
        let m=ManagedRelDb::create(&root,4096,OLD,None,&MG).unwrap();drop(m);
        let p=root.join(CURRENT);let original=fs::read(&p).unwrap();
        for i in [0usize,8,32,MANIFEST_LEN-1]{
            let mut b=original.clone();b[i]^=1;fs::write(&p,&b).unwrap();
            assert!(ManagedRelDb::open(&root,OLD,None,&MG).is_err());
        }
        fs::write(&p,&original).unwrap();assert!(ManagedRelDb::open(&root,OLD,None,&MG).is_ok());
        assert!(ManagedRelDb::create(&root,4096,OLD,None,&MG).is_err());
        assert_eq!(fs::read(&p).unwrap(),original);
    }
    #[test]
    #[ignore="intentional managed DEK rotation crash child"]
    fn managed_rotation_crash_child(){
        let path=std::env::var_os("ATOMDB_MANAGED_CRASH_PATH").unwrap();
        let mut m=ManagedRelDb::open(path,OLD,None,&MG).unwrap();
        m.rotate_data_key(NEW,None).unwrap();panic!("crash stage did not execute");
    }
    #[test]
    fn process_crashes_at_each_manifest_cutover_boundary(){
        for stage in ["before_manifest_rename","after_manifest_rename","after_manifest_sync"]{
            let dir=tempfile::tempdir().unwrap();let root=dir.path().join("managed");
            let m=ManagedRelDb::create(&root,4096,OLD,None,&MG).unwrap();seed(&m.shared());
            let old=m.active_path();let old_id=m.checkpoint().identity;drop(m);
            let before=fs::read(&old).unwrap();
            let child=Command::new(std::env::current_exe().unwrap()).args(["--exact","managed_rotation::tests::managed_rotation_crash_child","--ignored"])
                .env("ATOMDB_MANAGED_CRASH_PATH",&root).env("ATOMDB_MANAGED_CRASH_STAGE",stage).current_dir(dir.path()).status().unwrap();
            assert!(!child.success());assert_eq!(fs::read(&old).unwrap(),before);
            let password=if stage=="before_manifest_rename"{OLD}else{NEW};
            let wrong=if stage=="before_manifest_rename"{NEW}else{OLD};
            assert!(ManagedRelDb::open(&root,wrong,None,&MG).is_err());
            let m=ManagedRelDb::open(&root,password,None,&MG).unwrap();
            assert_eq!(m.checkpoint().epoch,if stage=="before_manifest_rename"{0}else{1});
            assert_eq!(m.checkpoint().identity,old_id);assert_eq!(m.shared().check().unwrap(),(2,2));
        }
    }
    #[test]
    #[ignore="intentional managed journal crash child"]
    fn managed_journal_crash_child(){
        let path=std::env::var_os("ATOMDB_MANAGED_CRASH_PATH").unwrap();
        let m=ManagedRelDb::open(path,OLD,None,&MG).unwrap();
        m.shared().sql("INSERT INTO parent VALUES(2,'pending'); INSERT INTO child VALUES(2,2,'pending');",|_|Ok(())).unwrap();
        panic!("journal crash stage did not execute");
    }
    #[test]
    fn managed_journal_recovery_preserves_identity_and_intended_rows(){
        for stage in ["before_intent","after_intent","after_header"]{
            let d=tempfile::tempdir().unwrap();let root=d.path().join("managed");
            let m=ManagedRelDb::create(&root,4096,OLD,None,&MG).unwrap();seed(&m.shared());
            let checkpoint=m.checkpoint();let old=m.active_path();let side=crate::journal::sidecar_path(&old).unwrap();drop(m);
            let rc=Command::new(std::env::current_exe().unwrap()).args(["--exact","managed_rotation::tests::managed_journal_crash_child","--ignored"])
                .env("ATOMDB_MANAGED_CRASH_PATH",&root).env("ATOMDB_JOURNAL_TEST_CRASH",stage).current_dir(d.path()).status().unwrap();
            assert!(!rc.success());
            if stage=="before_intent"{
                let db=ManagedRelDb::open(&root,OLD,None,&MG).unwrap();
                assert_eq!(db.shared().check().unwrap(),(2,2));assert!(!side.exists());continue;
            }
            let before=fs::read(&old).unwrap();let wal=fs::read(&side).unwrap();
            assert!(ManagedRelDb::open(&root,OLD,None,&MG).is_err());
            let i=ManagedRelDb::inspect_pending(&root,OLD,None,&MG).unwrap();
            assert_eq!(i.checkpoint,checkpoint);assert_eq!(i.intent.records,4);
            assert!(ManagedRelDb::recover_pending(&root,checkpoint,i.intent.intended_generation+1,OLD,None,&MG,NEW,None).is_err());
            let r=ManagedRelDb::recover_pending(&root,checkpoint,i.intent.intended_generation,OLD,None,&MG,NEW,None).unwrap();
            assert_eq!(r.rotation.current.identity,checkpoint.identity);assert_eq!(r.rotation.current.epoch,1);
            assert_eq!(fs::read(&old).unwrap(),before);assert_eq!(fs::read(&side).unwrap(),wal);
            assert!(ManagedRelDb::open(&root,OLD,None,&MG).is_err());
            let m=ManagedRelDb::open_with_checkpoint(&root,NEW,None,&MG,Some(r.rotation.current)).unwrap();
            assert_eq!(m.shared().check().unwrap(),(2,4));
            assert_eq!(m.shared().get("child",2).unwrap().unwrap().values[1],Value::Text("pending".into()));
        }
    }
    #[test]
    fn concurrent_handle_waits_and_reuses_exact_cutover(){
        use std::sync::{Arc,Barrier};
        let dir=tempfile::tempdir().unwrap();let root=dir.path().join("managed");
        let mut m=ManagedRelDb::create(&root,4096,OLD,None,&MG).unwrap();let db=m.shared();seed(&db);
        let start=Arc::new(Barrier::new(2));let barrier=start.clone();let worker=db.clone();
        let t=std::thread::spawn(move||{barrier.wait();for id in 2..52{
            worker.write(|tx|tx.insert("parent",Row{id,values:vec![Value::Text(id.to_string())]})).unwrap();
        }});
        start.wait();m.rotate_data_key(NEW,None).unwrap();t.join().unwrap();
        assert_eq!(db.check().unwrap(),(2,52));
        let mut rows=0;db.sql("SELECT id FROM parent",|e|{if matches!(e,Event::Row(_)){rows+=1;}Ok(())}).unwrap();assert_eq!(rows,51);
        drop(db);drop(m);assert_eq!(ManagedRelDb::open(root,NEW,None,&MG).unwrap().shared().check().unwrap(),(2,52));
    }
}
