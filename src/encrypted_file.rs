//! Authenticated random-access backing storage. Native logical page layout unchanged.
use crate::{Error, Result, DATA_BASE, HEADER_SLOT, valid_page_size, lock_file};
use argon2::{Algorithm, Argon2, Block, Params, Version};
use chacha20poly1305::{XChaCha20Poly1305, KeyInit, XNonce, Tag, aead::AeadInPlace};
use std::{fs::{File, OpenOptions}, io::{Read, Seek, SeekFrom, Write}, path::Path};
use zeroize::Zeroizing;

const MAGIC: &[u8;8] = b"ATOMENC1";
const ENVELOPE: u64 = 4096;
const OVERHEAD: u64 = 40;
const HDR_FRAME: u64 = HEADER_SLOT + OVERHEAD;
const PAGE_BASE: u64 = ENVELOPE + 2 * HDR_FRAME;
const AUTH_END: usize = ENVELOPE as usize - 16;

fn crypto_error() -> Error { Error::Corrupt("encrypted database authentication failed") }
pub(crate) fn cipher_for(password: &[u8], key: Option<&[u8;32]>, salt: &[u8]) -> Result<XChaCha20Poly1305> {
    if password.is_empty() || password.len()>1024 { return Err(Error::Invalid("password length must be 1..1024 bytes")); }
    let params = Params::new(65_536,3,1,Some(32)).map_err(|_| Error::Invalid("invalid KDF parameters"))?;
    let mut blocks=Zeroizing::new(Vec::new());
    let count=params.block_count();
    blocks.try_reserve_exact(count).map_err(|_| Error::Invalid("insufficient KDF memory"))?;
    blocks.resize(count,Block::default());
    let kdf=Argon2::new_with_secret(key.map(|k|&k[..]).unwrap_or(&[]),Algorithm::Argon2id,Version::V0x13,params).map_err(|_| Error::Invalid("invalid KDF secret"))?;
    let mut derived=Zeroizing::new([0u8;32]);
    kdf.hash_password_into_with_memory(password,salt,&mut *derived,&mut *blocks).map_err(|_| Error::Invalid("key derivation failed"))?;
    XChaCha20Poly1305::new_from_slice(&*derived).map_err(|_| Error::Invalid("key size"))
}
pub(crate) fn random(bytes:&mut [u8]) -> Result<()> { getrandom::getrandom(bytes).map_err(|_| Error::Invalid("secure randomness unavailable")) }

pub(crate) enum Backing {
    Plain(File),
    Encrypted(EncryptedFile),
}
pub(crate) struct EncryptedFile {
    file: File,
    pos: u64,
    cipher: XChaCha20Poly1305,
    identity: [u8;16],
    mode: u8,
    ps: u32,
    recovery_read_only: bool,
    rotation: Option<crate::rotatable_envelope::RotationState>,
    pq_only: bool,
}
#[derive(Clone,Copy)]
struct Location {
    kind: u8,
    id: u64,
    logical: u64,
    physical: u64,
    size: usize,
}
fn checked_add(a: u64,b:u64)->Result<u64>{a.checked_add(b).ok_or(Error::Corrupt("encrypted offset overflow"))}
fn checked_mul(a: u64,b:u64)->Result<u64>{a.checked_mul(b).ok_or(Error::Corrupt("encrypted offset overflow"))}

