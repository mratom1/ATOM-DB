//! Strict PQ authenticated, independently pinned physical replica pull.
//! One bounded spool per server; no remote paths or archive-key transmission.
use super::*;
use crate::pitr::{PitrCheckpoint,ReplicaBundleReport,PITR_CHECKPOINT_BYTES,MAX_BUNDLE_BYTES,MAX_BUNDLE_SEGMENTS};
use std::path::PathBuf;

const BEGIN:u8=24;
const NEXT:u8=25;
const CANCEL:u8=26;
const DISCOVER:u8=27;
const CHUNK:usize=128*1024;
const MAX_LIFETIME:Duration=Duration::from_secs(900);
const BEGIN_BYTES:usize=1+8+1+2*PITR_CHECKPOINT_BYTES;
const MIN_BYTES:u64=256;

/// Local operator grants full-archive pull to explicitly named AUTH3 admins.
/// The storage directory must be private and empty on server start; a crash
/// can leave encrypted staging, which the operator must reconcile explicitly.
pub struct ReplicaPullOptions{
    pub account:String,
    pub spool_directory:PathBuf,
    pub max_bundle_bytes:u64,
}
pub(super) struct PullState{
    account:String,spool:PathBuf,max:u64,active:Arc<AtomicUsize>,_lock:tempfile::TempPath,
}
impl PullState{
    pub(super) fn new(options:ReplicaPullOptions,users:&Users)->Result<Self>{
        use std::os::unix::fs::PermissionsExt;
        if !(MIN_BYTES..=MAX_BUNDLE_BYTES).contains(&options.max_bundle_bytes)||
            !username(&options.account)||!users.users.get(&options.account).is_some_and(|u|u.role==Role::Admin&&u.tables.is_empty()&&u.signing_key.is_some()){
            return Err(Error::Invalid("replica pull requires named full AUTH3 admin and explicit byte budget"));
        }
        let m=fs::symlink_metadata(&options.spool_directory)?;
        if !m.is_dir()||m.permissions().mode()&0o077!=0||fs::read_dir(&options.spool_directory)?.next().is_some(){
            return Err(Error::Invalid("replica spool must be a private empty directory"));
        }
        let spool=fs::canonicalize(options.spool_directory)?;
        let lock=spool.join("PULL.LOCK");
        let mut stage=tempfile::NamedTempFile::new_in(&spool)?;
        stage.write_all(b"ATOMDB-REPLICA-PULL")?;
        let (_,temp_path)=stage.into_parts();
        // No clobber is essential if two operators race to bind the same spool.
        temp_path.persist_noclobber(&lock).map_err(|e|Error::Io(e.error))?;
        let lock=tempfile::TempPath::from_path(lock);
        Ok(Self{account:options.account,spool,max:options.max_bundle_bytes,active:Arc::new(AtomicUsize::new(0)),_lock:lock})
    }
}
pub(super) struct Transfer{
    file:File,_directory:tempfile::TempDir,_reservation:Guard,length:u64,offset:u64,deadline:Instant,
}
fn request(after:Option<PitrCheckpoint>,target:PitrCheckpoint,max:u64)->Vec<u8>{
    let mut b=Vec::with_capacity(BEGIN_BYTES);b.push(BEGIN);b.extend_from_slice(&max.to_be_bytes());
    b.push(u8::from(after.is_some()));b.extend_from_slice(&after.map(PitrCheckpoint::to_bytes).unwrap_or([0;PITR_CHECKPOINT_BYTES]));
    b.extend_from_slice(&target.to_bytes());b
}
fn parse(b:&[u8])->Result<(Option<PitrCheckpoint>,PitrCheckpoint,u64)>{
    if b.len()!=BEGIN_BYTES||b[0]!=BEGIN{return Err(Error::Invalid("replica pull start frame"));}
    let max=u64::from_be_bytes(b[1..9].try_into().unwrap());
    if !(MIN_BYTES..=MAX_BUNDLE_BYTES).contains(&max){return Err(Error::Invalid("replica pull byte budget"));}
    let after=match b[9]{0 if b[10..10+PITR_CHECKPOINT_BYTES]==[0;PITR_CHECKPOINT_BYTES]=>None,
        1=>Some(PitrCheckpoint::from_bytes(&b[10..10+PITR_CHECKPOINT_BYTES])?),_=>return Err(Error::Invalid("replica predecessor flag"))};
    let target=PitrCheckpoint::from_bytes(&b[10+PITR_CHECKPOINT_BYTES..])?;
    if after.is_some_and(|p|p.archive_identity!=target.archive_identity||p.database_identity!=target.database_identity||p.generation>=target.generation){
        return Err(Error::Invalid("replica predecessor pin mismatch"));
    }
    Ok((after,target,max))
}
fn discover_request(after:PitrCheckpoint)->Vec<u8>{
    let mut b=Vec::with_capacity(1+PITR_CHECKPOINT_BYTES);b.push(DISCOVER);b.extend_from_slice(&after.to_bytes());b
}
fn parse_discover(b:&[u8])->Result<PitrCheckpoint>{
    if b.len()!=1+PITR_CHECKPOINT_BYTES||b[0]!=DISCOVER{return Err(Error::Invalid("replica discovery frame"));}
    PitrCheckpoint::from_bytes(&b[1..])
}
fn check_proposal(after:PitrCheckpoint,target:PitrCheckpoint)->Result<PitrCheckpoint>{
    if after.archive_identity!=target.archive_identity||after.database_identity!=target.database_identity||
        target.generation<after.generation||target.generation-after.generation>MAX_BUNDLE_SEGMENTS||
        (target.generation==after.generation&&target!=after){
        return Err(Error::Invalid("replica discovery identity, rollback, fork or bridge mismatch"));
    }
    Ok(target)
}
fn discover(db:&SharedRelDb,after:PitrCheckpoint)->Result<PitrCheckpoint>{
    // Select the durable head or a bounded exact historical bridge under
    // the same native owner lock. Never accept an unverified predecessor.
    db.managed_access(|native|{
        let head=crate::pitr::relational_checkpoint(native)?;
        if after.archive_identity!=head.archive_identity||after.database_identity!=head.database_identity||
            after.generation>head.generation{return Err(Error::Invalid("replica discovery predecessor identity or generation"));}
        if after.generation==head.generation{return check_proposal(after,head);}
        let predecessor=crate::pitr::relational_archive_checkpoint_at(native,after.generation)?;
        if predecessor!=after{return Err(Error::Invalid("replica discovery predecessor fork"));}
        let target=if head.generation-after.generation>MAX_BUNDLE_SEGMENTS{
            crate::pitr::relational_archive_checkpoint_at(native,after.generation+MAX_BUNDLE_SEGMENTS)?
        }else{head};
        check_proposal(after,target)
    })
}
pub(super) fn is_command(cmd:u8)->bool{matches!(cmd,BEGIN|NEXT|CANCEL|DISCOVER)}
impl State{
    pub(super) fn pull_command(&self,db:&SharedRelDb,principal:&Principal,peer:IpAddr,name:&str,frame:&[u8],
        stream:&mut StreamOwned<ServerConnection,DeadlineSocket>,transfer:&mut Option<Transfer>)->Result<()>{
        // Every request is called under the current AUTH3 admission guard.
        // Reload invalidates the old epoch before the next chunk.
        let respond=|status,data:&[u8],stream:&mut StreamOwned<ServerConnection,DeadlineSocket>|{
            stream.sock.reset();reply(stream,status,data)
        };
        let Some(config)=self.pull.as_ref().filter(|p|p.account==name&&principal.role==Role::Admin&&principal.ids.is_empty()&&principal.signing_key.is_some())else{
            *transfer=None;self.audit.log(peer,name,"replica_pull","denied")?;return respond(DENIED,&[],stream);
        };
        match frame[0]{
            DISCOVER=>{
                if transfer.is_some(){*transfer=None;return respond(INVALID,&[],stream);}
                let result=parse_discover(frame).and_then(|after|discover(db,after));
                match result{
                    Ok(cp)=>{self.audit.log(peer,name,"replica_discover","ok")?;respond(OK,&cp.to_bytes(),stream)}
                    Err(Error::Invalid(_))=>{self.audit.log(peer,name,"replica_discover","rejected")?;respond(INVALID,&[],stream)}
                    Err(_)=>{self.audit.log(peer,name,"replica_discover","error")?;respond(SERVER_ERROR,&[],stream)}
                }
            }
            BEGIN=>{
                if transfer.is_some(){*transfer=None;self.audit.log(peer,name,"replica_pull","duplicate_start")?;return respond(INVALID,&[],stream);}
                let (after,target,max)=match parse(frame){Ok(v) if v.2<=config.max=>v,_=>{
                    self.audit.log(peer,name,"replica_pull","invalid_start")?;return respond(INVALID,&[],stream);}};
                let Some(reservation)=reserve(&config.active,1)else{
                    self.audit.log(peer,name,"replica_pull","busy")?;return respond(BUSY,&[],stream);
                };
                self.audit.log(peer,name,"replica_pull","begin")?;
                let deadline=Instant::now()+MAX_LIFETIME;
                let prepare=(||{
                    let directory=tempfile::Builder::new().prefix("pull-").tempdir_in(&config.spool)?;
                    let path=directory.path().join("bundle");
                    let report=db.export_pitr_bundle(&path,after,target,max)?;
                    let file=File::open(path)?;
                    if report.bundle_bytes!=file.metadata()?.len()||report.bundle_bytes>max||Instant::now()>=deadline{
                        return Err(Error::Invalid("replica pull staging bounds"));
                    }
                    Ok(Transfer{file,_directory:directory,_reservation:reservation,length:report.bundle_bytes,offset:0,deadline})
                })();
                match prepare{
                    Ok(t)=>{let n=t.length;*transfer=Some(t);self.audit.log(peer,name,"replica_pull","staged")?;respond(OK,&n.to_be_bytes(),stream)}
                    Err(Error::Invalid(_))=>{self.audit.log(peer,name,"replica_pull","rejected")?;respond(INVALID,&[],stream)}
                    Err(_)=>{self.audit.log(peer,name,"replica_pull","error")?;respond(SERVER_ERROR,&[],stream)}
                }
            }
            NEXT=>{
                let Some(t)=transfer.as_mut()else{return respond(INVALID,&[],stream);};
                if frame.len()!=9||u64::from_be_bytes(frame[1..].try_into().unwrap())!=t.offset||Instant::now()>=t.deadline{
                    *transfer=None;self.audit.log(peer,name,"replica_pull","invalid_chunk")?;return respond(INVALID,&[],stream);
                }
                let n=(t.length-t.offset).min(CHUNK as u64)as usize;
                let mut data=vec![0;8+n];data[..8].copy_from_slice(&t.offset.to_be_bytes());
                t.file.read_exact(&mut data[8..])?;t.offset+=n as u64;
                let done=t.offset==t.length;
                if done{self.audit.log(peer,name,"replica_pull","complete")?;}
                respond(OK,&data,stream)?;
                if done{*transfer=None;}
                Ok(())
            }
            CANCEL=>{
                *transfer=None;
                self.audit.log(peer,name,"replica_pull","cancelled")?;
                respond(if frame.len()==1{OK}else{INVALID},&[],stream)
            }
            _=>unreachable!()
        }
    }
}

