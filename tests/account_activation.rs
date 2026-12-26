#![cfg(all(unix,feature="server-pq"))]
use atomdb::{Db,Result,pq_identity::OwnerSigningKey,snapshot::SharedDb,
    server::{self,AccountActivationCheckpoint,AccountReloadHandle,Client,Options,Role,Server,Users}};
use std::{fs,net::SocketAddr,path::{Path,PathBuf},process::Command,sync::{Arc,atomic::{AtomicBool,Ordering}},thread,time::Duration,
    os::unix::fs::DirBuilderExt};
const MGMT:&[u8;32]=&[0x6a;32];
const DB_PW:&[u8]=b"fixture database password";
const OWNER_PW:&[u8]=b"fixture owner password";
const WRITER_PW:&[u8]=b"fixture writer password";
const TIMEOUT:Duration=Duration::from_secs(15);

fn certs(d:&Path)->(PathBuf,PathBuf,PathBuf){
    let ca=d.join("ca.pem");let ca_key=d.join("ca.key");let cert=d.join("cert.pem");let key=d.join("key.pem");let csr=d.join("server.csr");let ext=d.join("extensions");
    let openssl=|args:&[&str]|{let o=Command::new("openssl").args(args).output().unwrap();assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));};
    let s=|p:&Path|p.to_str().unwrap().to_owned();
    openssl(&["req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=Atom durable-auth QA CA","-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign,cRLSign","-keyout",&s(&ca_key),"-out",&s(&ca)]);
    openssl(&["req","-newkey","rsa:2048","-nodes","-subj","/CN=localhost","-keyout",&s(&key),"-out",&s(&csr)]);
    fs::write(&ext,"subjectAltName=DNS:localhost\nbasicConstraints=critical,CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n").unwrap();
    openssl(&["x509","-req","-in",&s(&csr),"-CA",&s(&ca),"-CAkey",&s(&ca_key),"-CAcreateserial","-days","1","-extfile",&s(&ext),"-out",&s(&cert)]);
    (ca,cert,key)
}
fn copy_dir(source:&Path,destination:&Path){
    fs::DirBuilder::new().mode(0o700).create(destination).unwrap();
    for e in fs::read_dir(source).unwrap(){let e=e.unwrap();fs::copy(e.path(),destination.join(e.file_name())).unwrap();}
}
fn opts()->Options{let mut o=Options::default();o.require_owner_keys=true;o.io_timeout=TIMEOUT;o.attempts_per_window=50;o}
struct Running{addr:SocketAddr,stop:Arc<AtomicBool>,worker:Option<thread::JoinHandle<Result<()>>>,handle:AccountReloadHandle}
impl Running{
    fn new(server:Server)->Self{let handle=server.account_reload_handle().unwrap();let addr=server.local_addr().unwrap();let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();let worker=thread::spawn(move||server.serve(flag));Self{addr,stop,worker:Some(worker),handle}}
    fn shutdown(&mut self){self.stop.store(true,Ordering::Release);self.worker.take().unwrap().join().unwrap().unwrap();}
}
impl Drop for Running{fn drop(&mut self){self.stop.store(true,Ordering::Release);if let Some(w)=self.worker.take(){let _=w.join();}}}
fn login(addr:SocketAddr,ca:&Path,name:&str,pw:&[u8],id:[u8;16],key:&OwnerSigningKey)->Client{
    let mut c=Client::connect(addr,"localhost",ca,TIMEOUT).unwrap();assert_eq!(c.authenticate_with_key(name,pw,id,key).unwrap().status,server::OK);c
}

