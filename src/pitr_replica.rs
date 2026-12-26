//! Authenticated, bounded immutable archive segment shipping. The operator
//! transfers ciphertext bundles and independent checkpoint pins; this is not
//! consensus, synchronous commit, an automatic network daemon, or promotion.
use super::*;
pub(super) const REPLICA_MARKER:&str="REPLICA.MARKER";
const MARKER_MAGIC:&[u8;8]=b"ATREPL01";
const MARKER_BYTES:usize=8+24+PITR_CHECKPOINT_BYTES+16;
pub(super) fn marker_present(dir:&Path)->Result<bool>{
    match fs::symlink_metadata(dir.join(REPLICA_MARKER)){
        Ok(_)=>Ok(true),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(false),Err(e)=>Err(e.into()),
    }
}
fn read_replica_marker(dir:&Path,key:&[u8;32],base:PitrCheckpoint)->Result<()>{
    let mut f=private_file(&dir.join(REPLICA_MARKER),false,true)?;
    let mut b=[0u8;MARKER_BYTES];f.read_exact(&mut b)?;
    if f.read(&mut [0])?!=0||&b[..8]!=MARKER_MAGIC{return Err(Error::Corrupt("replica marker format"));}
    cipher(key).decrypt_in_place_detached(XNonce::from_slice(&b[8..32]),&b[..144],&mut [],Tag::from_slice(&b[144..]))
        .map_err(|_|Error::Corrupt("replica marker authentication"))?;
    if PitrCheckpoint::from_bytes(&b[32..144])?!=base{return Err(Error::Invalid("replica marker base differs from authenticated archive"));}
    Ok(())
}
pub(super) fn verify_marker_if_present(dir:&Path,key:&[u8;32],base:PitrCheckpoint)->Result<()>{
    if marker_present(dir)?{read_replica_marker(dir,key,base)?;}Ok(())
}
pub(super) fn verify_marker_required(dir:&Path,key:&[u8;32],base:PitrCheckpoint)->Result<()>{
    if !marker_present(dir)?{return Err(Error::Invalid("automatic follower requires an enrolled replica archive"));}
    read_replica_marker(dir,key,base)
}
fn ensure_replica_marker(dir:&Path,key:&[u8;32],base:PitrCheckpoint)->Result<()>{
    if marker_present(dir)?{read_replica_marker(dir,key,base)?;dirsync(dir)?;return Ok(());}
    let mut b=[0u8;MARKER_BYTES];b[..8].copy_from_slice(MARKER_MAGIC);random(&mut b[8..32])?;
    b[32..144].copy_from_slice(&base.to_bytes());
    let tag=cipher(key).encrypt_in_place_detached(XNonce::from_slice(&b[8..32]),&b[..144],&mut []).map_err(|_|auth_err())?;
    b[144..].copy_from_slice(&tag);
    let mut stage=tempfile::Builder::new().prefix(STAGE_PREFIX).tempfile_in(dir)?;
    stage.write_all(&b)?;stage.as_file().sync_all()?;
    stage.persist_noclobber(dir.join(REPLICA_MARKER)).map_err(|e|Error::Io(e.error))?;
    read_replica_marker(dir,key,base)?;dirsync(dir)?;Ok(())
}
const BUNDLE_MAGIC:&[u8;8]=b"ATPSHIP1";
const BUNDLE_HEADER:usize=256;
pub const MAX_BUNDLE_SEGMENTS:u64=256;
pub const MAX_BUNDLE_BYTES:u64=1u64<<40;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct ReplicaBundleReport{
    pub previous:Option<PitrCheckpoint>,pub target:PitrCheckpoint,pub segments:u64,pub bundle_bytes:u64,
}
#[derive(Clone,Copy)]
struct BundleHeader{previous:Option<PitrCheckpoint>,target:PitrCheckpoint,first:u64,count:u64}
impl BundleHeader{
    fn validate(self)->Result<()>{
        validate_checkpoint(self.target)?;
        if self.count==0||self.count>MAX_BUNDLE_SEGMENTS||
            self.first.checked_add(self.count-1)!=Some(self.target.generation){
            return Err(Error::Invalid("replica bundle generation/count bounds"));
        }
        if let Some(p)=self.previous{
            validate_checkpoint(p)?;
            if p.archive_identity!=self.target.archive_identity||p.database_identity!=self.target.database_identity||
                p.generation.checked_add(1)!=Some(self.first){
                return Err(Error::Invalid("replica bundle predecessor mismatch"));
            }
        }
        Ok(())
    }
    fn encode(self)->[u8;BUNDLE_HEADER]{
        let mut b=[0u8;BUNDLE_HEADER];b[..8].copy_from_slice(BUNDLE_MAGIC);
        if let Some(p)=self.previous{b[8]=1;b[32..144].copy_from_slice(&p.to_bytes());}
        b[16..24].copy_from_slice(&self.count.to_be_bytes());b[24..32].copy_from_slice(&self.first.to_be_bytes());
        b[144..256].copy_from_slice(&self.target.to_bytes());b
    }
    fn decode(b:&[u8;BUNDLE_HEADER])->Result<Self>{
        if &b[..8]!=BUNDLE_MAGIC||b[9..16]!=[0;7]{return Err(Error::Corrupt("replica bundle magic/reserved"));}
        let previous=match b[8]{
            0 if b[32..144]==[0;PITR_CHECKPOINT_BYTES]=>None,
            1=>Some(PitrCheckpoint::from_bytes(&b[32..144])?),
            _=>return Err(Error::Corrupt("replica bundle predecessor flag")),
        };
        let h=Self{previous,target:PitrCheckpoint::from_bytes(&b[144..256])?,
            count:u64::from_be_bytes(b[16..24].try_into().unwrap()),first:u64::from_be_bytes(b[24..32].try_into().unwrap())};
        h.validate()?;Ok(h)
    }
    fn report(self,bytes:u64)->ReplicaBundleReport{ReplicaBundleReport{previous:self.previous,target:self.target,segments:self.count,bundle_bytes:bytes}}
}
fn byte_budget(limit:u64,n:u64)->Result<()>{
    if limit<BUNDLE_HEADER as u64||limit>MAX_BUNDLE_BYTES||n>limit{return Err(Error::Invalid("replica bundle byte budget"));}
    Ok(())
}
fn account(total:u64,len:u64,limit:u64)->Result<u64>{
    let n=total.checked_add(8).and_then(|x|x.checked_add(len)).ok_or(Error::Invalid("replica bundle length overflow"))?;
    byte_budget(limit,n)?;Ok(n)
}
// Every transferred segment must be the exact contiguous generation chain.
// The independent terminal pin authenticates the whole prefix, not the
// untrusted bundle's self-asserted metadata.
fn transition(prior:Option<(Header,PitrCheckpoint)>,h:Header,cp:PitrCheckpoint,g:u64,base:bool)->Result<()>{
    if h.next.generation!=g||cp.generation!=g||h.kind!=if base{Kind::Base}else{Kind::Delta}{
        return Err(Error::Corrupt("replica bundle generation/role mismatch"));
    }
    match prior{
        None if base=>Ok(()),
        Some((old,prev)) if !base&&h.archive==old.archive&&h.database==old.database&&
            h.prior==old.next&&h.previous_digest==prev.segment_digest&&prev.generation.checked_add(1)==Some(g)=>{
            match (old.recorded_ms,h.recorded_ms){
                (None,None)=>Ok(()),(Some(a),Some(b)) if a<=b=>Ok(()),
                _=>Err(Error::Corrupt("replica bundle timestamp regression or format switch")),
            }
        },
        _=>Err(Error::Corrupt("replica bundle chain mismatch")),
    }
}
fn outside(dir:&Path,path:&Path)->Result<()>{
    if fs::canonicalize(crate::backup::parent_of(path))?.starts_with(dir){
        return Err(Error::Invalid("replica bundle must be outside archive"));
    }Ok(())
}
fn export_locked(dir:&Path,key:&[u8;32],after:Option<PitrCheckpoint>,target:PitrCheckpoint,
    output:&Path,max_bytes:u64,live_head:Option<PitrCheckpoint>)->Result<ReplicaBundleReport>{
    key_check(key)?;byte_budget(max_bytes,BUNDLE_HEADER as u64)?;crate::backup::require_new(output)?;outside(dir,output)?;
    // Authenticate every available segment, including later records. Pin the
    // exact online head where provided; reject a target on another branch.
    let verified=scan(dir,key,Some(live_head.unwrap_or(target)),Some(target.generation),None,|_,_,_|Ok(()))?;
    if verified.selected_checkpoint!=target||live_head.is_some_and(|h|h!=verified.inspection.head){
        return Err(Error::Invalid("replica bundle target or live head mismatch"));
    }
    let (first,mut previous)=if let Some(p)=after{
        if p.generation>=target.generation{return Err(Error::Invalid("replica bundle target must advance predecessor"));}
        let checked=scan(dir,key,Some(p),Some(p.generation),None,|_,_,_|Ok(()))?;
        if checked.selected_checkpoint!=p||checked.inspection.head!=verified.inspection.head{return Err(Error::Invalid("replica predecessor/source mismatch"));}
        (p.generation.checked_add(1).ok_or(Error::Invalid("replica predecessor exhausted"))?,Some((checked.selected,p)))
    }else{(verified.inspection.base_generation,None)};
    let count=target.generation.checked_sub(first).and_then(|v|v.checked_add(1)).ok_or(Error::Invalid("replica bundle generation count"))?;
    let header=BundleHeader{previous:after,target,first,count};header.validate()?;
    // A source recovered after interrupted publication may have a visible
    // valid prefix. Establish its directory durability before exporting.
    dirsync(dir)?;
    let mut stage=tempfile::NamedTempFile::new_in(crate::backup::parent_of(output))?;
    stage.write_all(&header.encode())?;
    let mut total=BUNDLE_HEADER as u64;let mut buffer=vec![0u8;CHUNK];
    for i in 0..count{
        let g=first.checked_add(i).ok_or(Error::Invalid("replica generation overflow"))?;
        let base=after.is_none()&&i==0;let file=if base{dir.join(BASE)}else{delta_path(dir,g)};
        let mut f=private_file(&file,false,false)?;
        let (h,cp,len)=read_segment(&mut f,key,if base{Kind::Base}else{Kind::Delta},|_,_,_|Ok(()))?;
        transition(previous,h,cp,g,base)?;if i+1==count&&cp!=target{return Err(Error::Invalid("replica terminal pin mismatch"));}
        total=account(total,len,max_bytes)?;stage.write_all(&len.to_be_bytes())?;
        f.seek(SeekFrom::Start(0))?;let mut remaining=len;let mut hash=Blake2b512::new();
        while remaining>0{
            let n=remaining.min(CHUNK as u64)as usize;f.read_exact(&mut buffer[..n])?;
            hash.update(&buffer[..n]);stage.write_all(&buffer[..n])?;remaining-=n as u64;
        }
        if f.read(&mut [0])?!=0||<[u8;64]>::from(hash.finalize())!=cp.segment_digest{
            return Err(Error::Corrupt("replica source segment changed during export"));
        }
        previous=Some((h,cp));
    }
    stage.as_file().sync_all()?;let (_,path)=stage.into_parts();crate::backup::publish(path,output)?;
    Ok(header.report(total))
}
/// Get an authenticated historical generation pin from the primary archive.
/// The caller supplies an independently retained minimum, usually its head.
pub fn archive_checkpoint_at(source:impl AsRef<Path>,key:&[u8;32],minimum:PitrCheckpoint,generation:u64)->Result<PitrCheckpoint>{
    key_check(key)?;let lock=ArchiveLock::open(source.as_ref())?;
    let chain=scan(&lock.dir,key,Some(minimum),Some(generation),None,|_,_,_|Ok(()))?;
    dirsync(&lock.dir)?;Ok(chain.selected_checkpoint)
}
fn live_checkpoint_at(db:&Db,generation:u64)->Result<PitrCheckpoint>{
    db.usable()?;let writer=db.pitr.as_ref().ok_or(Error::Invalid("no attached PITR archive"))?;
    if read_association(&db.file,&writer.marker)?!=writer.base||writer.meta!=db.m||writer.head.generation!=db.m.generation{
        return Err(Error::Invalid("replica checkpoint live archive/source mismatch"));
    }
    let chain=scan(&writer.archive.dir,&writer.key,Some(writer.head),Some(generation),None,|_,_,_|Ok(()))?;
    if chain.inspection.head!=writer.head{return Err(Error::Invalid("live archive exact head mismatch"));}
    Ok(chain.selected_checkpoint)
}
pub fn relational_archive_checkpoint_at(db:&RelDb,generation:u64)->Result<PitrCheckpoint>{
    live_checkpoint_at(&db.db,generation)
}
pub fn raw_archive_checkpoint_at(db:&JournalDb,generation:u64)->Result<PitrCheckpoint>{
    live_checkpoint_at(db.pitr_inner(),generation)
}
/// Export an exact externally pinned archive prefix or incremental suffix.
/// Transport the ciphertext bundle and trusted target checkpoint separately.
pub fn export_archive_bundle(source:impl AsRef<Path>,output:impl AsRef<Path>,key:&[u8;32],
    after:Option<PitrCheckpoint>,target:PitrCheckpoint,max_bytes:u64)->Result<ReplicaBundleReport>{
    key_check(key)?;let lock=ArchiveLock::open(source.as_ref())?;
    export_locked(&lock.dir,key,after,target,output.as_ref(),max_bytes,None)
}
fn export_live(db:&Db,output:&Path,after:Option<PitrCheckpoint>,target:PitrCheckpoint,max_bytes:u64)->Result<ReplicaBundleReport>{
    db.usable()?;let writer=db.pitr.as_ref().ok_or(Error::Invalid("no attached PITR archive"))?;
    if read_association(&db.file,&writer.marker)?!=writer.base||writer.meta!=db.m||writer.head.generation!=db.m.generation{
        return Err(Error::Invalid("replica export live archive/source mismatch"));
    }
    export_locked(&writer.archive.dir,&writer.key,after,target,output,max_bytes,Some(writer.head))
}
pub fn export_raw_archive_bundle(db:&JournalDb,output:impl AsRef<Path>,after:Option<PitrCheckpoint>,
    target:PitrCheckpoint,max_bytes:u64)->Result<ReplicaBundleReport>{
    export_live(db.pitr_inner(),output.as_ref(),after,target,max_bytes)
}
pub fn export_relational_archive_bundle(db:&RelDb,output:impl AsRef<Path>,after:Option<PitrCheckpoint>,
    target:PitrCheckpoint,max_bytes:u64)->Result<ReplicaBundleReport>{
    export_live(&db.db,output.as_ref(),after,target,max_bytes)
}
fn stage_capacity(dir:&Path,count:u64,bootstrap:bool)->Result<()>{
    let mut staging=0usize;
    for entry in fs::read_dir(dir)?{
        let entry=entry?;let n=entry.file_name();let name=n.to_str().ok_or(Error::Corrupt("replica directory name"))?;
        if name==LOCK||name==REPLICA_MARKER{continue;}
        if name.starts_with(STAGE_PREFIX){
            private_file(&entry.path(),false,true)?;staging+=1;
        }else if bootstrap{return Err(Error::Invalid("replica bootstrap directory is not empty"));}
    }
    if staging.checked_add(count as usize).is_none_or(|n|n>MAX_STAGING){return Err(Error::Invalid("replica staging file budget"));}
    Ok(())
}
/// Import only after obtaining independent expected target + previous pins.
/// A malformed bundle never publishes segments. Process crash or I/O failure
/// during publication may leave a durable, authenticated contiguous prefix;
/// inspect that prefix and export the remaining suffix with its exact pin.
pub fn import_archive_bundle(replica:impl AsRef<Path>,bundle:impl AsRef<Path>,key:&[u8;32],
    expected_previous:Option<PitrCheckpoint>,expected_target:PitrCheckpoint,max_bytes:u64)->Result<ReplicaBundleReport>{
    import_archive_bundle_pins(replica,bundle,key,expected_previous,expected_target,max_bytes,&[])
}
/// Verify every independently signed intermediate target while staging, not
/// after publication. A valid final pin cannot excuse a conflicting signed
/// intermediate pin. All existing native imports continue through this path.
pub(crate) fn import_archive_bundle_pins(replica:impl AsRef<Path>,bundle:impl AsRef<Path>,key:&[u8;32],
    expected_previous:Option<PitrCheckpoint>,expected_target:PitrCheckpoint,max_bytes:u64,
    incoming_pins:&[PitrCheckpoint])->Result<ReplicaBundleReport>{
    key_check(key)?;let path=replica.as_ref();let bundle=bundle.as_ref();
    let mut input=private_file(bundle,false,true)?;let file_len=input.metadata()?.len();byte_budget(max_bytes,file_len)?;
    let mut b=[0u8;BUNDLE_HEADER];input.read_exact(&mut b)?;let header=BundleHeader::decode(&b)?;
    if header.previous!=expected_previous||header.target!=expected_target{return Err(Error::Invalid("replica bundle independently trusted pins differ"));}
    if incoming_pins.len()>header.count as usize||
        incoming_pins.windows(2).any(|w|w[0].generation>=w[1].generation)||
        incoming_pins.iter().any(|p|p.generation<header.first||p.generation>expected_target.generation||
            p.archive_identity!=expected_target.archive_identity||p.database_identity!=expected_target.database_identity||
            p.generation==expected_target.generation&&*p!=expected_target){
        return Err(Error::Invalid("replica incoming independently signed pin range or order"));
    }
    // Require the transport package outside the archive. New archive
    // creation is only allowed at an explicit bootstrap with no predecessor.
    let bundle_path=fs::canonicalize(bundle)?;
    let lock=match fs::symlink_metadata(path){
        Ok(_)=>ArchiveLock::open(path)?,
        Err(e) if e.kind()==std::io::ErrorKind::NotFound&&expected_previous.is_none()=>{
            let prospective=fs::canonicalize(crate::backup::parent_of(path))?.join(path.file_name().ok_or(Error::Invalid("replica directory name"))?);
            if bundle_path.starts_with(&prospective){return Err(Error::Invalid("bundle inside replica archive"));}
            ArchiveLock::create(path)?
        },
        Err(e)=>return Err(e.into()),
    };
    if bundle_path.starts_with(&lock.dir){return Err(Error::Invalid("bundle inside replica archive"));}
    let mut existing_base=None;
    let mut previous=if let Some(cp)=expected_previous{
        if !marker_present(&lock.dir)?{return Err(Error::Invalid("destination is not an enrolled replica archive"));}
        let chain=scan(&lock.dir,key,Some(cp),None,None,|_,_,_|Ok(()))?;
        verify_marker_required(&lock.dir,key,chain.base_checkpoint)?;
        existing_base=Some(chain.base_checkpoint);
        if chain.inspection.head!=cp{return Err(Error::Invalid("replica current head differs from trusted predecessor"));}
        if chain.inspection.segments.checked_add(header.count).is_none_or(|n|n>MAX_SEGMENTS){
            return Err(Error::Invalid("replica archive segment limit"));
        }
        Some((chain.head,cp))
    }else{None};
    stage_capacity(&lock.dir,header.count,expected_previous.is_none())?;
    let mut total=BUNDLE_HEADER as u64;let mut staged=Vec::with_capacity(header.count as usize);let mut buffer=vec![0u8;CHUNK];
    let mut imported_base=None;
    for i in 0..header.count{
        let g=header.first.checked_add(i).ok_or(Error::Invalid("replica generation overflow"))?;
        let base=expected_previous.is_none()&&i==0;
        let target=if base{lock.dir.join(BASE)}else{delta_path(&lock.dir,g)};
        crate::backup::require_new(&target)?;
        let mut len=[0u8;8];input.read_exact(&mut len)?;let len=u64::from_be_bytes(len);
        if len<(HEADER_BYTES+TAG_BYTES)as u64{return Err(Error::Corrupt("replica bundle frame too short"));}
        total=account(total,len,max_bytes)?;
        if total>file_len{return Err(Error::Corrupt("replica bundle truncated frame"));}
        let mut stage=tempfile::Builder::new().prefix(STAGE_PREFIX).tempfile_in(&lock.dir)?;
        let mut remaining=len;
        while remaining>0{
            let n=remaining.min(CHUNK as u64)as usize;input.read_exact(&mut buffer[..n])?;stage.write_all(&buffer[..n])?;remaining-=n as u64;
        }
        stage.as_file().sync_all()?;
        let (h,cp,verified_len)=read_segment(stage.as_file_mut(),key,if base{Kind::Base}else{Kind::Delta},|_,_,_|Ok(()))?;
        if verified_len!=len{return Err(Error::Corrupt("replica segment length mismatch"));}
        transition(previous,h,cp,g,base)?;
        if let Ok(i)=incoming_pins.binary_search_by_key(&g,|p|p.generation){
            if incoming_pins[i]!=cp{return Err(Error::Invalid("replica intermediate independently signed pin mismatch"));}
        }
        if base{imported_base=Some(cp);}
        if i+1==header.count&&cp!=expected_target{return Err(Error::Invalid("replica terminal independently trusted pin mismatch"));}
        previous=Some((h,cp));staged.push((target,stage));
    }
    if total!=file_len||input.read(&mut [0])?!=0{return Err(Error::Corrupt("replica bundle trailing bytes"));}
    // Whole incoming suffix authenticated before first visible publication.
    // Each fsynced no-clobber segment leaves a recoverable prefix.
    #[cfg(test)] replica_crash("before_publish");
    if expected_previous.is_none(){ensure_replica_marker(&lock.dir,key,imported_base.ok_or(Error::Corrupt("missing replica base"))?)?;}
    else{verify_marker_required(&lock.dir,key,existing_base.ok_or(Error::Corrupt("missing replica predecessor base"))?)?;}
    #[cfg(test)] replica_crash("after_marker");
    for (target,stage) in staged{
        stage.persist_noclobber(target).map_err(|e|Error::Io(e.error))?;
        #[cfg(test)] replica_crash("after_publish");
        dirsync(&lock.dir)?;
        #[cfg(test)] replica_crash("after_sync");
    }
    let verified=scan(&lock.dir,key,Some(expected_target),None,None,|_,_,_|Ok(()))?;
    if verified.inspection.head!=expected_target{return Err(Error::Corrupt("replica verified target mismatch"));}
    Ok(header.report(total))
}
#[cfg(test)]
fn replica_crash(stage:&str){
    if std::env::var("ATOMDB_TEST_REPLICA_CRASH").ok().as_deref()==Some(stage){std::process::exit(95);}
}
#[cfg(test)]
mod tests{
    use super::*;
    use std::process::Command;
    const KEY:&[u8;32]=&[0x6a;32];const PW:&[u8]=b"disposable replica crash source";const OUT:&[u8]=b"disposable replica crash destination";
    const LIMIT:u64=16*1024*1024;
    #[test]
    #[ignore="intentional replica publication crash child"]
    fn replica_import_crash_child(){
        let dir=PathBuf::from(std::env::var_os("ATOMDB_TEST_REPLICA_DIRECTORY").unwrap());
        let target=PitrCheckpoint::from_bytes(&fs::read(dir.join("target")).unwrap()).unwrap();
        import_archive_bundle(dir.join("replica"),dir.join("bundle"),KEY,None,target,LIMIT).unwrap();
        panic!("replica import crash hook did not execute");
    }
    #[test]
    fn actual_replica_publication_crash_prefix_and_resumption(){
        for (stage,visible) in [("before_publish",false),("after_marker",false),("after_publish",true),("after_sync",true)]{
            let d=tempfile::tempdir().unwrap();let source=d.path().join("source");let archive=d.path().join("archive");let replica=d.path().join("replica");
            let bundle=d.path().join("bundle");let mut db=JournalDb::create(&source,4096,PW,None).unwrap();db.put(1,b"base").unwrap();
            let base=crate::pitr::create_raw_archive(&mut db,&archive,KEY).unwrap();db.put(2,b"second").unwrap();db.put(3,b"third").unwrap();
            let head=crate::pitr::raw_checkpoint(&db).unwrap();export_raw_archive_bundle(&db,&bundle,None,head,LIMIT).unwrap();drop(db);
            fs::write(d.path().join("target"),head.to_bytes()).unwrap();
            let before=fs::read(&source).unwrap();
            let out=Command::new(std::env::current_exe().unwrap())
                .args(["--exact","pitr::replica::tests::replica_import_crash_child","--ignored"])
                .env("ATOMDB_TEST_REPLICA_DIRECTORY",d.path()).env("ATOMDB_TEST_REPLICA_CRASH",stage)
                .current_dir(d.path()).output().unwrap();
            assert_eq!(out.status.code(),Some(95),"{stage}: {} {}",String::from_utf8_lossy(&out.stdout),String::from_utf8_lossy(&out.stderr));
            assert_eq!(replica.join(BASE).exists(),visible);
            if visible{
                assert_eq!(crate::pitr::inspect(&replica,KEY,Some(base)).unwrap().head,base);
                assert!(crate::pitr::inspect(&replica,KEY,Some(head)).is_err());
                assert!(import_archive_bundle(&replica,&bundle,KEY,None,head,LIMIT).is_err());
                let suffix=d.path().join("suffix");
                export_archive_bundle(&archive,&suffix,KEY,Some(base),head,LIMIT).unwrap();
                import_archive_bundle(&replica,&suffix,KEY,Some(base),head,LIMIT).unwrap();
            }else{
                assert!(crate::pitr::inspect(&replica,KEY,None).is_err());
                import_archive_bundle(&replica,&bundle,KEY,None,head,LIMIT).unwrap();
            }
            let verified=crate::pitr::inspect(&replica,KEY,Some(head)).unwrap();assert_eq!(verified.head,head);
            let out=d.path().join("restored");crate::pitr::recover(&replica,&out,head.generation,KEY,Some(head),OUT,None).unwrap();
            let mut db=Db::open_encrypted(&out,OUT,None).unwrap();assert_eq!(db.get(1).unwrap().unwrap(),b"base");
            assert_eq!(db.get(2).unwrap().unwrap(),b"second");assert_eq!(db.get(3).unwrap().unwrap(),b"third");
            assert_eq!(before,fs::read(&source).unwrap());
        }
    }
}