/// A follower client is always strict PQ TLS, independently leaf-pinned
/// before AUTH3 password and nonce proof. Archive key never leaves follower.
pub struct ReplicaClient{client:Client,database:[u8;16],login_public:[u8;crate::pq_identity::PUBLIC_KEY_BYTES]}
impl ReplicaClient{
    #[allow(clippy::too_many_arguments)]
    pub fn connect(addr:SocketAddr,hostname:&str,ca:impl AsRef<Path>,timeout:Duration,leaf_pin:[u8;64],
        username:&str,password:&[u8],database:[u8;16],signer:&crate::pq_identity::OwnerSigningKey)->Result<Self>{
        let mut client=Client::connect_for(addr,hostname,ca.as_ref(),timeout,REL_ALPN,true)?;
        if client.verified_peer_leaf_blake2b512()?!=leaf_pin{
            client.close_before_authentication();return Err(Error::Invalid("replica independently pinned TLS leaf mismatch"));
        }
        if client.authenticate_with_key(username,password,database,signer)?.status!=OK{
            return Err(Error::Invalid("replica AUTH3 authentication failed"));
        }
        Ok(Self{client,database,login_public:signer.public_key()?})
    }
    pub(super) fn verify_authority_login(&self,login:&[u8])->Result<()>{
        if self.login_public.as_slice()!=login{return Err(Error::Invalid("authority connection login key differs from configured key"));}
        Ok(())
    }
    pub(super) fn verify_independent_authority(&self,authority:&[u8])->Result<()>{
        if self.login_public.as_slice()==authority{return Err(Error::Invalid("replica authority must differ from AUTH3 login key"));}
        Ok(())
    }
    /// Receive an untrusted primary proposal. This is not a signed target:
    /// an independent authority must verify native ciphertext against its
    /// own authenticated archive and external floor before signing it.
    pub fn discover(&mut self,after:PitrCheckpoint)->Result<PitrCheckpoint>{
        if after.database_identity!=self.database{return Err(Error::Invalid("replica discovery database mismatch"));}
        let response=self.client.request_bounded(&discover_request(after),PITR_CHECKPOINT_BYTES+1)?;
        if response.status!=OK{return Err(Error::Invalid("replica discovery rejected"));}
        check_proposal(after,PitrCheckpoint::from_bytes(&response.data)?)
    }
    /// Pull one exact pinned bundle and authenticate all segments via native
    /// import before authoritative archive publication. No destination
    /// overwrite; durable prefix recovery semantics are unchanged.
    pub fn pull(self,replica:impl AsRef<Path>,key:&[u8;32],after:Option<PitrCheckpoint>,target:PitrCheckpoint,max:u64)->Result<ReplicaBundleReport>{
        self.pull_pinned(replica,key,after,target,max,&[])
    }
    pub(super) fn pull_pinned(mut self,replica:impl AsRef<Path>,key:&[u8;32],after:Option<PitrCheckpoint>,target:PitrCheckpoint,max:u64,
        incoming_pins:&[PitrCheckpoint])->Result<ReplicaBundleReport>{
        let replica=replica.as_ref();
        if target.database_identity!=self.database||!(MIN_BYTES..=MAX_BUNDLE_BYTES).contains(&max){
            return Err(Error::Invalid("replica trusted target database or budget mismatch"));
        }
        let frame=request(after,target,max);parse(&frame)?;
        let stage=tempfile::NamedTempFile::new_in(crate::backup::parent_of(replica))?;
        let (mut output,path)=stage.into_parts();
        let response=self.client.request_bounded(&frame,9)?;
        if response.status==BUSY&&response.data.is_empty(){
            return Err(io::Error::new(io::ErrorKind::WouldBlock,"replica source spool busy").into());
        }
        if response.status!=OK||response.data.len()!=8{return Err(Error::Invalid("replica pull start rejected"));}
        let total=u64::from_be_bytes(response.data[..].try_into().unwrap());
        if !(MIN_BYTES..=max).contains(&total){return Err(Error::Invalid("replica pull server length exceeds trusted budget"));}
        let deadline=Instant::now()+MAX_LIFETIME;
        let mut offset=0;
        while offset<total{
            if Instant::now()>=deadline{return Err(Error::Invalid("replica pull deadline"));}
            let mut req=vec![NEXT];req.extend_from_slice(&u64::to_be_bytes(offset));
            let response=self.client.request_bounded(&req,CHUNK+9)?;
            let expected=(total-offset).min(CHUNK as u64)as usize;
            if response.status!=OK||response.data.len()!=expected+8||response.data[..8]!=offset.to_be_bytes(){
                return Err(Error::Invalid("replica pull chunk rejected, malformed or out of order"));
            }
            output.write_all(&response.data[8..])?;
            offset+=expected as u64;
        }
        output.sync_all()?;drop(output);
        crate::pitr::import_archive_bundle_pins(replica,&path,key,after,target,max,incoming_pins)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{pq_identity::OwnerSigningKey,relational::{RelDb,Row,Value}};
    use std::{os::unix::fs::DirBuilderExt,process::Command};
    const PW:&[u8]=b"replica pull disposable test password";
    const KEY:&[u8;32]=&[0x68;32];
    const LIMIT:u64=8*1024*1024;
    fn openssl(args:&[&str]){
        let o=Command::new("openssl").args(args).output().unwrap();assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));
    }
    fn certs(p:&Path)->(PathBuf,PathBuf,PathBuf,[u8;64]){
        let root=p.join("root.pem");let rk=p.join("root.key");let leaf=p.join("leaf.pem");let lk=p.join("leaf.key");let csr=p.join("leaf.csr");let ext=p.join("leaf.ext");
        openssl(&["req","-x509","-newkey","ML-DSA-65","-nodes","-days","2","-subj","/CN=replica test root","-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign,cRLSign","-keyout",rk.to_str().unwrap(),"-out",root.to_str().unwrap()]);
        openssl(&["req","-new","-newkey","ML-DSA-65","-nodes","-subj","/CN=localhost","-keyout",lk.to_str().unwrap(),"-out",csr.to_str().unwrap()]);
        fs::write(&ext,"basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:localhost\n").unwrap();
        openssl(&["x509","-req","-in",csr.to_str().unwrap(),"-CA",root.to_str().unwrap(),"-CAkey",rk.to_str().unwrap(),"-CAcreateserial","-days","2","-extfile",ext.to_str().unwrap(),"-out",leaf.to_str().unwrap()]);
        let mut certs=rustls_pemfile::certs(&mut BufReader::new(File::open(&leaf).unwrap())).collect::<std::result::Result<Vec<_>,_>>().unwrap();
        use blake2::{Blake2b512,Digest};
        let pin=Blake2b512::digest(certs.pop().unwrap().as_ref()).into();(root,leaf,lk,pin)
    }
    struct Running{stop:Arc<AtomicBool>,join:Option<thread::JoinHandle<Result<()>>>}
    impl Drop for Running{fn drop(&mut self){self.stop.store(true,Ordering::Release);assert!(self.join.take().unwrap().join().unwrap().is_ok());}}
    fn begin(c:&mut Client,base:PitrCheckpoint)->Reply{c.request_bounded(&request(None,base,LIMIT),9).unwrap()}
    fn next(c:&mut Client,offset:u64)->Reply{let mut b=vec![NEXT];b.extend_from_slice(&offset.to_be_bytes());c.request_bounded(&b,CHUNK+9).unwrap()}
    fn wait_clean(spool:&Path){for _ in 0..200{if fs::read_dir(spool).unwrap().count()==1{return;}thread::sleep(Duration::from_millis(10));}panic!("spool not cleaned")}
    #[test]
    fn strict_target_frame_and_budget(){
        let cp=PitrCheckpoint{archive_identity:[1;16],database_identity:[2;16],generation:7,segment_digest:[3;64]};
        let f=request(None,cp,LIMIT);assert_eq!(parse(&f).unwrap(),(None,cp,LIMIT));
        for n in 0..f.len(){assert!(parse(&f[..n]).is_err());}
        let mut g=f.clone();g[9]=2;assert!(parse(&g).is_err());
        let mut g=f.clone();g[10]=1;assert!(parse(&g).is_err());
        assert!(parse(&request(Some(cp),cp,LIMIT)).is_err());
        assert!(parse(&request(None,cp,MAX_BUNDLE_BYTES+1)).is_err());
    }
    #[test]
    fn strict_discovery_exact_history_and_bounded_bridge(){
        let d=tempfile::tempdir().unwrap();
        let mut rel=RelDb::create_encrypted_journaled(d.path().join("source"),4096,PW,None).unwrap();
        crate::sql::execute_script(&mut rel,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, body BLOB)",|_|Ok(())).unwrap();
        let floor=crate::pitr::create_relational_archive(&mut rel,d.path().join("archive"),KEY).unwrap();
        let db=SharedRelDb::new(rel).unwrap();
        let frame=discover_request(floor);assert_eq!(parse_discover(&frame).unwrap(),floor);
        for n in 0..frame.len(){assert!(parse_discover(&frame[..n]).is_err());}
        assert_eq!(discover(&db,floor).unwrap(),floor);
        for id in 0..MAX_BUNDLE_SEGMENTS+1{
            db.write(|t|t.insert("t",Row{id,values:vec![Value::Blob(vec![1])]})).unwrap();
        }
        let head=db.pitr_checkpoint().unwrap();
        assert_eq!(head.generation,floor.generation+MAX_BUNDLE_SEGMENTS+1);
        let bridge=discover(&db,floor).unwrap();
        assert_eq!(bridge.generation,floor.generation+MAX_BUNDLE_SEGMENTS);
        assert_eq!(discover(&db,bridge).unwrap(),head);
        let mut fork=floor;fork.segment_digest[3]^=1;
        assert!(discover(&db,fork).is_err());
        let mut future=head;future.generation+=1;assert!(discover(&db,future).is_err());
        let mut other=floor;other.archive_identity=[9;16];assert!(discover(&db,other).is_err());
        assert!(check_proposal(floor,head).is_err());
        assert!(check_proposal(head,floor).is_err());
    }
    #[test]
    fn live_strict_pull_bounded_spool_revoke_and_exact_replica(){
        let d=tempfile::tempdir().unwrap();let p=d.path();let spool=p.join("spool");
        fs::DirBuilder::new().mode(0o700).create(&spool).unwrap();
        let (root,cert,tlskey,pin)=certs(p);
        let source=p.join("source.atomdb");let archive=p.join("archive");
        let mut rel=RelDb::create_encrypted_journaled(&source,4096,PW,None).unwrap();
        crate::sql::execute_script(&mut rel,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, body BLOB)",|_|Ok(())).unwrap();
        let blob=vec![0x42;600_000];
        {let mut t=rel.transaction().unwrap();t.insert("t",Row{id:1,values:vec![Value::Blob(blob.clone())]}).unwrap();t.commit().unwrap();}
        let base=crate::pitr::create_relational_archive(&mut rel,&archive,KEY).unwrap();
        let db=SharedRelDb::new(rel).unwrap();
        let owner=OwnerSigningKey::generate().unwrap();let other=OwnerSigningKey::generate().unwrap();let scoped=OwnerSigningKey::generate().unwrap();
        let mut users=Users::new().unwrap();users.pin_database_identity(base.database_identity).unwrap();
        for (n,role,k,tables) in [("replicator",Role::Admin,&owner,vec![]),("other",Role::Admin,&other,vec![]),("reader",Role::ReadOnly,&scoped,vec!["t".to_owned()])]{
            users.add_relational(n,role,PW,&tables).unwrap();users.require_signing_key(n,&k.public_key().unwrap()).unwrap();
        }
        let original=p.join("users");users.save_new(&original).unwrap();
        let mut opt=Options::default();opt.require_owner_keys=true;opt.attempts_per_window=100;opt.io_timeout=Duration::from_secs(10);
        let config=||ReplicaPullOptions{account:"replicator".into(),spool_directory:spool.clone(),max_bundle_bytes:LIMIT};
        let s=Server::bind_relational_replica("127.0.0.1:0".parse().unwrap(),db.clone(),users,&cert,&tlskey,p.join("audit"),opt,config()).unwrap();
        assert!(PullState::new(config(),&Users::load(&original).unwrap()).is_err());
        let reload=s.account_reload_handle().unwrap();let addr=s.local_addr().unwrap();let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();
        let running=Running{stop,join:Some(thread::spawn(move||s.serve(flag)))};
        let connect=|name:&str,key:&OwnerSigningKey|->Client{
            let mut c=Client::connect_for(addr,"localhost",&root,Duration::from_secs(10),REL_ALPN,true).unwrap();
            assert_eq!(c.authenticate_with_key(name,PW,base.database_identity,key).unwrap().status,OK);c
        };
        assert!(ReplicaClient::connect(addr,"localhost",&root,Duration::from_secs(10),[0;64],"replicator",PW,base.database_identity,&owner).is_err());
        for (n,k) in [("other",&other),("reader",&scoped)]{let mut c=connect(n,k);assert_eq!(begin(&mut c,base).status,DENIED);assert_eq!(c.request(&discover_request(base)).unwrap().status,DENIED);}
        let mut c=connect("replicator",&owner);
        let proposal=c.request(&discover_request(base)).unwrap();assert_eq!(proposal.status,OK);assert_eq!(PitrCheckpoint::from_bytes(&proposal.data).unwrap(),base);
        assert_eq!(c.request(&[DISCOVER]).unwrap().status,INVALID);
        assert_eq!(c.request(&request(None,base,LIMIT+1)).unwrap().status,INVALID);
        let start=begin(&mut c,base);assert_eq!(start.status,OK);assert!(u64::from_be_bytes(start.data.try_into().unwrap())>CHUNK as u64);
        let first=next(&mut c,0);assert_eq!(first.status,OK);assert_eq!(first.data.len(),CHUNK+8);
        let mut second=connect("replicator",&owner);assert_eq!(begin(&mut second,base).status,BUSY);
        let busy=ReplicaClient::connect(addr,"localhost",&root,Duration::from_secs(10),pin,"replicator",PW,base.database_identity,&owner).unwrap();
        let blocked=p.join("busy-replica");
        let error=busy.pull(&blocked,KEY,None,base,LIMIT).unwrap_err();
        assert!(crate::server::retryable_replica_follow_error(&error));assert!(!blocked.exists());
        assert_eq!(next(&mut c,0).status,INVALID);wait_clean(&spool);
        assert_eq!(begin(&mut second,base).status,OK);drop(second);wait_clean(&spool);
        assert_eq!(begin(&mut c,base).status,OK);assert_eq!(c.request(&[CANCEL]).unwrap().status,OK);wait_clean(&spool);
        drop(c);
        let replica=p.join("replica");
        let client=||ReplicaClient::connect(addr,"localhost",&root,Duration::from_secs(10),pin,"replicator",PW,base.database_identity,&owner).unwrap();
        let report=client().pull(&replica,KEY,None,base,LIMIT).unwrap();assert_eq!(report.segments,1);
        db.write(|t|t.insert("t",Row{id:2,values:vec![Value::Blob(b"new".to_vec())]})).unwrap();
        let head=db.pitr_checkpoint().unwrap();
        assert_eq!(client().discover(base).unwrap(),head);
        let mut wrong=head;wrong.segment_digest[0]^=1;
        assert!(client().discover(wrong).is_err());
        assert!(client().pull(&replica,KEY,Some(base),wrong,LIMIT).is_err());wait_clean(&spool);
        assert!(client().pull(&replica,&[0x99;32],Some(base),head,LIMIT).is_err());
        assert_eq!(crate::pitr::inspect(&replica,KEY,Some(base)).unwrap().head,base);
        assert_eq!(client().pull(&replica,KEY,Some(base),head,LIMIT).unwrap().segments,1);
        assert_eq!(crate::pitr::inspect(&replica,KEY,Some(head)).unwrap().head,head);
        // Revoke after staging and a first chunk. No old session can receive
        // a further archive frame after reload acknowledges.
        let mut c=connect("replicator",&owner);
        assert_eq!(begin(&mut c,base).status,OK);assert_eq!(next(&mut c,0).status,OK);
        let mut changed=Users::load(&original).unwrap();changed.revoke_account_key("replicator").unwrap();
        let replacement=p.join("replacement");changed.save_new(&replacement).unwrap();
        reload.reload_from_file(reload.status().unwrap().fingerprint,&replacement).unwrap();
        assert_eq!(next(&mut c,CHUNK as u64).status,AUTH_REQUIRED);
        drop(c);wait_clean(&spool);drop(running);assert_eq!(fs::read_dir(&spool).unwrap().count(),0);
        drop(db);
        fs::rename(&source,p.join("offline-db")).unwrap();fs::rename(&archive,p.join("offline-archive")).unwrap();
        let out=p.join("out.atomdb");crate::pitr::recover(&replica,&out,head.generation,KEY,Some(head),PW,None).unwrap();
        let mut restored=RelDb::open_encrypted(out,PW,None).unwrap();assert_eq!(restored.check().unwrap(),(1,2));
        assert_eq!(restored.get("t",1).unwrap().unwrap().values,vec![Value::Blob(blob)]);
        assert_eq!(restored.get("t",2).unwrap().unwrap().values,vec![Value::Blob(b"new".to_vec())]);
        let log=fs::read_to_string(p.join("audit")).unwrap();
        assert!(log.contains("replica_pull\tdenied")&&log.contains("replica_pull\tbusy")&&log.contains("session_configuration_changed"));
    }
}