impl EncryptedFile {
    fn create(mut file: File, mode:u32, ps:u32, password:&[u8], key:Option<&[u8;32]>) -> Result<Self> {
        if !matches!(mode,1|2|3|4|5|6|7)||!valid_page_size(ps){ return Err(Error::Invalid("invalid encrypted database mode/page size")); }
        let mut h=[0u8;ENVELOPE as usize];
        h[..8].copy_from_slice(MAGIC);
        h[8]=mode as u8;
        h[9]=u8::from(key.is_some());
        h[12..16].copy_from_slice(&ps.to_le_bytes());
        // Random KDF salt, file identity, envelope nonce.
        random(&mut h[16..72])?;
        let cipher=cipher_for(password,key,&h[16..32])?;
        let tag=cipher.encrypt_in_place_detached(XNonce::from_slice(&h[48..72]),&h[..AUTH_END],&mut []).map_err(|_|crypto_error())?;
        h[AUTH_END..].copy_from_slice(&tag);
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&h)?;
        Ok(Self{file,pos:0,cipher,identity:h[32..48].try_into().unwrap(),mode:mode as u8,ps,recovery_read_only:false,rotation:None,pq_only:false})
    }
    fn create_rotatable(mut file:File,mode:u32,ps:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        let (envelope,meta,state)=crate::rotatable_envelope::new_envelope(mode,ps,password,key)?;
        let cipher=XChaCha20Poly1305::new_from_slice(&*state.dek).map_err(|_|crypto_error())?;
        file.seek(SeekFrom::Start(0))?;file.write_all(&envelope)?;
        Ok(Self{file,pos:0,cipher,identity:meta.identity,mode:meta.mode as u8,ps:meta.ps,recovery_read_only:false,rotation:Some(state),pq_only:false})
    }
    #[cfg(unix)]
    fn create_rekeyed(mut file:File,mode:u32,ps:u32,identity:[u8;16],generation:u64,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        let (envelope,meta,state)=crate::rotatable_envelope::new_envelope_identity(mode,ps,identity,generation,password,key)?;
        let cipher=XChaCha20Poly1305::new_from_slice(&*state.dek).map_err(|_|crypto_error())?;
        file.seek(SeekFrom::Start(0))?;file.write_all(&envelope)?;
        Ok(Self{file,pos:0,cipher,identity:meta.identity,mode:meta.mode as u8,ps:meta.ps,recovery_read_only:false,rotation:Some(state),pq_only:false})
    }
    fn open(mut file:File,expected_mode:u32,password:&[u8],key:Option<&[u8;32]>,recovery_read_only:bool)->Result<Self>{
        let mut h=[0;ENVELOPE as usize];
        file.read_exact(&mut h)?;
        if &h[..8]==b"ATOMENC3"||&h[2048..2056]==b"ATOMENC3"{
            return Err(Error::Invalid("ATOMENC3 requires mandatory PQ owner credentials"));
        }
        if &h[..8]==crate::rotatable_envelope::MAGIC2||&h[crate::rotatable_envelope::SLOT_SIZE..crate::rotatable_envelope::SLOT_SIZE+8]==crate::rotatable_envelope::MAGIC2 {
            let (meta,state)=crate::rotatable_envelope::open_envelope(&h,password,key)?;
            return Self::from_rotatable(file,expected_mode,meta,state,recovery_read_only);
        }
        if &h[..8]!=MAGIC || !matches!(h[8],1|2|3|4|5|6|7) || h[9]>1 || h[10..12]!=[0,0] || h[72..AUTH_END].iter().any(|&x|x!=0) {
            return Err(Error::Corrupt("invalid/unsupported encrypted database envelope"));
        }
        let ps=u32::from_le_bytes(h[12..16].try_into().unwrap());
        if !valid_page_size(ps) || h[9]!=u8::from(key.is_some()) {return Err(crypto_error());}
        let cipher=cipher_for(password,key,&h[16..32])?;
        cipher.decrypt_in_place_detached(XNonce::from_slice(&h[48..72]),&h[..AUTH_END],&mut [],Tag::from_slice(&h[AUTH_END..])).map_err(|_|crypto_error())?;
        if h[8] as u32!=expected_mode {return Err(Error::Invalid("encrypted raw/relational mode mismatch"));}
        if !recovery_read_only && file.metadata()?.len()<PAGE_BASE {return Err(Error::Corrupt("truncated encrypted superblocks"));}
        Ok(Self{file,pos:0,cipher,identity:h[32..48].try_into().unwrap(),mode:h[8],ps,recovery_read_only,rotation:None,pq_only:false})
    }
    fn from_rotatable(file:File,expected_mode:u32,meta:crate::rotatable_envelope::SlotMeta,state:crate::rotatable_envelope::RotationState,recovery_read_only:bool)->Result<Self>{
        if meta.mode!=expected_mode{return Err(Error::Invalid("encrypted raw/relational mode mismatch"));}
        if !recovery_read_only&&file.metadata()?.len()<PAGE_BASE{return Err(Error::Corrupt("truncated encrypted superblocks"));}
        let cipher=XChaCha20Poly1305::new_from_slice(&*state.dek).map_err(|_|crypto_error())?;
        Ok(Self{file,pos:0,cipher,identity:meta.identity,mode:meta.mode as u8,ps:meta.ps,recovery_read_only,rotation:Some(state),pq_only:false})
    }
    #[cfg(feature="pq-identity")]
    fn create_pq_only(mut file:File,mode:u32,ps:u32,recipient:&[u8])->Result<Self>{
        let (envelope,meta,state)=crate::pq_only_envelope::create(mode,ps,recipient)?;
        let cipher=XChaCha20Poly1305::new_from_slice(&*state.dek).map_err(|_|crypto_error())?;
        file.seek(SeekFrom::Start(0))?;file.write_all(&envelope)?;
        Ok(Self{file,pos:0,cipher,identity:meta.identity,mode:meta.mode as u8,ps:meta.ps,recovery_read_only:false,rotation:Some(state),pq_only:true})
    }
    #[cfg(feature="pq-identity")]
    fn rotate_pq_only(&mut self,recipient:&[u8])->Result<crate::rotatable_envelope::CredentialStatus>{
        if !self.pq_only||self.recovery_read_only{return Err(Error::Invalid("PQ-only owner rotation required"));}
        let state=self.rotation.as_mut().ok_or(Error::Invalid("missing PQ credential state"))?;
        let generation=state.status.generation.checked_add(1).ok_or(Error::Invalid("credential generation exhausted"))?;
        let binding=crate::pq_dek_envelope::Binding{identity:self.identity,mode:self.mode as u32,page_size:self.ps,credential_generation:generation};
        let first=1-state.active;let second=state.active;
        let a=crate::pq_only_envelope::build_slot(first,binding,&state.dek,recipient)?;
        let b=crate::pq_only_envelope::build_slot(second,binding,&state.dek,recipient)?;
        self.file.seek(SeekFrom::Start(first as u64*crate::rotatable_envelope::SLOT_SIZE as u64))?;
        self.file.write_all(&a)?;self.file.sync_all()?;
        self.file.seek(SeekFrom::Start(second as u64*crate::rotatable_envelope::SLOT_SIZE as u64))?;
        self.file.write_all(&b)?;self.file.sync_all()?;
        state.status=crate::rotatable_envelope::CredentialStatus{generation,redundant:true};state.active=second;
        Ok(state.status)
    }
    fn rotate_credentials(&mut self,password:&[u8],key:Option<&[u8;32]>)->Result<crate::rotatable_envelope::CredentialStatus>{
        if self.pq_only{return Err(Error::Invalid("password rotation cannot downgrade ATOMENC3"));}
        if self.recovery_read_only{return Err(Error::Invalid("recovery source is read-only"));}
        let state=self.rotation.as_mut().ok_or(Error::Invalid("ATOMENC1 requires encrypted copy/rekey; not online rewrap capable"))?;
        let generation=state.status.generation.checked_add(1).ok_or(Error::Invalid("credential generation exhausted"))?;
        let meta=crate::rotatable_envelope::SlotMeta{mode:self.mode as u32,ps:self.ps,identity:self.identity,generation,key_file:key.is_some()};
        let first=1-state.active;let second=state.active;
        // Prepare both slots in memory before any disk mutation. Each has
        // independent salt/wrap and DEK-seal nonces. No page rewrites.
        let a=crate::rotatable_envelope::build_slot(first,meta,&*state.dek,password,key)?;
        let b=crate::rotatable_envelope::build_slot(second,meta,&*state.dek,password,key)?;
        self.file.seek(SeekFrom::Start(first as u64*crate::rotatable_envelope::SLOT_SIZE as u64))?;
        self.file.write_all(&a)?;self.file.sync_all()?;
        #[cfg(test)] crate::rotation::crash_at("first_slot");
        self.file.seek(SeekFrom::Start(second as u64*crate::rotatable_envelope::SLOT_SIZE as u64))?;
        self.file.write_all(&b)?;self.file.sync_all()?;
        #[cfg(test)] crate::rotation::crash_at("second_slot");
        state.status=crate::rotatable_envelope::CredentialStatus{generation,redundant:true};state.active=second;
        Ok(state.status)
    }
    fn locate(&self,pos:u64)->Result<Location>{
        if pos<DATA_BASE {
            let id=pos/HEADER_SLOT;
            Ok(Location{kind:1,id,logical:id*HEADER_SLOT,physical:ENVELOPE+id*HDR_FRAME,size:HEADER_SLOT as usize})
        }else{
            let ps=self.ps as u64;
            let idx=(pos-DATA_BASE)/ps;
            Ok(Location{kind:2,id:checked_add(idx,1)?,logical:checked_add(DATA_BASE,checked_mul(idx,ps)?)?,
                physical:checked_add(PAGE_BASE,checked_mul(idx,ps+OVERHEAD)?)?,size:ps as usize})
        }
    }
    fn aad(&self,l:Location)->[u8;46]{
        let mut a=[0;46];
        a[..8].copy_from_slice(MAGIC);
        a[8..24].copy_from_slice(&self.identity);
        a[24]=self.mode;
        a[25]=l.kind;
        a[26..30].copy_from_slice(&self.ps.to_le_bytes());
        a[30..38].copy_from_slice(&l.id.to_le_bytes());
        a[38..46].copy_from_slice(&l.logical.to_le_bytes());
        a
    }
    fn read_block(&mut self,l:Location)->Result<Zeroizing<Vec<u8>>>{
        let mut block=Zeroizing::new(vec![0u8;l.size+OVERHEAD as usize]);
        #[cfg(unix)] { use std::os::unix::fs::FileExt; self.file.read_exact_at(&mut block,l.physical)?; }
        #[cfg(not(unix))] { self.file.seek(SeekFrom::Start(l.physical))?; self.file.read_exact(&mut block)?; }
        let (nonce,rest)=block.split_at_mut(24);
        let (data,tag)=rest.split_at_mut(l.size);
        self.cipher.decrypt_in_place_detached(XNonce::from_slice(nonce),&self.aad(l),data,Tag::from_slice(tag)).map_err(|_|crypto_error())?;
        Ok(block)
    }
    fn read_exact(&mut self,mut out:&mut [u8])->Result<()> {
        while !out.is_empty() {
            let l=self.locate(self.pos)?;
            let block=self.read_block(l)?;
            let offset=(self.pos-l.logical) as usize;
            let n=out.len().min(l.size-offset);
            out[..n].copy_from_slice(&block[24+offset..24+offset+n]);
            self.pos=checked_add(self.pos,n as u64)?;
            out=&mut out[n..];
        }
        Ok(())
    }
    fn write_all(&mut self,data:&[u8])->Result<()>{
        if self.recovery_read_only{return Err(Error::Invalid("recovery source is read-only"));}
        let l=self.locate(self.pos)?;
        if self.pos!=l.logical || data.len()!=l.size {return Err(Error::Invalid("encrypted writes must be full aligned blocks"));}
        let mut frame=Zeroizing::new(vec![0u8;l.size+OVERHEAD as usize]);
        let (nonce,rest)=frame.split_at_mut(24);
        random(nonce)?; // new random nonce every write, including aborted/reused page IDs and alternating headers
        let (body,tag)=rest.split_at_mut(l.size);
        body.copy_from_slice(data);
        let auth=self.cipher.encrypt_in_place_detached(XNonce::from_slice(nonce),&self.aad(l),body).map_err(|_|crypto_error())?;
        tag.copy_from_slice(&auth);
        self.file.seek(SeekFrom::Start(l.physical))?;
        self.file.write_all(&frame)?;
        self.pos=checked_add(self.pos,data.len() as u64)?;
        Ok(())
    }
    fn logical_len(&self)->Result<u64>{
        let actual=self.file.metadata()?.len();
        if actual<PAGE_BASE{
            // Recovery can consider a fully authenticated empty snapshot in the
            // surviving slot. No data pages are available when the physical
            // file ends inside the superblock region.
            if self.recovery_read_only{return Ok(DATA_BASE);}
            return Err(Error::Corrupt("truncated encrypted superblocks"));
        }
        // Ignore incomplete uncommitted physical tail; caller compares with committed logical range.
        checked_add(DATA_BASE,checked_mul((actual-PAGE_BASE)/(self.ps as u64+OVERHEAD),self.ps as u64)?)
    }
}
impl Backing {
    pub(crate) fn create_plain(path:&Path)->Result<Self>{
        let f=OpenOptions::new().read(true).write(true).create_new(true).open(path)?;
        lock_file(&f)?;
        Ok(Self::Plain(f))
    }
    pub(crate) fn open_plain(path:&Path)->Result<Self>{
        let mut f=OpenOptions::new().read(true).write(true).open(path)?;
        lock_file(&f)?;
        let mut magic=[0u8;8];
        f.read_exact(&mut magic)?;
        if &magic==MAGIC||&magic==crate::rotatable_envelope::MAGIC2||&magic==b"ATOMENC3"{return Err(Error::Invalid("encrypted database requires explicit credentials"));}
        f.seek(SeekFrom::Start(0))?;
        Ok(Self::Plain(f))
    }
    pub(crate) fn create_encrypted(path:&Path,mode:u32,ps:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        let mut opts=OpenOptions::new(); opts.read(true).write(true).create_new(true);
        #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; opts.mode(0o600); }
        let f=opts.open(path)?;
        Self::init_encrypted(f,mode,ps,password,key)
    }
    pub(crate) fn create_rotatable(path:&Path,mode:u32,ps:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        let mut opts=OpenOptions::new();opts.read(true).write(true).create_new(true);
        #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600);}
        Self::init_rotatable(opts.open(path)?,mode,ps,password,key)
    }
    pub(crate) fn init_rotatable(f:File,mode:u32,ps:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        lock_file(&f)?;
        Ok(Self::Encrypted(EncryptedFile::create_rotatable(f,mode,ps,password,key)?))
    }
    #[cfg(unix)]
    pub(crate) fn init_rekeyed(f:File,mode:u32,ps:u32,identity:[u8;16],generation:u64,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        lock_file(&f)?;
        Ok(Self::Encrypted(EncryptedFile::create_rekeyed(f,mode,ps,identity,generation,password,key)?))
    }
    pub(crate) fn init_encrypted(f:File,mode:u32,ps:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        lock_file(&f)?;
        Ok(Self::Encrypted(EncryptedFile::create(f,mode,ps,password,key)?))
    }
    pub(crate) fn open_encrypted(path:&Path,mode:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        let f=OpenOptions::new().read(true).write(true).open(path)?;
        lock_file(&f)?;
        Ok(Self::Encrypted(EncryptedFile::open(f,mode,password,key,false)?))
    }
    pub(crate) fn pq_only(&self)->bool{matches!(self,Self::Encrypted(f) if f.pq_only)}
    #[cfg(feature="pq-identity")]
    pub(crate) fn create_pq_only(path:&Path,mode:u32,ps:u32,recipient:&[u8])->Result<Self>{
        let mut opts=OpenOptions::new();opts.read(true).write(true).create_new(true);
        #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600);}
        Self::init_pq_only(opts.open(path)?,mode,ps,recipient)
    }
    #[cfg(feature="pq-identity")]
    pub(crate) fn init_pq_only(file:File,mode:u32,ps:u32,recipient:&[u8])->Result<Self>{
        lock_file(&file)?;
        Ok(Self::Encrypted(EncryptedFile::create_pq_only(file,mode,ps,recipient)?))
    }
    #[cfg(feature="pq-identity")]
    pub(crate) fn open_pq_only(path:&Path,mode:u32,owner:&dyn crate::pq_dek_envelope::OwnerDecapsulator)->Result<Self>{
        let mut file=OpenOptions::new().read(true).write(true).open(path)?;
        lock_file(&file)?;let mut h=[0;4096];file.read_exact(&mut h)?;
        let (meta,state)=crate::pq_only_envelope::open(&h,owner)?;
        let mut f=EncryptedFile::from_rotatable(file,mode,meta,state,false)?;f.pq_only=true;
        Ok(Self::Encrypted(f))
    }
    #[cfg(feature="pq-identity")]
    pub(crate) fn rotate_pq_only(&mut self,recipient:&[u8])->Result<crate::rotatable_envelope::CredentialStatus>{
        match self{Self::Encrypted(f)=>f.rotate_pq_only(recipient),_=>Err(Error::Invalid("PQ-only DB required"))}
    }
    #[cfg(feature="pq-identity")]
    pub(crate) fn open_pq_owner(path:&Path,mode:u32,envelope:&[u8],owner:&dyn crate::pq_dek_envelope::OwnerDecapsulator)->Result<Self>{
        let (binding,dek)=crate::pq_dek_envelope::unseal(envelope,owner)?;
        if binding.mode!=mode{return Err(Error::Invalid("PQ owner envelope mode mismatch"));}
        let mut file=OpenOptions::new().read(true).write(true).open(path)?;
        lock_file(&file)?;let mut h=[0;4096];file.read_exact(&mut h)?;
        let (meta,state)=crate::rotatable_envelope::open_with_owner_dek(&h,binding,dek)?;
        Ok(Self::Encrypted(EncryptedFile::from_rotatable(file,mode,meta,state,false)?))
    }
    #[cfg(feature="pq-identity")]
    pub(crate) fn seal_pq_owner(&self,recipient:&[u8])->Result<[u8;crate::pq_dek_envelope::ENVELOPE_BYTES]>{
        let Self::Encrypted(f)=self else{return Err(Error::Invalid("ATOMENC2 required"));};
        let state=f.rotation.as_ref().ok_or(Error::Invalid("ATOMENC2 required"))?;
        if f.pq_only{return Err(Error::Invalid("ATOMENC3 cannot export ATOMENC2 detached credentials"));}
        if f.recovery_read_only||!state.status.redundant{return Err(Error::Invalid("healthy owner credential slots required"));}
        crate::pq_dek_envelope::seal(&state.dek,crate::pq_dek_envelope::Binding{
            mode:f.mode as u32,page_size:f.ps,identity:f.identity,credential_generation:state.status.generation,
        },recipient)
    }
    pub(crate) fn open_encrypted_recovery(path:&Path,mode:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        // OS-level read-only handle plus the same exclusive lock. If the OS
        // cannot lock a read-only handle, fail closed rather than weakening locking.
        let f=OpenOptions::new().read(true).open(path)?;
        lock_file(&f)?;
        Ok(Self::Encrypted(EncryptedFile::open(f,mode,password,key,true)?))
    }
    pub(crate) fn open_rotatable_selected(path:&Path,mode:u32,password:&[u8],key:Option<&[u8;32]>,slot:u8,generation:u64)->Result<Self>{
        let mut f=OpenOptions::new().read(true).open(path)?;
        lock_file(&f)?;let mut h=[0;4096];f.read_exact(&mut h)?;
        let (meta,state)=crate::rotatable_envelope::open_selected_slot(&h,slot,password,key)?;
        if meta.generation!=generation{return Err(Error::Invalid("selected credential generation mismatch"));}
        Ok(Self::Encrypted(EncryptedFile::from_rotatable(f,mode,meta,state,true)?))
    }
    pub(crate) fn inspect_rotatable_slots(path:&Path,password:&[u8],key:Option<&[u8;32]>)->Result<[Option<crate::rotatable_envelope::SlotMeta>;2]>{
        let mut f=OpenOptions::new().read(true).open(path)?;
        lock_file(&f)?;let mut h=[0;4096];f.read_exact(&mut h)?;
        if &h[..8]!=crate::rotatable_envelope::MAGIC2&&&h[2048..2056]!=crate::rotatable_envelope::MAGIC2{return Err(Error::Invalid("rotatable envelope required"));}
        let result=[crate::rotatable_envelope::open_selected_slot(&h,0,password,key).ok().map(|x|x.0),crate::rotatable_envelope::open_selected_slot(&h,1,password,key).ok().map(|x|x.0)];
        Ok(result)
    }
    pub(crate) fn credential_status(&self)->Option<crate::rotatable_envelope::CredentialStatus>{
        match self{Self::Encrypted(f)=>f.rotation.as_ref().map(|s|s.status),_=>None}
    }
    pub(crate) fn rotate_credentials(&mut self,password:&[u8],key:Option<&[u8;32]>)->Result<crate::rotatable_envelope::CredentialStatus>{
        match self{Self::Encrypted(f)=>f.rotate_credentials(password,key),_=>Err(Error::Invalid("rotatable encrypted database required"))}
    }
    pub(crate) fn recovery_read_only(&self)->bool{
        matches!(self,Self::Encrypted(f) if f.recovery_read_only)
    }
    pub(crate) fn raw(&self)->&File{match self{Self::Plain(f)=>f,Self::Encrypted(f)=>&f.file}}
    pub(crate) fn encrypted(&self)->bool{matches!(self,Self::Encrypted(_))}
    /// Journal domain uses the authenticated database identity and a distinct
    /// AAD label. Each journal encryption draws a fresh random XChaCha nonce.
    pub(crate) fn journal_header(&self)->Result<[u8;32]>{
        match self{
            Self::Encrypted(f)=>{
                let mut h=[0;32];h[..8].copy_from_slice(b"ATOMJNL1");h[8..24].copy_from_slice(&f.identity);
                h[24..28].copy_from_slice(&(f.mode as u32).to_le_bytes());h[28..32].copy_from_slice(&f.ps.to_le_bytes());Ok(h)
            },
            _=>Err(Error::Invalid("encrypted journal requires encrypted backing")),
        }
    }
    pub(crate) fn journal_boundary(&self,pages:u64)->Result<u64>{
        match self{Self::Encrypted(f)=>checked_add(PAGE_BASE,checked_mul(pages,f.ps as u64+OVERHEAD)?),_=>Err(Error::Invalid("encrypted journal requires encrypted backing"))}
    }
    pub(crate) fn seal_journal(&self,body:&[u8])->Result<Vec<u8>>{
        let Self::Encrypted(f)=self else{return Err(Error::Invalid("encrypted journal requires encrypted backing"));};
        if f.recovery_read_only{return Err(Error::Invalid("recovery backing cannot write journal"));}
        let header=self.journal_header()?;
        let mut nonce=[0;24];random(&mut nonce)?;
        let mut encrypted=Zeroizing::new(body.to_vec());
        let tag=f.cipher.encrypt_in_place_detached(XNonce::from_slice(&nonce),&header,&mut encrypted).map_err(|_|crypto_error())?;
        let mut out=Vec::with_capacity(32+24+encrypted.len()+16);
        out.extend_from_slice(&header);out.extend_from_slice(&nonce);out.extend_from_slice(&encrypted);out.extend_from_slice(&tag);Ok(out)
    }
    pub(crate) fn open_journal(&self,bytes:&[u8],body_len:usize)->Result<Zeroizing<Vec<u8>>>{
        let Self::Encrypted(f)=self else{return Err(Error::Invalid("encrypted journal requires encrypted backing"));};
        let header=self.journal_header()?;
        if bytes.len()!=32+24+body_len+16||bytes[..32]!=header{return Err(Error::Corrupt("journal identity/format mismatch"));}
        let mut body=Zeroizing::new(bytes[56..56+body_len].to_vec());
        f.cipher.decrypt_in_place_detached(XNonce::from_slice(&bytes[32..56]),&header,&mut body,Tag::from_slice(&bytes[56+body_len..])).map_err(|_|Error::Corrupt("encrypted journal authentication failed"))?;
        Ok(body)
    }
    #[cfg(unix)]
    pub(crate) fn managed_identity(&self)->Result<[u8;16]>{
        match self{Self::Encrypted(f)=>Ok(f.identity),_=>Err(Error::Invalid("managed encrypted identity required"))}
    }
    pub(crate) fn anchor_metadata(&self,pages:u64)->Result<([u8;16],u64)>{
        match self{
            Self::Encrypted(f) if !f.recovery_read_only=>Ok((f.identity,checked_add(PAGE_BASE,checked_mul(pages,f.ps as u64+OVERHEAD)?)?)),
            _=>Err(Error::Invalid("rollback anchor requires normal encrypted backing")),
        }
    }
    pub(crate) fn expected_page_size(&self)->Option<u32>{match self{Self::Plain(_)=>None,Self::Encrypted(f)=>Some(f.ps)}}
    pub(crate) fn seek(&mut self,pos:SeekFrom)->Result<u64>{
        match self{Self::Plain(f)=>Ok(f.seek(pos)?),Self::Encrypted(f)=>match pos{SeekFrom::Start(p)=>{f.pos=p;Ok(p)},_=>Err(Error::Invalid("unsupported encrypted seek"))}}
    }
    pub(crate) fn read_exact(&mut self,out:&mut [u8])->Result<()>{
        match self{Self::Plain(f)=>Ok(f.read_exact(out)?),Self::Encrypted(f)=>f.read_exact(out)}
    }
    /// Read one complete authenticated logical page without two plain-file syscalls.
    /// Only the page read path calls this; sequential stream position is untouched
    /// on Unix. Other platforms preserve existing seek/read behavior.
    pub(crate) fn read_page_at(&mut self,offset:u64,out:&mut [u8])->Result<()>{
        match self {
            Self::Plain(f)=>{
                #[cfg(unix)] { use std::os::unix::fs::FileExt; f.read_exact_at(out,offset)?; }
                #[cfg(not(unix))] { f.seek(SeekFrom::Start(offset))?; f.read_exact(out)?; }
                Ok(())
            }
            Self::Encrypted(f)=>{
                let l=f.locate(offset)?;
                if offset!=l.logical||out.len()!=l.size{return Err(Error::Invalid("unaligned encrypted page read"));}
                let block=f.read_block(l)?;
                out.copy_from_slice(&block[24..24+l.size]);
                Ok(())
            }
        }
    }
    pub(crate) fn write_all(&mut self,data:&[u8])->Result<()>{
        match self{Self::Plain(f)=>Ok(f.write_all(data)?),Self::Encrypted(f)=>f.write_all(data)}
    }
    pub(crate) fn logical_len(&self)->Result<u64>{match self{Self::Plain(f)=>Ok(f.metadata()?.len()),Self::Encrypted(f)=>f.logical_len()}}
    pub(crate) fn physical_len(&self)->Result<u64>{Ok(self.raw().metadata()?.len())}
    pub(crate) fn sync_data(&self)->Result<()>{Ok(self.raw().sync_data()?)}
    pub(crate) fn sync_all(&self)->Result<()>{Ok(self.raw().sync_all()?)}
}