#[test]
fn actual_durable_auth_restart_retires_keys_and_rejects_rollback_or_fork_against_external_checkpoint(){
    let d=tempfile::tempdir().unwrap();let (ca,cert,key)=certs(d.path());let db=SharedDb::new(Db::create_encrypted(d.path().join("db"),4096,DB_PW,None).unwrap()).unwrap();
    let id=db.capture_rollback_anchor().unwrap().identity();let owner=OwnerSigningKey::generate().unwrap();let writer=OwnerSigningKey::generate().unwrap();
    let mut users=Users::new().unwrap();users.pin_database_identity(id).unwrap();
    users.add("owner",Role::Admin,OWNER_PW).unwrap();users.require_signing_key("owner",&owner.public_key().unwrap()).unwrap();
    users.add("writer",Role::Writer,WRITER_PW).unwrap();users.require_signing_key("writer",&writer.public_key().unwrap()).unwrap();
    let initial=d.path().join("initial");users.save_new(&initial).unwrap();let initial_bytes=fs::read(&initial).unwrap();
    let journal=d.path().join("activation");let first=server::create_account_activation_journal(&journal,&initial,MGMT).unwrap();
    assert_eq!(first.epoch,1);assert_eq!(first.database_identity,id);assert_eq!(AccountActivationCheckpoint::from_bytes(&first.to_bytes()).unwrap(),first);
    assert!(server::create_account_activation_journal(&journal,&initial,MGMT).is_err());
    assert!(server::inspect_account_activation_journal(&journal,&[0x7b;32],None).is_err());
    // Independent offline copies for explicit rollback/fork tests. Never
    // rename or remove the authoritative journal or a real user account file.
    let older=d.path().join("older");copy_dir(&journal,&older);let fork=d.path().join("fork");copy_dir(&journal,&fork);
    users.revoke_account_key("writer").unwrap();let revoked=d.path().join("revoked");users.save_new(&revoked).unwrap();
    let bind=|users:&Path,audit:&str|Server::bind("127.0.0.1:0".parse().unwrap(),db.clone(),Users::load(users).unwrap(),server::tls_config(&cert,&key).unwrap(),d.path().join(audit),opts()).unwrap();
    let mut s=bind(&initial,"audit-first");assert_eq!(s.enable_durable_account_activation(&journal,MGMT,Some(first)).unwrap(),first);
    let mut live=Running::new(s);let mut w=login(live.addr,&ca,"writer",WRITER_PW,id,&writer);
    assert_eq!(w.put(1,b"before durable revocation").unwrap().status,server::OK);
    assert!(server::inspect_account_activation_journal(&journal,MGMT,None).is_err(),"exclusive journal lock must block competing owner/inspect");
    let changed=live.handle.reload_from_file(first.fingerprint,&revoked).unwrap();let second=live.handle.durable_checkpoint().unwrap().unwrap();
    assert_eq!(changed.epoch,2);assert_eq!(second.epoch,2);assert_eq!(changed.fingerprint,second.fingerprint);
    assert_eq!(w.put(2,b"denied").unwrap().status,server::AUTH_REQUIRED);drop(w);
    live.shutdown();assert_eq!(fs::read(&initial).unwrap(),initial_bytes);
    assert_eq!(server::inspect_account_activation_journal(&journal,MGMT,Some(first)).unwrap(),second);
    assert_eq!(server::inspect_account_activation_journal(&journal,MGMT,Some(second)).unwrap(),second);
    // The old server configuration cannot start even if trusted code ignores
    // the attachment error, because this listener is explicitly poisoned.
    let mut stale=bind(&initial,"audit-stale");assert!(stale.enable_durable_account_activation(&journal,MGMT,None).is_err());
    assert!(stale.serve(Arc::new(AtomicBool::new(true))).is_err());
    let mut correct=bind(&revoked,"audit-correct");
    // Minimum checkpoint is a verified ancestor, not just an equal/larger epoch.
    assert_eq!(correct.enable_durable_account_activation(&journal,MGMT,Some(first)).unwrap(),second);
    let mut live=Running::new(correct);assert_eq!(live.handle.status().unwrap().epoch,2);
    let mut old=Client::connect(live.addr,"localhost",&ca,TIMEOUT).unwrap();assert!(!old.authenticate_with_key("writer",WRITER_PW,id,&writer).is_ok_and(|r|r.status==server::OK));drop(old);
    // Retired key history persists across restart, also blocks a different new
    // configuration that tries to reintroduce the old key under another name.
    let mut bad=Users::load(&revoked).unwrap();bad.add("readded",Role::Writer,WRITER_PW).unwrap();bad.require_signing_key("readded",&writer.public_key().unwrap()).unwrap();let bad_path=d.path().join("bad");bad.save_new(&bad_path).unwrap();
    assert!(live.handle.reload_from_file(second.fingerprint,&bad_path).is_err());
    assert!(live.handle.reload_from_file(second.fingerprint,&initial).is_err());
    let mut admin=login(live.addr,&ca,"owner",OWNER_PW,id,&owner);
    assert_eq!(admin.get(1).unwrap().data,b"before durable revocation");assert_eq!(admin.get(2).unwrap().status,server::NOT_FOUND);admin.quit().unwrap();drop(admin);
    live.shutdown();
    // A replayed suffix rollback can look valid without an independent anchor.
    assert_eq!(server::inspect_account_activation_journal(&older,MGMT,None).unwrap(),first);
    assert!(server::inspect_account_activation_journal(&older,MGMT,Some(second)).is_err());
    // Exact same epoch but divergent branch must not satisfy the anchor.
    let mut alternate=Users::load(&initial).unwrap();alternate.revoke_account_key("writer").unwrap();
    let replacement=OwnerSigningKey::generate().unwrap();alternate.add("backup",Role::Admin,WRITER_PW).unwrap();alternate.require_signing_key("backup",&replacement.public_key().unwrap()).unwrap();
    let fork_file=d.path().join("fork-users");alternate.save_new(&fork_file).unwrap();
    let mut fork_server=bind(&initial,"audit-fork");fork_server.enable_durable_account_activation(&fork,MGMT,Some(first)).unwrap();
    let fork_handle=fork_server.account_reload_handle().unwrap();fork_handle.reload_from_file(first.fingerprint,&fork_file).unwrap();
    let fork_head=fork_handle.durable_checkpoint().unwrap().unwrap();drop(fork_server);
    assert_eq!(fork_head.epoch,second.epoch);assert_ne!(fork_head.record_tag,second.record_tag);
    assert!(server::inspect_account_activation_journal(&fork,MGMT,Some(second)).is_err());
    // Malicious truncation, missing intermediate record and alteration are
    // fail-closed even without an external anchor, unless the whole suffix
    // is removed (which is the separate rollback threat exercised above).
    let corrupted=d.path().join("corrupted");copy_dir(&journal,&corrupted);
    let rec=corrupted.join(format!("epoch-{:020}.auth3",2));let mut bytes=fs::read(&rec).unwrap();bytes[50]^=1;fs::write(&rec,&bytes).unwrap();
    assert!(server::inspect_account_activation_journal(&corrupted,MGMT,None).is_err());
    let missing=d.path().join("missing");copy_dir(&journal,&missing);fs::remove_file(missing.join(format!("epoch-{:020}.auth3",1))).unwrap();
    assert!(server::inspect_account_activation_journal(&missing,MGMT,None).is_err());
    let truncated=d.path().join("truncated");copy_dir(&journal,&truncated);fs::write(truncated.join(format!("epoch-{:020}.auth3",2)),b"truncated").unwrap();
    assert!(server::inspect_account_activation_journal(&truncated,MGMT,None).is_err());
}
