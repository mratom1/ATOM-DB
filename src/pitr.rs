//! Authenticated, append-only physical COW page redo archive and explicit
//! generation recovery. Unix only: private directory lock, no-clobber commit
//! records and directory fsync are mandatory. This is not a logical SQL WAL.
//! A durable archive record is the redo decision; existing encrypted commit
//! intent keeps interrupted source writes fail-closed until explicit recovery.
use crate::{Db,Meta,Error,Result,VERSION,REL_VERSION,HEADER_SLOT,DATA_BASE,encode_header,decode_header,end_offset,
    encrypted_file::{Backing,random},journal::JournalDb,relational::RelDb};
use blake2::{Blake2b512,Digest};
use chacha20poly1305::{XChaCha20Poly1305,KeyInit,XNonce,Tag,aead::AeadInPlace};
use std::{fs::{self,File,OpenOptions,DirBuilder},io::{Read,Write,Seek,SeekFrom},path::{Path,PathBuf},
    os::unix::fs::{OpenOptionsExt,DirBuilderExt,MetadataExt,PermissionsExt}};
use zeroize::Zeroizing;

const MAGIC_V1:&[u8;8]=b"ATPITR01";
const MAGIC_V2:&[u8;8]=b"ATPITR02";
const MAX_RECORDED_MS:u64=(1u64<<56)-1;
fn recorded_time()->Result<u64>{
    #[cfg(test)]
    if let Some(ms)=TEST_CLOCK.with(|c|c.get()){
        return validate_recorded_time(ms);
    }
    let ms=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map_err(|_|Error::Invalid("PITR wall clock before Unix epoch"))?.as_millis();
    let ms=u64::try_from(ms).map_err(|_|Error::Invalid("PITR wall clock overflow"))?;
    validate_recorded_time(ms)
}
fn validate_recorded_time(ms:u64)->Result<u64>{
    if ms==0||ms>MAX_RECORDED_MS{return Err(Error::Invalid("PITR recorded millisecond out of bounds"));}
    Ok(ms)
}
#[cfg(test)]
thread_local!{static TEST_CLOCK:std::cell::Cell<Option<u64>>=const{std::cell::Cell::new(None)};}
const CHECKPOINT_MAGIC:&[u8;8]=b"ATPITCP1";
const LOCK:&str="PITR.LOCK";
const BASE:&str="base.pitr";
const STAGE_PREFIX:&str=".atom-pitr-stage-";
const MAX_STAGING:usize=1024;
const MAX_SEGMENTS:u64=1_000_000;
const CHUNK:usize=1024*1024;
const TAG_BYTES:usize=16;
const META_BYTES:usize=40;
const HEADER_BYTES:usize=128+2*META_BYTES;
pub const PITR_CHECKPOINT_BYTES:usize=8+16+16+8+64;

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct PitrCheckpoint{
    pub archive_identity:[u8;16],
    pub database_identity:[u8;16],
    pub generation:u64,
    pub segment_digest:[u8;64],
}
impl PitrCheckpoint{
    pub fn to_bytes(self)->[u8;PITR_CHECKPOINT_BYTES]{
        let mut b=[0u8;PITR_CHECKPOINT_BYTES];
        b[..8].copy_from_slice(CHECKPOINT_MAGIC);
        b[8..24].copy_from_slice(&self.archive_identity);b[24..40].copy_from_slice(&self.database_identity);
        b[40..48].copy_from_slice(&self.generation.to_be_bytes());b[48..112].copy_from_slice(&self.segment_digest);b
    }
    /// Parses only. Supply the bytes from an independently trusted checkpoint
    /// to inspect/open/recover to authenticate its exact place in the chain.
    pub fn from_bytes(b:&[u8])->Result<Self>{
        if b.len()!=PITR_CHECKPOINT_BYTES||&b[..8]!=CHECKPOINT_MAGIC{return Err(Error::Invalid("PITR checkpoint format"));}
        let c=Self{archive_identity:b[8..24].try_into().unwrap(),database_identity:b[24..40].try_into().unwrap(),
            generation:u64::from_be_bytes(b[40..48].try_into().unwrap()),segment_digest:b[48..112].try_into().unwrap()};
        validate_checkpoint(c)?;Ok(c)
    }
}
fn validate_checkpoint(c:PitrCheckpoint)->Result<()>{
    if c.archive_identity==[0;16]||c.database_identity==[0;16]{return Err(Error::Invalid("PITR checkpoint identity"));}
    Ok(())
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct PitrInspection{
    pub base_generation:u64,pub head:PitrCheckpoint,pub format_version:u32,pub page_size:u32,
    pub segments:u64,pub pages:u64,pub archive_bytes:u64,
    pub base_recorded_ms:Option<u64>,pub head_recorded_ms:Option<u64>,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct PitrRecoveryReport{
    pub selected:PitrCheckpoint,pub archive_head:PitrCheckpoint,
    pub destination_identity:[u8;16],pub format_version:u32,pub page_size:u32,
    pub records:u64,pub tables:u64,pub logical_bytes:u64,pub physical_bytes:u64,
    pub selected_recorded_ms:Option<u64>,pub head_recorded_ms:Option<u64>,
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Kind{Base,Delta}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Header{
    kind:Kind,archive:[u8;16],database:[u8;16],nonce_prefix:[u8;16],previous_digest:[u8;64],
    prior:Meta,next:Meta,recorded_ms:Option<u64>,
}
impl Header{
    fn encode(self)->[u8;HEADER_BYTES]{
        let mut h=[0u8;HEADER_BYTES];
        if let Some(ms)=self.recorded_ms{h[..8].copy_from_slice(MAGIC_V2);h[9..16].copy_from_slice(&ms.to_be_bytes()[1..]);}
        else{h[..8].copy_from_slice(MAGIC_V1);}
        h[8]=match self.kind{Kind::Base=>0,Kind::Delta=>1};
        h[16..32].copy_from_slice(&self.archive);h[32..48].copy_from_slice(&self.database);
        h[48..64].copy_from_slice(&self.nonce_prefix);h[64..128].copy_from_slice(&self.previous_digest);
        h[128..168].copy_from_slice(&meta_bytes(self.prior));h[168..208].copy_from_slice(&meta_bytes(self.next));h
    }
    fn decode(h:&[u8;HEADER_BYTES])->Result<Self>{
        let recorded_ms=if &h[..8]==MAGIC_V1&&h[9..16]==[0;7]{None}
            else if &h[..8]==MAGIC_V2{
                let mut bytes=[0u8;8];bytes[1..].copy_from_slice(&h[9..16]);
                Some(validate_recorded_time(u64::from_be_bytes(bytes)).map_err(|_|Error::Corrupt("invalid PITR recorded time"))?)
            }else{return Err(Error::Corrupt("PITR archive segment header"));};
        let v=Self{kind:match h[8]{0=>Kind::Base,1=>Kind::Delta,_=>return Err(Error::Corrupt("PITR segment kind"))},
            archive:h[16..32].try_into().unwrap(),database:h[32..48].try_into().unwrap(),nonce_prefix:h[48..64].try_into().unwrap(),
            previous_digest:h[64..128].try_into().unwrap(),prior:parse_meta(&h[128..168])?,next:parse_meta(&h[168..208])?,recorded_ms};
        v.validate()?;Ok(v)
    }
    fn validate(self)->Result<()>{
        if let Some(ms)=self.recorded_ms{validate_recorded_time(ms)?;}
        if self.archive==[0;16]||self.database==[0;16]||self.prior.version!=self.next.version||self.prior.ps!=self.next.ps||self.prior.pages>self.next.pages{
            return Err(Error::Corrupt("PITR identity or metadata mismatch"));
        }
        // Check both archived native metadata structures including bounds.
        for m in [self.prior,self.next]{if decode_header(&encode_header(m))?!=m{return Err(Error::Corrupt("PITR native header mismatch"));}}
        match self.kind{
            Kind::Base=>{
                if self.previous_digest!=[0;64]||
                    if self.next.generation==0{self.prior!=self.next}
                    else{self.prior.generation>=self.next.generation||
                        self.prior.generation!=0&&self.prior.generation%2==self.next.generation%2}{
                    return Err(Error::Corrupt("invalid PITR base superblock pair"));
                }
            }
            Kind::Delta=>{
                if self.prior.generation.checked_add(1)!=Some(self.next.generation)||
                    self.prior.root==self.next.root&&self.prior.pages==self.next.pages{
                    return Err(Error::Corrupt("invalid PITR COW generation transition"));
                }
            }
        }
        self.data_len()?;Ok(())
    }
    fn start_pages(self)->u64{if self.kind==Kind::Base{0}else{self.prior.pages}}
    fn start_offset(self)->Result<u64>{end_offset(self.start_pages(),self.next.ps)}
    fn data_len(self)->Result<u64>{
        self.next.pages.checked_sub(self.start_pages()).and_then(|n|n.checked_mul(self.next.ps as u64))
            .ok_or(Error::Corrupt("PITR segment byte length overflow"))
    }
    fn total_len(self)->Result<u64>{
        let data=self.data_len()?;
        let tags=data.div_ceil(CHUNK as u64).checked_add(1).and_then(|n|n.checked_mul(TAG_BYTES as u64))
            .ok_or(Error::Corrupt("PITR segment authentication length overflow"))?;
        data.checked_add(tags).and_then(|n|n.checked_add(HEADER_BYTES as u64)).ok_or(Error::Corrupt("PITR segment length overflow"))
    }
    fn checkpoint(self,digest:[u8;64])->PitrCheckpoint{
        PitrCheckpoint{archive_identity:self.archive,database_identity:self.database,generation:self.next.generation,segment_digest:digest}
    }
}
fn meta_bytes(m:Meta)->[u8;META_BYTES]{
    let mut b=[0u8;META_BYTES];b[..4].copy_from_slice(&m.version.to_be_bytes());b[4..8].copy_from_slice(&m.ps.to_be_bytes());
    b[8..16].copy_from_slice(&m.generation.to_be_bytes());b[16..24].copy_from_slice(&m.root.to_be_bytes());
    b[24..32].copy_from_slice(&m.pages.to_be_bytes());b[32..40].copy_from_slice(&m.count.to_be_bytes());b
}
fn parse_meta(b:&[u8])->Result<Meta>{
    let m=Meta{version:u32::from_be_bytes(b[..4].try_into().unwrap()),ps:u32::from_be_bytes(b[4..8].try_into().unwrap()),
        generation:u64::from_be_bytes(b[8..16].try_into().unwrap()),root:u64::from_be_bytes(b[16..24].try_into().unwrap()),
        pages:u64::from_be_bytes(b[24..32].try_into().unwrap()),count:u64::from_be_bytes(b[32..40].try_into().unwrap())};
    decode_header(&encode_header(m))
}
fn key_check(key:&[u8;32])->Result<()>{
    if key==&[0;32]{return Err(Error::Invalid("independent nonzero PITR archive key required"));}Ok(())
}
fn cipher(key:&[u8;32])->XChaCha20Poly1305{XChaCha20Poly1305::new_from_slice(key).expect("fixed archive key")}
fn nonce_aad(h:&[u8;HEADER_BYTES],idx:u64,len:usize,last:bool)->([u8;24],[u8;HEADER_BYTES+13]){
    let mut nonce=[0u8;24];nonce[..16].copy_from_slice(&h[48..64]);nonce[16..].copy_from_slice(&idx.to_le_bytes());
    let mut aad=[0u8;HEADER_BYTES+13];aad[..HEADER_BYTES].copy_from_slice(h);aad[HEADER_BYTES..HEADER_BYTES+8].copy_from_slice(&idx.to_le_bytes());
    aad[HEADER_BYTES+8..HEADER_BYTES+12].copy_from_slice(&(len as u32).to_le_bytes());aad[HEADER_BYTES+12]=u8::from(last);(nonce,aad)
}
fn auth_err()->Error{Error::Corrupt("PITR archive segment authentication failed")}
fn private_dir(path:&Path)->Result<PathBuf>{
    let m=fs::symlink_metadata(path)?;
    if !m.is_dir()||m.file_type().is_symlink()||m.permissions().mode()&0o077!=0{return Err(Error::Invalid("PITR archive directory must be private real directory"));}
    Ok(fs::canonicalize(path)?)
}
fn private_file(path:&Path,writable:bool,single_link:bool)->Result<File>{
    let m=fs::symlink_metadata(path)?;
    if !m.is_file()||m.file_type().is_symlink()||m.permissions().mode()&0o077!=0||single_link&&m.nlink()!=1{
        return Err(Error::Invalid("PITR archive file must be private regular file"));
    }
    let f=OpenOptions::new().read(true).write(writable).open(path)?;let opened=f.metadata()?;
    if !opened.is_file()||opened.permissions().mode()&0o077!=0||(m.dev(),m.ino())!=(opened.dev(),opened.ino())||single_link&&opened.nlink()!=1 {
        return Err(Error::Invalid("PITR archive file changed during open"));
    }
    Ok(f)
}
fn dirsync(dir:&Path)->Result<()>{File::open(dir)?.sync_all()?;Ok(())}
struct ArchiveLock{dir:PathBuf,_file:File}
impl ArchiveLock{
    fn create(path:&Path)->Result<Self>{
        DirBuilder::new().mode(0o700).create(path)?;
        let dir=private_dir(path)?;dirsync(crate::backup::parent_of(&dir))?;
        let file=OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(dir.join(LOCK))?;
        crate::lock_file(&file)?;dirsync(&dir)?;Ok(Self{dir,_file:file})
    }
    fn open(path:&Path)->Result<Self>{
        let dir=private_dir(path)?;let file=private_file(&dir.join(LOCK),true,true)?;
        if file.metadata()?.len()!=0{return Err(Error::Corrupt("PITR archive lock file"));}
        crate::lock_file(&file)?;Ok(Self{dir,_file:file})
    }
}
fn delta_path(dir:&Path,generation:u64)->PathBuf{dir.join(format!("generation-{generation:020}.pitr"))}
fn segment_path(dir:&Path,h:Header)->PathBuf{match h.kind{Kind::Base=>dir.join(BASE),Kind::Delta=>delta_path(dir,h.next.generation)}}
fn read_header(file:&mut File)->Result<([u8;HEADER_BYTES],Header)>{
    let mut h=[0u8;HEADER_BYTES];file.seek(SeekFrom::Start(0))?;file.read_exact(&mut h)?;
    let parsed=Header::decode(&h)?;
    if file.metadata()?.len()!=parsed.total_len()?{return Err(Error::Corrupt("truncated PITR segment or trailing bytes"));}
    Ok((h,parsed))
}
/// Stream all authenticated chunks with exact logical offsets; a caller
/// writing output must keep it non-published until chain verification.
fn read_segment(file:&mut File,key:&[u8;32],expected_kind:Kind,
    mut visitor:impl FnMut(Header,u64,&[u8])->Result<()>)->Result<(Header,PitrCheckpoint,u64)>{
    let (h,parsed)=read_header(file)?;
    if parsed.kind!=expected_kind{return Err(Error::Corrupt("PITR segment file role mismatch"));}
    let c=cipher(key);let mut hash=Blake2b512::new();hash.update(h);
    let mut bu=Zeroizing::new(vec![0u8;CHUNK]);let mut tag=[0u8;TAG_BYTES];let mut idx=0u64;
    let mut remaining=parsed.data_len()?;let mut pos=parsed.start_offset()?;
    while remaining>0{
        let n=remaining.min(CHUNK as u64)as usize;file.read_exact(&mut bu[..n])?;file.read_exact(&mut tag)?;
        hash.update(&bu[..n]);hash.update(tag);
        let (nonce,aad)=nonce_aad(&h,idx,n,false);
        c.decrypt_in_place_detached(XNonce::from_slice(&nonce),&aad,&mut bu[..n],Tag::from_slice(&tag)).map_err(|_|auth_err())?;
        visitor(parsed,pos,&bu[..n])?;
        pos=pos.checked_add(n as u64).ok_or(Error::Corrupt("PITR replay offset overflow"))?;
        remaining-=n as u64;idx=idx.checked_add(1).ok_or(Error::Corrupt("PITR chunk index overflow"))?;
    }
    file.read_exact(&mut tag)?;hash.update(tag);let (nonce,aad)=nonce_aad(&h,idx,0,true);
    c.decrypt_in_place_detached(XNonce::from_slice(&nonce),&aad,&mut [],Tag::from_slice(&tag)).map_err(|_|auth_err())?;
    let mut extra=[0];if file.read(&mut extra)?!=0{return Err(Error::Corrupt("PITR trailing bytes"));}
    if pos!=end_offset(parsed.next.pages,parsed.next.ps)?{return Err(Error::Corrupt("PITR replay boundary mismatch"));}
    Ok((parsed,parsed.checkpoint(hash.finalize().into()),parsed.total_len()?))
}
fn write_segment(storage:&mut Backing,dir:&Path,h:Header,key:&[u8;32])->Result<PitrCheckpoint>{
    h.validate()?;let target=segment_path(dir,h);crate::backup::require_new(&target)?;
    let header=h.encode();let c=cipher(key);let mut hash=Blake2b512::new();hash.update(header);
    let mut tmp=tempfile::Builder::new().prefix(STAGE_PREFIX).tempfile_in(dir)?;
    tmp.write_all(&header)?;
    storage.seek(SeekFrom::Start(h.start_offset()?))?;
    let mut bu=Zeroizing::new(vec![0u8;CHUNK]);let mut remaining=h.data_len()?;let mut index=0u64;
    while remaining>0{
        let n=remaining.min(CHUNK as u64)as usize;storage.read_exact(&mut bu[..n])?;
        let (nonce,aad)=nonce_aad(&header,index,n,false);
        let tag=c.encrypt_in_place_detached(XNonce::from_slice(&nonce),&aad,&mut bu[..n]).map_err(|_|auth_err())?;
        tmp.write_all(&bu[..n])?;tmp.write_all(&tag)?;hash.update(&bu[..n]);hash.update(tag);
        remaining-=n as u64;index=index.checked_add(1).ok_or(Error::Invalid("PITR chunk index overflow"))?;
    }
    let (nonce,aad)=nonce_aad(&header,index,0,true);
    let tag=c.encrypt_in_place_detached(XNonce::from_slice(&nonce),&aad,&mut []).map_err(|_|auth_err())?;
    tmp.write_all(&tag)?;hash.update(tag);tmp.as_file().sync_all()?;
    let expected=h.checkpoint(hash.finalize().into());
    let (verified,cp,_)=read_segment(tmp.as_file_mut(),key,h.kind,|_,_,_|Ok(()))?;
    if verified!=h||cp!=expected{return Err(Error::Corrupt("PITR written segment verification mismatch"));}
    #[cfg(test)] if h.kind==Kind::Delta{
        crash_at("before_archive_publish");
        if std::env::var("ATOMDB_TEST_PITR_CRASH").as_deref()==Ok("fail_before_archive_publish"){return Err(Error::Invalid("injected PITR prepublication failure"));}
    }
    tmp.persist_noclobber(&target).map_err(|e|Error::Io(e.error))?;
    #[cfg(test)] if h.kind==Kind::Delta{
        crash_at("after_archive_publish");
        if std::env::var("ATOMDB_TEST_PITR_CRASH").as_deref()==Ok("fail_after_archive_publish"){return Err(Error::Invalid("injected PITR uncertain directory sync"));}
    }
    dirsync(dir)?;
    Ok(cp)
}
fn directory_extent(dir:&Path,base:u64)->Result<u64>{
    let mut count=0u64;let mut max=base;let mut staging=0usize;
    for e in fs::read_dir(dir)?{
        let e=e?;let n=e.file_name();let name=n.to_str().ok_or(Error::Corrupt("PITR non-UTF8 archive entry"))?;
        if name==LOCK||name==BASE||name==replica::REPLICA_MARKER{continue;}
        if name.starts_with(STAGE_PREFIX){
            staging+=1;if staging>MAX_STAGING{return Err(Error::Corrupt("PITR staging file bound"));}
            private_file(&e.path(),false,false)?;continue;
        }
        let g=name.strip_prefix("generation-").and_then(|s|s.strip_suffix(".pitr"))
            .filter(|s|s.len()==20&&s.bytes().all(|b|b.is_ascii_digit())).ok_or(Error::Corrupt("unexpected PITR archive directory entry"))?;
        let epoch=g.parse::<u64>().map_err(|_|Error::Corrupt("PITR segment generation filename"))?;
        if epoch<=base{return Err(Error::Corrupt("invalid PITR delta generation filename"));}
        count=count.checked_add(1).ok_or(Error::Corrupt("PITR segment count overflow"))?;
        if count>=MAX_SEGMENTS{return Err(Error::Corrupt("PITR segment count bound"));}
        max=max.max(epoch);
    }
    if max-base!=count{return Err(Error::Corrupt("gap in PITR archive generations"));}
    Ok(max)
}
#[derive(Clone,Copy)]
enum Select{Generation(u64),RecordedTime(u64)}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct PitrTimeSelection{
    pub selected:PitrCheckpoint,pub selected_recorded_ms:u64,pub head:PitrCheckpoint,
    pub base_recorded_ms:u64,pub head_recorded_ms:u64,
}
struct Chain{
    inspection:PitrInspection,base_checkpoint:PitrCheckpoint,head:Header,selected:Header,selected_checkpoint:PitrCheckpoint,
}
/// Full scan validates the whole available chain. An explicit through limit
/// is used only for re-reading an already independently checked prefix into
/// a private staging database, and its selected checkpoint is compared.
fn scan(dir:&Path,key:&[u8;32],minimum:Option<PitrCheckpoint>,select:Option<u64>,through:Option<u64>,
    visitor:impl FnMut(Header,u64,&[u8])->Result<()>)->Result<Chain>{
    scan_select(dir,key,minimum,select.map(Select::Generation),through,visitor)
}
fn scan_select(dir:&Path,key:&[u8;32],minimum:Option<PitrCheckpoint>,select:Option<Select>,through:Option<u64>,
    visitor:impl FnMut(Header,u64,&[u8])->Result<()>)->Result<Chain>{
    scan_select_pins(dir,key,minimum,select,through,&[],visitor)
}
// Verify additional independently signed historical pins during the same
// streaming chain scan; no repeated whole-archive read per checkpoint.
fn scan_select_pins(dir:&Path,key:&[u8;32],minimum:Option<PitrCheckpoint>,select:Option<Select>,through:Option<u64>,
    pins:&[PitrCheckpoint],mut visitor:impl FnMut(Header,u64,&[u8])->Result<()>)->Result<Chain>{
    if let Some(c)=minimum{validate_checkpoint(c)?;}
    if pins.len()>1024||pins.windows(2).any(|w|w[0].generation>=w[1].generation){
        return Err(Error::Invalid("PITR historical pin order or count"));
    }
    for &pin in pins{validate_checkpoint(pin)?;}
    let mut basefile=private_file(&dir.join(BASE),false,false)?;
    let (_,base_header)=read_header(&mut basefile)?;if base_header.kind!=Kind::Base{return Err(Error::Corrupt("PITR base file role"));}
    let base=base_header.next.generation;let full_head=directory_extent(dir,base)?;let end=through.unwrap_or(full_head);
    let (selected,time)=match select{
        Some(Select::Generation(g))=>(g,None),
        Some(Select::RecordedTime(t))=>{
            if through.is_some(){return Err(Error::Invalid("PITR time selection requires full archive verification"));}
            (end,Some(validate_recorded_time(t)?))
        },None=>(end,None),
    };
    if end<base||end>full_head||selected<base||selected>end{return Err(Error::Invalid("requested PITR generation not archived"));}
    if pins.first().is_some_and(|p|p.generation<base)||pins.last().is_some_and(|p|p.generation>end){
        return Err(Error::Invalid("historical PITR pin outside available archive"));
    }
    let check_pin=|c:PitrCheckpoint|->Result<()>{
        if let Ok(i)=pins.binary_search_by_key(&c.generation,|p|p.generation){
            if pins[i]!=c{return Err(Error::Invalid("historical PITR checkpoint mismatch"));}
        }Ok(())
    };
    let (mut prior,mut head,mut bytes)=read_segment(&mut basefile,key,Kind::Base,&mut visitor)?;
    if prior!=base_header{return Err(Error::Corrupt("PITR base changed while reading"));}
    let base_checkpoint=head;
    check_pin(head)?;
    replica::verify_marker_if_present(dir,key,base_checkpoint)?;
    let base_recorded_ms=prior.recorded_ms;
    if time.is_some()&&base_recorded_ms.is_none(){return Err(Error::Invalid("legacy PITR archive has no authenticated recorded times"));}
    let mut wanted=if let Some(t)=time{prior.recorded_ms.filter(|ms|*ms<=t).map(|_|(prior,head))}
        else{(selected==base).then_some((prior,head))};
    let mut anchor_seen=minimum.is_none();
    if minimum.is_some_and(|c|c.generation==base){
        if minimum!=Some(head){return Err(Error::Invalid("externally trusted PITR checkpoint mismatch"));}
        anchor_seen=true;
    }
    let mut generation=base;
    while generation<end{
        generation=generation.checked_add(1).ok_or(Error::Corrupt("PITR generation overflow"))?;
        let mut f=private_file(&delta_path(dir,generation),false,false)?;
        // Authenticate and check transition's header before handing any pages
        // to the private staging consumer (no target overwrite possible).
        let (_,peek)=read_header(&mut f)?;
        if peek.kind!=Kind::Delta||peek.next.generation!=generation||peek.archive!=prior.archive||peek.database!=prior.database||
            peek.prior!=prior.next||peek.previous_digest!=head.segment_digest{
            return Err(Error::Corrupt("PITR archive chain mismatch"));
        }
        let (h,c,n)=read_segment(&mut f,key,Kind::Delta,&mut visitor)?;
        check_pin(c)?;
        if h!=peek{return Err(Error::Corrupt("PITR segment changed while reading"));}
        match (prior.recorded_ms,h.recorded_ms){
            (None,None)=>(),(Some(old),Some(new)) if old<=new=>(),
            _=>return Err(Error::Corrupt("PITR archive timestamp regression or format switch")),
        }
        bytes=bytes.checked_add(n).ok_or(Error::Corrupt("PITR archive byte count overflow"))?;
        if time.map_or(generation==selected,|t|h.recorded_ms.is_some_and(|ms|ms<=t)){wanted=Some((h,c));}
        if minimum.is_some_and(|m|m.generation==generation){
            if minimum!=Some(c){return Err(Error::Invalid("externally trusted PITR checkpoint mismatch"));}
            anchor_seen=true;
        }
        prior=h;head=c;
    }
    if !anchor_seen{return Err(Error::Invalid("PITR archive does not contain trusted checkpoint"));}
    if let Some(t)=time{
        if prior.recorded_ms.is_none_or(|ms|t>ms)||base_recorded_ms.is_none_or(|ms|t<ms){
            return Err(Error::Invalid("requested time outside authenticated PITR observation interval"));
        }
    }
    let (selected,selected_checkpoint)=wanted.ok_or(Error::Corrupt("selected PITR generation missing"))?;
    Ok(Chain{inspection:PitrInspection{base_generation:base,head,format_version:prior.next.version,page_size:prior.next.ps,
        segments:end-base+1,pages:prior.next.pages,archive_bytes:bytes,base_recorded_ms,head_recorded_ms:prior.recorded_ms},base_checkpoint,head:prior,selected,selected_checkpoint})
}
fn source_headers(db:&mut Db)->Result<(Meta,Meta)>{
    db.usable()?;if !db.file.encrypted()||db.header_degraded{return Err(Error::Invalid("PITR requires healthy encrypted native database"));}
    let mut b=Zeroizing::new(vec![0u8;HEADER_SLOT as usize]);let mut pair=[db.m;2];
    for slot in 0..2{
        db.file.seek(SeekFrom::Start(slot as u64*HEADER_SLOT))?;db.file.read_exact(&mut b)?;
        let m=decode_header(&b)?;if m.generation!=0&&m.generation%2!=slot as u64{return Err(Error::Corrupt("PITR source header parity"));}
        if m.version!=db.m.version||m.ps!=db.m.ps||m.pages>db.m.pages{return Err(Error::Corrupt("PITR source header mismatch"));}
        pair[slot]=m;
    }
    let selected=(db.m.generation%2)as usize;
    if pair[selected]!=db.m||pair[1-selected].generation>db.m.generation{return Err(Error::Corrupt("PITR source committed metadata mismatch"));}
    Ok((pair[1-selected],pair[selected]))
}
const ASSOCIATION_MAGIC:&[u8;8]=b"ATOPAS01";
const ASSOCIATION_BODY:usize=8+PITR_CHECKPOINT_BYTES;
const ASSOCIATION_LEN:usize=32+24+ASSOCIATION_BODY+16;
fn read_association(storage:&Backing,path:&Path)->Result<PitrCheckpoint>{
    let mut f=private_file(path,false,true)?;
    let mut bytes=[0u8;ASSOCIATION_LEN];f.read_exact(&mut bytes)?;
    if f.read(&mut [0u8;1])?!=0{return Err(Error::Corrupt("PITR association length"));}
    let body=storage.open_journal(&bytes,ASSOCIATION_BODY)?;
    if &body[..8]!=ASSOCIATION_MAGIC{return Err(Error::Corrupt("PITR association role"));}
    PitrCheckpoint::from_bytes(&body[8..])
}
fn publish_association(storage:&Backing,path:&Path,checkpoint:PitrCheckpoint)->Result<()>{
    crate::backup::require_new(path)?;
    let parent=crate::backup::parent_of(path);
    let mut body=Zeroizing::new(vec![0u8;ASSOCIATION_BODY]);
    body[..8].copy_from_slice(ASSOCIATION_MAGIC);body[8..].copy_from_slice(&checkpoint.to_bytes());
    let bytes=storage.seal_journal(&body)?;
    let mut stage=tempfile::NamedTempFile::new_in(parent)?;
    stage.write_all(&bytes)?;stage.as_file().sync_all()?;
    if read_association(storage,stage.path())?!=checkpoint{return Err(Error::Corrupt("PITR association readback"));}
    #[cfg(test)] crash_at("before_marker_publish");
    stage.persist_noclobber(path).map_err(|e|e.error)?;
    #[cfg(test)] crash_at("after_marker_publish");
    dirsync(parent)?;
    #[cfg(test)] crash_at("after_marker_sync");
    Ok(())
}
pub(crate) struct PitrWriter{archive:ArchiveLock,key:Zeroizing<[u8;32]>,head:PitrCheckpoint,meta:Meta,segments:u64,marker:PathBuf,base:PitrCheckpoint,last_recorded_ms:Option<u64>}
impl PitrWriter{
    fn create(db:&mut Db,dir:&Path,key:&[u8;32],marker:PathBuf)->Result<Self>{
        Self::create_with_recorded_time(db,dir,key,marker,Some(recorded_time()?))
    }
    fn create_with_recorded_time(db:&mut Db,dir:&Path,key:&[u8;32],marker:PathBuf,recorded_ms:Option<u64>)->Result<Self>{
        crate::backup::require_new(&marker)?;
        key_check(key)?;if db.pitr.is_some(){return Err(Error::Invalid("PITR archive already attached"));}
        let (prior,next)=source_headers(db)?;let (database,_)=db.file.anchor_metadata(next.pages)?;
        let mut archive_id=[0u8;16];random(&mut archive_id)?;let mut nonce=[0u8;16];random(&mut nonce)?;
        let h=Header{kind:Kind::Base,archive:archive_id,database,nonce_prefix:nonce,previous_digest:[0;64],prior,next,recorded_ms};h.validate()?;
        let archive=ArchiveLock::create(dir)?;let head=write_segment(&mut db.file,&archive.dir,h,key)?;
        publish_association(&db.file,&marker,head)?;
        Ok(Self{archive,key:Zeroizing::new(*key),head,meta:next,segments:1,marker,base:head,last_recorded_ms:recorded_ms})
    }
    fn open(db:&mut Db,dir:&Path,key:&[u8;32],minimum:Option<PitrCheckpoint>,marker:PathBuf)->Result<Self>{
        let base=read_association(&db.file,&marker)?;
        key_check(key)?;if db.pitr.is_some(){return Err(Error::Invalid("PITR archive already attached"));}
        let (prior,current)=source_headers(db)?;let (id,_)=db.file.anchor_metadata(current.pages)?;
        let archive=ArchiveLock::open(dir)?;
        if replica::marker_present(&archive.dir)?{return Err(Error::Invalid("read-only replica archive cannot attach as primary writer"));}
        let mut compare=Zeroizing::new(vec![0u8;CHUNK]);
        // The native DB file remains locked and no transaction can mutate its
        // committed COW prefix while every archived page is compared exactly.
        let chain=scan(&archive.dir,key,minimum,None,None,|h,pos,data|{
            if h.database!=id||h.next.version!=current.version||h.next.ps!=current.ps||h.next.generation>current.generation||h.next.pages>current.pages{
                return Err(Error::Invalid("PITR archive/source identity or generation mismatch"));
            }
            db.file.seek(SeekFrom::Start(pos))?;db.file.read_exact(&mut compare[..data.len()])?;
            if &compare[..data.len()]!=data{return Err(Error::Corrupt("PITR archive/source page prefix mismatch"));}Ok(())
        })?;
        if chain.base_checkpoint!=base||chain.head.database!=id||chain.head.next!=current||chain.head.prior!=prior{
            return Err(Error::Invalid("PITR archive head is not the exact source commit"));
        }
        dirsync(&archive.dir)?; // establish durability of any visible head
        dirsync(crate::backup::parent_of(&marker))?;
        Ok(Self{archive,key:Zeroizing::new(*key),head:chain.inspection.head,meta:current,segments:chain.inspection.segments,marker,base,last_recorded_ms:chain.head.recorded_ms})
    }
    /// Refuse backward clock observations before publishing any new native intent.
    pub(crate) fn next_recorded_time(&self)->Result<Option<u64>>{
        let Some(last)=self.last_recorded_ms else{return Ok(None);};
        let ms=recorded_time()?;
        if ms<last{return Err(Error::Invalid("PITR wall clock moved backwards; correct system clock before committing"));}
        Ok(Some(ms))
    }
    pub(crate) fn append(&mut self,storage:&mut Backing,prior:Meta,next:Meta,recorded_ms:Option<u64>)->Result<()>{
        if read_association(storage,&self.marker)?!=self.base||self.meta!=prior||self.head.generation!=prior.generation||self.segments>=MAX_SEGMENTS||
            storage.anchor_metadata(next.pages)?.0!=self.head.database_identity{
            return Err(Error::Invalid("PITR attached archive head mismatch or segment limit"));
        }
        match (self.last_recorded_ms,recorded_ms){
            (None,None)=>(),(Some(old),Some(new)) if old<=new=>(),
            _=>return Err(Error::Invalid("PITR archive timestamp regression or format switch")),
        }
        let mut nonce=[0u8;16];random(&mut nonce)?;
        let header=Header{kind:Kind::Delta,archive:self.head.archive_identity,database:self.head.database_identity,nonce_prefix:nonce,
            previous_digest:self.head.segment_digest,prior,next,recorded_ms};
        let head=write_segment(storage,&self.archive.dir,header,&self.key)?;
        self.head=head;self.meta=next;self.segments+=1;self.last_recorded_ms=recorded_ms;Ok(())
    }
    fn checkpoint(&self)->PitrCheckpoint{self.head}
}
fn create_attached(db:&mut Db,dir:&Path,key:&[u8;32],marker:PathBuf)->Result<PitrCheckpoint>{
    let writer=match PitrWriter::create(db,dir,key,marker){
        Ok(w)=>w,Err(e)=>{db.poisoned=true;return Err(e);}
    };
    let head=writer.checkpoint();db.pitr=Some(writer);Ok(head)
}
fn open_attached(db:&mut Db,dir:&Path,key:&[u8;32],minimum:Option<PitrCheckpoint>,marker:PathBuf)->Result<PitrCheckpoint>{
    let writer=match PitrWriter::open(db,dir,key,minimum,marker){
        Ok(w)=>w,Err(e)=>{db.poisoned=true;return Err(e);}
    };
    let head=writer.checkpoint();db.pitr=Some(writer);Ok(head)
}
/// Attach a new archive to an explicitly journaled raw database.
pub fn create_raw_archive(db:&mut JournalDb,dir:impl AsRef<Path>,key:&[u8;32])->Result<PitrCheckpoint>{
    if let Err(e)=db.check(){db.pitr_inner_mut().poisoned=true;return Err(e);}
    let marker=crate::journal::pitr_marker_from_journal(db.pitr_journal_path());
    create_attached(db.pitr_inner_mut(),dir.as_ref(),key,marker)
}
pub fn open_raw_archive(db:&mut JournalDb,dir:impl AsRef<Path>,key:&[u8;32],minimum:Option<PitrCheckpoint>)->Result<PitrCheckpoint>{
    if let Err(e)=db.check(){db.pitr_inner_mut().poisoned=true;return Err(e);}
    let marker=crate::journal::pitr_marker_from_journal(db.pitr_journal_path());
    open_attached(db.pitr_inner_mut(),dir.as_ref(),key,minimum,marker)
}
/// Journaled relational handles only. Regular SQL transactions on this
/// handle use the same COW commit integration, including atomic batches.
pub fn create_relational_archive(db:&mut RelDb,dir:impl AsRef<Path>,key:&[u8;32])->Result<PitrCheckpoint>{
    if let Err(e)=db.guard_managed_journal().and_then(|_|db.check()){db.db.poisoned=true;return Err(e);}
    let marker=crate::journal::pitr_marker_from_journal(db.pitr_journal_path()?);
    create_attached(&mut db.db,dir.as_ref(),key,marker)
}
pub fn open_relational_archive(db:&mut RelDb,dir:impl AsRef<Path>,key:&[u8;32],minimum:Option<PitrCheckpoint>)->Result<PitrCheckpoint>{
    if let Err(e)=db.guard_managed_journal().and_then(|_|db.check()){db.db.poisoned=true;return Err(e);}
    let marker=crate::journal::pitr_marker_from_journal(db.pitr_journal_path()?);
    open_attached(&mut db.db,dir.as_ref(),key,minimum,marker)
}
/// Dedicated source open; authenticated association remains held under the source lock.
pub fn open_raw_database(source:impl AsRef<Path>,source_password:&[u8],source_key:Option<&[u8;32]>,
    archive_dir:impl AsRef<Path>,archive_key:&[u8;32],minimum:Option<PitrCheckpoint>)->Result<JournalDb>{
    let mut db=JournalDb::open_for_pitr(source.as_ref(),source_password,source_key)?;
    open_raw_archive(&mut db,archive_dir,archive_key,minimum)?;
    Ok(db)
}
pub fn open_relational_database(source:impl AsRef<Path>,source_password:&[u8],source_key:Option<&[u8;32]>,
    archive_dir:impl AsRef<Path>,archive_key:&[u8;32],minimum:Option<PitrCheckpoint>)->Result<RelDb>{
    let source=source.as_ref();
    let mut db=RelDb::from_db(Db::open_encrypted_for_pitr(source,REL_VERSION,source_password,source_key)?)?.enable_managed_journal(source)?;
    open_relational_archive(&mut db,archive_dir,archive_key,minimum)?;
    Ok(db)
}
pub fn raw_checkpoint(db:&JournalDb)->Result<PitrCheckpoint>{
    let db=db.pitr_inner();db.usable()?;db.pitr.as_ref().map(PitrWriter::checkpoint).ok_or(Error::Invalid("no attached PITR archive"))
}
pub fn relational_checkpoint(db:&RelDb)->Result<PitrCheckpoint>{
    db.db.usable()?;db.db.pitr.as_ref().map(PitrWriter::checkpoint).ok_or(Error::Invalid("no attached PITR archive"))
}
/// Verify every record/AEAD frame and the complete available chain.
pub fn inspect(dir:impl AsRef<Path>,key:&[u8;32],minimum:Option<PitrCheckpoint>)->Result<PitrInspection>{
    key_check(key)?;let archive=ArchiveLock::open(dir.as_ref())?;
    let chain=scan(&archive.dir,key,minimum,None,None,|_,_,_|Ok(()))?;
    dirsync(&archive.dir)?;Ok(chain.inspection)
}
/// Authenticate an already enrolled replica, independently pinned floor and
/// at most 1024 sorted exact historical checkpoints in one locked scan.
/// Primary or unmarked archives are never eligible for automatic following.
pub fn inspect_replica(dir:impl AsRef<Path>,key:&[u8;32],minimum:PitrCheckpoint,historical:&[PitrCheckpoint])->Result<PitrInspection>{
    key_check(key)?;let archive=ArchiveLock::open(dir.as_ref())?;
    if !replica::marker_present(&archive.dir)?{return Err(Error::Invalid("automatic follower requires an enrolled replica archive"));}
    let chain=scan_select_pins(&archive.dir,key,Some(minimum),None,None,historical,|_,_,_|Ok(()))?;
    replica::verify_marker_required(&archive.dir,key,chain.base_checkpoint)?;
    dirsync(&archive.dir)?;Ok(chain.inspection)
}
/// Select the latest authenticated native generation observed at or before
/// the requested Unix millisecond. The requested time must be in the
/// recorded observation interval; timestamps are not trusted external time.
pub fn select_recorded_time(dir:impl AsRef<Path>,key:&[u8;32],minimum:Option<PitrCheckpoint>,milliseconds:u64)->Result<PitrTimeSelection>{
    key_check(key)?;let archive=ArchiveLock::open(dir.as_ref())?;
    let chain=scan_select(&archive.dir,key,minimum,Some(Select::RecordedTime(milliseconds)),None,|_,_,_|Ok(()))?;
    dirsync(&archive.dir)?;
    let unavailable=Error::Corrupt("PITR time observation missing");
    Ok(PitrTimeSelection{selected:chain.selected_checkpoint,selected_recorded_ms:chain.selected.recorded_ms.ok_or(Error::Corrupt("PITR selected time missing"))?,
        head:chain.inspection.head,base_recorded_ms:chain.inspection.base_recorded_ms.ok_or(unavailable)?,head_recorded_ms:chain.inspection.head_recorded_ms.ok_or(Error::Corrupt("PITR head time missing"))?})
}
/// Explicitly replay one archived generation to a new encrypted native file.
/// Complete chain authentication precedes any output; no source DB is needed
/// and no decrypted staging file exists. Fresh output crypto identity/DEK,
/// exact native selected/previous headers, page IDs, pages and row/schema data.
pub fn recover(dir:impl AsRef<Path>,destination:impl AsRef<Path>,generation:u64,key:&[u8;32],minimum:Option<PitrCheckpoint>,
    destination_password:&[u8],destination_key:Option<&[u8;32]>)->Result<PitrRecoveryReport>{
    recover_select(dir.as_ref(),destination.as_ref(),Select::Generation(generation),key,minimum,destination_password,destination_key)
}
/// Resolve a recorded time and restore while holding one continuous archive lock.
pub fn recover_recorded_time(dir:impl AsRef<Path>,destination:impl AsRef<Path>,milliseconds:u64,key:&[u8;32],minimum:Option<PitrCheckpoint>,
    destination_password:&[u8],destination_key:Option<&[u8;32]>)->Result<PitrRecoveryReport>{
    recover_select(dir.as_ref(),destination.as_ref(),Select::RecordedTime(milliseconds),key,minimum,destination_password,destination_key)
}
fn recover_select(dir:&Path,destination:&Path,selection:Select,key:&[u8;32],minimum:Option<PitrCheckpoint>,
    destination_password:&[u8],destination_key:Option<&[u8;32]>)->Result<PitrRecoveryReport>{
    key_check(key)?;
    if destination_key.is_some_and(|k|k==key){return Err(Error::Invalid("PITR archive/destination keys must be independent"));}
    if destination_password.is_empty()||destination_password.len()>1024{return Err(Error::Invalid("destination password length must be 1..1024 bytes"));}
    let dest=destination;crate::backup::require_new(dest)?;crate::journal::ensure_no_pending(dest)?;crate::journal::ensure_no_association(dest)?;
    let archive=ArchiveLock::open(dir)?;
    if fs::canonicalize(crate::backup::parent_of(dest))?.starts_with(&archive.dir){return Err(Error::Invalid("PITR recovery destination must be outside archive"));}
    let checked=scan_select(&archive.dir,key,minimum,Some(selection),None,|_,_,_|Ok(()))?;
    dirsync(&archive.dir)?;
    let selected=checked.selected;let checkpoint=checked.selected_checkpoint;let generation=checkpoint.generation;
    let (file,path)=tempfile::NamedTempFile::new_in(crate::backup::parent_of(dest))?.into_parts();
    let mut storage=Backing::init_rotatable(file,selected.next.version,selected.next.ps,destination_password,destination_key)?;
    let mut pair=[selected.prior;2];pair[(selected.next.generation%2)as usize]=selected.next;
    for m in pair{storage.write_all(&encode_header(m))?;}
    let mut expected_pos=DATA_BASE;
    let replay=scan(&archive.dir,key,None,Some(generation),Some(generation),|h,pos,data|{
        if pos!=expected_pos||data.len()%h.next.ps as usize!=0{return Err(Error::Corrupt("PITR replay/page alignment"));}
        for page in data.chunks_exact(h.next.ps as usize){storage.write_all(page)?;}
        expected_pos=expected_pos.checked_add(data.len()as u64).ok_or(Error::Corrupt("PITR replay offset overflow"))?;
        Ok(())
    })?;
    if replay.selected_checkpoint!=checkpoint||replay.selected!=selected||expected_pos!=end_offset(selected.next.pages,selected.next.ps)?{
        return Err(Error::Corrupt("PITR archive changed during replay"));
    }
    storage.sync_all()?;
    let mut compare=Zeroizing::new(vec![0u8;CHUNK]);
    let readback=scan(&archive.dir,key,None,Some(generation),Some(generation),|_,pos,data|{
        storage.seek(SeekFrom::Start(pos))?;storage.read_exact(&mut compare[..data.len()])?;
        if &compare[..data.len()]!=data{return Err(Error::Corrupt("PITR recovered page mismatch"));}Ok(())
    })?;
    if readback.selected_checkpoint!=checkpoint||readback.selected!=selected{return Err(Error::Corrupt("PITR archive changed during page verification"));}
    let mut db=Db::open_on(storage,selected.next.version)?;
    let (prior,next)=source_headers(&mut db)?;
    if prior!=selected.prior||next!=selected.next{return Err(Error::Corrupt("PITR recovered native header mismatch"));}
    let stats=db.stats()?;let (destination_identity,physical)=db.file.anchor_metadata(db.m.pages)?;
    if destination_identity==checkpoint.database_identity||stats.file_bytes!=stats.committed_bytes||stats.physical_file_bytes!=physical||stats.generation!=generation{
        return Err(Error::Corrupt("PITR recovered database identity/length mismatch"));
    }
    let (tables,records)=if stats.format_version==VERSION{(0,db.check()?)}else{
        let mut rel=RelDb::from_db(db)?;let counts=rel.check()?;db=rel.db;
        counts
    };
    drop(db);crate::backup::publish(path,dest)?;
    Ok(PitrRecoveryReport{selected:checkpoint,archive_head:checked.inspection.head,destination_identity,
        format_version:stats.format_version,page_size:stats.page_size,records,tables,
        logical_bytes:stats.committed_bytes,physical_bytes:stats.physical_file_bytes,selected_recorded_ms:selected.recorded_ms,head_recorded_ms:checked.inspection.head_recorded_ms})
}
#[cfg(test)]
pub(crate) fn crash_at(stage:&str){
    if std::env::var("ATOMDB_TEST_PITR_CRASH").ok().as_deref()==Some(stage){std::process::exit(93);}
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::process::Command;
    const PW:&[u8]=b"fixture native source password";
    const OUT:&[u8]=b"fixture destination password";
    const KEY:&[u8;32]=&[0x5a;32];
    fn pitr_open_crash(d:&Path)->Result<JournalDb>{open_raw_database(d.join("source"),PW,None,d.join("archive"),KEY,None)}
    #[test]
    #[ignore="real PITR publication crash child"]
    fn pitr_crash_child(){
        let d=PathBuf::from(std::env::var_os("ATOMDB_TEST_PITR_DIRECTORY").unwrap());
        let stage=std::env::var("ATOMDB_TEST_PITR_CRASH").unwrap();
        let mut db=pitr_open_crash(&d).unwrap();
        let result=db.write(|tx|{tx.put(1,b"updated")?;tx.put(2,&vec![0x42;25_000])?;Ok(())});
        if stage.starts_with("fail_"){
            assert!(result.is_err());assert!(db.stats().is_err());assert!(raw_checkpoint(&db).is_err());
            assert!(db.put(3,b"not a valid write after uncertainty").is_err());
        }else{panic!("PITR crash hook did not execute");}
    }
    #[test]
    #[ignore="PITR association initialization crash child"]
    fn pitr_initialization_child(){
        let d=PathBuf::from(std::env::var_os("ATOMDB_TEST_PITR_DIRECTORY").unwrap());
        let mut db=JournalDb::open(d.join("source"),PW,None).unwrap();
        create_raw_archive(&mut db,d.join("archive"),KEY).unwrap();
        panic!("PITR association crash hook did not execute");
    }
    #[test]
    fn association_initialization_publication_crash_windows(){
        for (stage,marked) in [("before_marker_publish",false),("after_marker_publish",true),("after_marker_sync",true)]{
            let d=tempfile::tempdir().unwrap();let source=d.path().join("source");let archive=d.path().join("archive");
            let mut db=JournalDb::create(&source,4096,PW,None).unwrap();db.put(1,b"source").unwrap();drop(db);
            let output=Command::new(std::env::current_exe().unwrap()).args(["--exact","pitr::tests::pitr_initialization_child","--ignored"])
                .env("ATOMDB_TEST_PITR_DIRECTORY",d.path()).env("ATOMDB_TEST_PITR_CRASH",stage).current_dir(d.path()).output().unwrap();
            assert_eq!(output.status.code(),Some(93),"{stage}: {} {}",String::from_utf8_lossy(&output.stdout),String::from_utf8_lossy(&output.stderr));
            assert_eq!(crate::journal::pitr_association_path(&source).unwrap().exists(),marked);
            assert_eq!(JournalDb::open(&source,PW,None).is_err(),marked);
            assert_eq!(inspect(&archive,KEY,None).unwrap().head.generation,1);
            let reopened=pitr_open_crash(d.path());assert_eq!(reopened.is_ok(),marked);
            if let Ok(mut db)=reopened{db.put(2,b"post-init").unwrap();assert_eq!(raw_checkpoint(&db).unwrap().generation,2);}
        }
    }
    #[test]
    fn real_pitr_crash_and_uncertain_archive_publication_recovery(){
        for (stage,published,header_committed) in [
            ("before_archive_publish",false,false),("after_archive_publish",true,false),
            ("after_archive_sync",true,false),("after_source_header",true,true),
            ("fail_before_archive_publish",false,false),("fail_after_archive_publish",true,false),
        ]{
            let d=tempfile::tempdir().unwrap();let source=d.path().join("source");let archive=d.path().join("archive");
            let mut db=JournalDb::create(&source,4096,PW,None).unwrap();db.put(1,b"base").unwrap();
            let first=create_raw_archive(&mut db,&archive,KEY).unwrap();drop(db);
            let mut command=Command::new(std::env::current_exe().unwrap());
            command.args(["--exact","pitr::tests::pitr_crash_child","--ignored"]).env("ATOMDB_TEST_PITR_DIRECTORY",d.path()).env("ATOMDB_TEST_PITR_CRASH",stage).current_dir(d.path());
            if header_committed{command.env("ATOMDB_JOURNAL_TEST_CRASH","after_header");}
            let output=command.output().unwrap();
            if stage.starts_with("fail_"){assert!(output.status.success(),"{stage}: {} {}",String::from_utf8_lossy(&output.stdout),String::from_utf8_lossy(&output.stderr));}
            else if header_committed{assert!(!output.status.success());}
            else{assert_eq!(output.status.code(),Some(93),"{stage}: {} {}",String::from_utf8_lossy(&output.stdout),String::from_utf8_lossy(&output.stderr));}
            // Existing journal remains available to inspect exact pending
            // native intent; normal source open is always fail-closed.
            assert!(crate::journal::sidecar_path(&source).unwrap().exists());
            assert!(JournalDb::open(&source,PW,None).is_err());
            assert!(pitr_open_crash(d.path()).is_err());
            let forbidden=d.path().join("native-recovery");
            assert!(crate::journal::recover_raw(&source,&forbidden,2,PW,None,OUT,None).is_err());assert!(!forbidden.exists());
            let info=crate::journal::inspect(&source,PW,None).unwrap();
            assert_eq!(info.intended_generation,2);assert_eq!(info.records,2);
            assert_eq!(info.state,if header_committed{crate::journal::JournalState::HeaderAlreadyCommitted}else{crate::journal::JournalState::PendingHeaderPublication});
            let checked=inspect(&archive,KEY,Some(first)).unwrap();
            assert_eq!(checked.head.generation,if published{2}else{1});
            let original=fs::read(&source).unwrap();let pending=fs::read(crate::journal::sidecar_path(&source).unwrap()).unwrap();
            let output_path=d.path().join("recovered");
            let restored=recover(&archive,&output_path,checked.head.generation,KEY,Some(checked.head),OUT,None).unwrap();
            assert_eq!(restored.records,if published{2}else{1});
            let mut recovered=Db::open_encrypted(&output_path,OUT,None).unwrap();
            if published{
                assert_eq!(recovered.get(1).unwrap().unwrap(),b"updated");assert_eq!(recovered.get(2).unwrap().unwrap(),vec![0x42;25_000]);
            }else{
                assert_eq!(recovered.get(1).unwrap().unwrap(),b"base");assert!(recovered.get(2).unwrap().is_none());
                assert!(recover(&archive,d.path().join("unarchived"),2,KEY,None,OUT,None).is_err());
            }
            assert!(recovered.get(3).unwrap().is_none());drop(recovered);
            assert_eq!(fs::read(&source).unwrap(),original);
            assert_eq!(fs::read(crate::journal::sidecar_path(&source).unwrap()).unwrap(),pending);
        }
    }
    struct ClockReset;
    impl Drop for ClockReset{fn drop(&mut self){TEST_CLOCK.with(|c|c.set(None));}}
    fn test_time(ms:u64){TEST_CLOCK.with(|c|c.set(Some(ms)));}
    #[test]
    fn recorded_time_selection_restore_and_clock_regression(){
        let _clock=ClockReset;
        let d=tempfile::tempdir().unwrap();let source=d.path().join("source");let archive=d.path().join("archive");
        let mut db=JournalDb::create(&source,4096,PW,None).unwrap();
        db.put(1,b"base").unwrap();
        test_time(1000);
        let base=create_raw_archive(&mut db,&archive,KEY).unwrap();
        test_time(2000);db.put(1,b"first").unwrap();
        let first=raw_checkpoint(&db).unwrap();
        db.put(2,"မြန်မာ".as_bytes()).unwrap();let tie=raw_checkpoint(&db).unwrap();
        assert_eq!(tie.generation,first.generation+1);
        // An observed backward clock must not publish native intent or advance
        // generation; the same handle can commit after the clock is corrected.
        test_time(1999);assert!(db.put(3,b"must not commit").is_err());
        assert_eq!(raw_checkpoint(&db).unwrap(),tie);assert!(db.get(3).unwrap().is_none());
        assert!(!crate::journal::sidecar_path(&source).unwrap().exists());
        test_time(3000);db.delete(1).unwrap();let head=raw_checkpoint(&db).unwrap();drop(db);
        let info=inspect(&archive,KEY,Some(head)).unwrap();assert_eq!(info.base_recorded_ms,Some(1000));assert_eq!(info.head_recorded_ms,Some(3000));
        for (ms,cp,seen) in [(1000,base,1000),(1999,base,1000),(2000,tie,2000),(2999,tie,2000),(3000,head,3000)]{
            let r=select_recorded_time(&archive,KEY,Some(head),ms).unwrap();
            assert_eq!(r.selected,cp);assert_eq!(r.selected_recorded_ms,seen);assert_eq!(r.head,head);
        }
        for invalid in [0,999,3001,MAX_RECORDED_MS+1]{
            assert!(select_recorded_time(&archive,KEY,Some(head),invalid).is_err());
            let dest=d.path().join(format!("invalid-{invalid}"));
            assert!(recover_recorded_time(&archive,&dest,invalid,KEY,Some(head),OUT,None).is_err());assert!(!dest.exists());
        }
        let before=fs::read(&source).unwrap();
        let dest=d.path().join("restored");let r=recover_recorded_time(&archive,&dest,2500,KEY,Some(head),OUT,None).unwrap();
        assert_eq!(r.selected,tie);assert_eq!(r.selected_recorded_ms,Some(2000));assert_eq!(r.head_recorded_ms,Some(3000));
        let mut restored=Db::open_encrypted(&dest,OUT,None).unwrap();
        assert_eq!(restored.get(1).unwrap().unwrap(),b"first");
        assert_eq!(restored.get(2).unwrap().unwrap(),"မြန်မာ".as_bytes());assert!(restored.get(3).unwrap().is_none());
        assert_eq!(fs::read(&source).unwrap(),before);
        // Timestamp bytes, including base and delta, are bound to AEAD.
        let delta=delta_path(&archive,head.generation);let mut bad=fs::read(&delta).unwrap();bad[15]^=1;fs::write(&delta,&bad).unwrap();
        assert!(select_recorded_time(&archive,KEY,Some(base),2000).is_err());
        let failed=d.path().join("tampered-restore");assert!(recover_recorded_time(&archive,&failed,2000,KEY,Some(base),OUT,None).is_err());assert!(!failed.exists());
    }
    #[test]
    fn legacy_v1_archive_read_append_recover_without_invented_times(){
        let _clock=ClockReset;test_time(9000);
        let d=tempfile::tempdir().unwrap();let source=d.path().join("source");let archive=d.path().join("archive");
        let mut db=JournalDb::create(&source,4096,PW,None).unwrap();db.put(1,b"legacy").unwrap();
        let marker=crate::journal::pitr_association_path(&source).unwrap();
        let writer=PitrWriter::create_with_recorded_time(db.pitr_inner_mut(),&archive,KEY,marker,None).unwrap();
        let base=writer.checkpoint();db.pitr_inner_mut().pitr=Some(writer);drop(db);
        assert_eq!(&fs::read(archive.join(BASE)).unwrap()[..8],MAGIC_V1);
        let mut db=open_raw_database(&source,PW,None,&archive,KEY,Some(base)).unwrap();
        test_time(1);db.put(2,b"legacy append").unwrap();let head=raw_checkpoint(&db).unwrap();drop(db);
        assert_eq!(&fs::read(delta_path(&archive,head.generation)).unwrap()[..8],MAGIC_V1);
        let info=inspect(&archive,KEY,Some(head)).unwrap();assert_eq!(info.base_recorded_ms,None);assert_eq!(info.head_recorded_ms,None);
        assert!(select_recorded_time(&archive,KEY,Some(head),9000).is_err());
        let failed=d.path().join("invalid");assert!(recover_recorded_time(&archive,&failed,9000,KEY,Some(head),OUT,None).is_err());assert!(!failed.exists());
        let dest=d.path().join("legacy-restore");let r=recover(&archive,&dest,head.generation,KEY,Some(head),OUT,None).unwrap();
        assert_eq!(r.selected_recorded_ms,None);let mut restored=Db::open_encrypted(&dest,OUT,None).unwrap();
        assert_eq!(restored.get(1).unwrap().unwrap(),b"legacy");assert_eq!(restored.get(2).unwrap().unwrap(),b"legacy append");
    }
    #[test]
    fn authenticated_time_chain_rejects_regression_and_mixed_versions(){
        let _clock=ClockReset;
        let d=tempfile::tempdir().unwrap();let source=d.path().join("source");let archive=d.path().join("archive");
        let mut db=JournalDb::create(&source,4096,PW,None).unwrap();db.put(1,b"base").unwrap();
        test_time(1000);create_raw_archive(&mut db,&archive,KEY).unwrap();
        test_time(2000);db.put(2,b"next").unwrap();let head=raw_checkpoint(&db).unwrap();drop(db);
        let mut basefile=private_file(&archive.join(BASE),false,false).unwrap();let (_,base_h)=read_header(&mut basefile).unwrap();
        let mut deltafile=private_file(&delta_path(&archive,head.generation),false,false).unwrap();let (_,delta_h)=read_header(&mut deltafile).unwrap();
        let mut native=Backing::open_encrypted(&source,VERSION,PW,None).unwrap();
        for (idx,invalid_time) in [Some(999),None].into_iter().enumerate(){
            let other=d.path().join(format!("invalid-{idx}"));let lock=ArchiveLock::create(&other).unwrap();
            let mut h=base_h;random(&mut h.nonce_prefix).unwrap();let base=write_segment(&mut native,&lock.dir,h,KEY).unwrap();
            let mut h=delta_h;h.recorded_ms=invalid_time;h.previous_digest=base.segment_digest;random(&mut h.nonce_prefix).unwrap();
            let cp=write_segment(&mut native,&lock.dir,h,KEY).unwrap();drop(lock);
            assert!(inspect(&other,KEY,Some(cp)).is_err());assert!(select_recorded_time(&other,KEY,Some(cp),1000).is_err());
        }
    }

}

#[path="pitr_replica.rs"]
mod replica;
pub use replica::{ReplicaBundleReport,MAX_BUNDLE_BYTES,MAX_BUNDLE_SEGMENTS,
    archive_checkpoint_at,raw_archive_checkpoint_at,relational_archive_checkpoint_at,
    export_archive_bundle,export_raw_archive_bundle,export_relational_archive_bundle,import_archive_bundle};
#[cfg(feature="server-pq")]
pub(crate) use replica::import_archive_bundle_pins;