/// Converts an authenticated native snapshot byte stream into the random-access
/// encrypted representation. No decrypted database file is created.
pub(crate) struct SnapshotWriter<'a> {
    pending: Zeroizing<Vec<u8>>,
    file: Option<File>,
    backing: Option<Backing>,
    mode: u32,
    password: &'a [u8],
    key: Option<&'a [u8;32]>,
    bytes: u64,
}
impl<'a> SnapshotWriter<'a> {
    pub(crate) fn new(file:File,mode:u32,password:&'a [u8],key:Option<&'a [u8;32]>)->Self {
        Self{pending:Zeroizing::new(Vec::with_capacity(65536)),file:Some(file),backing:None,mode,password,key,bytes:0}
    }
    fn feed(&mut self, mut data:&[u8])->Result<()> {
        while !data.is_empty() {
            let size=if self.bytes<DATA_BASE{HEADER_SLOT as usize}
                else{self.backing.as_ref().and_then(Backing::expected_page_size).ok_or(Error::Corrupt("missing snapshot page size"))? as usize};
            let n=data.len().min(size-self.pending.len());
            self.pending.extend_from_slice(&data[..n]);
            data=&data[n..];
            if self.pending.len()==size {
                if self.backing.is_none(){
                    let m=crate::decode_header(&self.pending)?;
                    if m.version!=self.mode{return Err(Error::Corrupt("snapshot mode mismatch"));}
                    let f=self.file.take().ok_or(Error::Corrupt("missing snapshot file"))?;
                    self.backing=Some(Backing::init_encrypted(f,self.mode,m.ps,self.password,self.key)?);
                }
                let backing=self.backing.as_mut().unwrap();
                backing.write_all(&self.pending)?;
                self.bytes=checked_add(self.bytes,self.pending.len() as u64)?;
                use zeroize::Zeroize;
                self.pending.as_mut_slice().zeroize();
                self.pending.clear();
            }
        }
        Ok(())
    }
    pub(crate) fn finish(mut self,expected:u64)->Result<()>{
        if self.bytes!=expected || !self.pending.is_empty(){return Err(Error::Corrupt("incomplete encrypted snapshot"));}
        self.backing.take().ok_or(Error::Corrupt("missing encrypted snapshot"))?.sync_all()?;
        Ok(())
    }
}
impl Write for SnapshotWriter<'_> {
    fn write(&mut self,buf:&[u8])->std::io::Result<usize>{
        self.feed(buf).map_err(std::io::Error::other)?;
        Ok(buf.len())
    }
    fn flush(&mut self)->std::io::Result<()>{Ok(())}
}
