#![cfg(all(feature="server-pq",unix))]
use atomdb::{
    Db,relational::RelDb,snapshot::{SharedDb,SharedRelDb},sql,Result,
    pq_identity::OwnerSigningKey,
    server::{self,AccountKeyChange,AccountConfigurationStatus,AccountReloadHandle,Client,Options,RelClient,Role,Server,Users}
};
use rustls::{ClientConfig,ClientConnection,RootCertStore,StreamOwned,pki_types::ServerName};
use std::{fs,io::{Read,Write,BufReader,BufRead},net::{SocketAddr,TcpStream},path::{Path,PathBuf},process::{Command,Child,Stdio},
    sync::{Arc,mpsc,atomic::{AtomicBool,Ordering}},thread,time::{Duration,Instant}};
const OWNER_PW:&[u8]=b"fixture owner password";
const WRITER_PW:&[u8]=b"fixture writer password";
const READER_PW:&[u8]=b"fixture reader password";
const DB_PW:&[u8]=b"fixture database password";
const TIMEOUT:Duration=Duration::from_secs(20);

fn certs(d:&Path)->(PathBuf,PathBuf,PathBuf){
    let ca=d.join("ca.pem");let ca_key=d.join("ca.key");let cert=d.join("cert.pem");let key=d.join("key.pem");let csr=d.join("server.csr");let ext=d.join("extensions");
    let openssl=|args:&[&str]|{let o=Command::new("openssl").args(args).output().unwrap();assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));};
    let s=|p:&Path|p.to_str().unwrap().to_owned();
    openssl(&["req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=Atom live-reload QA CA","-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign,cRLSign","-keyout",&s(&ca_key),"-out",&s(&ca)]);
    openssl(&["req","-newkey","rsa:2048","-nodes","-subj","/CN=localhost","-keyout",&s(&key),"-out",&s(&csr)]);
    fs::write(&ext,"subjectAltName=DNS:localhost\nbasicConstraints=critical,CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n").unwrap();
    openssl(&["x509","-req","-in",&s(&csr),"-CA",&s(&ca),"-CAkey",&s(&ca_key),"-CAcreateserial","-days","1","-extfile",&s(&ext),"-out",&s(&cert)]);
    (ca,cert,key)
}
fn options()->Options{
    let mut opt=Options::default();opt.require_owner_keys=true;opt.attempts_per_window=100;opt.io_timeout=TIMEOUT;opt
}
struct Running{addr:SocketAddr,stop:Arc<AtomicBool>,worker:Option<thread::JoinHandle<Result<()>>>,handle:AccountReloadHandle}
impl Running{
    fn new(srv:Server)->Self{
        let handle=srv.account_reload_handle().unwrap();let addr=srv.local_addr().unwrap();
        let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();let worker=thread::spawn(move||srv.serve(flag));
        Self{addr,stop,worker:Some(worker),handle}
    }
    fn shutdown(&mut self){self.stop.store(true,Ordering::Release);self.worker.take().unwrap().join().unwrap().unwrap();}
}
impl Drop for Running{fn drop(&mut self){self.stop.store(true,Ordering::Release);if let Some(w)=self.worker.take(){let _=w.join();}}}
fn wait_until(f:impl Fn()->bool){
    let start=Instant::now();while !f(){assert!(start.elapsed()<TIMEOUT,"live-reload QA coordination timeout");thread::sleep(Duration::from_millis(5));}
}
fn staged_users(d:&Path,id:[u8;16],rel:bool,owner:&OwnerSigningKey,writer:&OwnerSigningKey)->PathBuf{
    let mut u=Users::new().unwrap();u.pin_database_identity(id).unwrap();
    if rel{
        u.add_relational("owner",Role::Admin,OWNER_PW,&[]).unwrap();
        u.add_relational("writer",Role::Writer,WRITER_PW,&["visible".into()]).unwrap();
    }else{u.add("owner",Role::Admin,OWNER_PW).unwrap();u.add("writer",Role::Writer,WRITER_PW).unwrap();}
    u.require_signing_key("owner",&owner.public_key().unwrap()).unwrap();u.require_signing_key("writer",&writer.public_key().unwrap()).unwrap();
    let path=d.join("users.initial");u.save_new(&path).unwrap();path
}
fn raw_client(addr:SocketAddr,ca:&Path,name:&str,pw:&[u8],id:[u8;16],key:&OwnerSigningKey)->Client{
    let mut c=Client::connect(addr,"localhost",ca,TIMEOUT).unwrap();assert_eq!(c.authenticate_with_key(name,pw,id,key).unwrap().status,server::OK);c
}
fn raw_tls(addr:SocketAddr,ca:&Path)->StreamOwned<ClientConnection,TcpStream>{
    let mut roots=RootCertStore::empty();let mut f=BufReader::new(fs::File::open(ca).unwrap());
    for cert in rustls_pemfile::certs(&mut f){roots.add(cert.unwrap()).unwrap();}
    #[allow(deprecated)]
    let mut cfg=ClientConfig::builder_with_provider(server::tls_crypto_provider())
        .with_protocol_versions(&[&rustls::version::TLS13]).unwrap().with_root_certificates(roots).with_no_client_auth();
    cfg.alpn_protocols=vec![b"atomdb-raw-v1".to_vec()];let mut socket=TcpStream::connect(addr).unwrap();
    socket.set_read_timeout(Some(TIMEOUT)).unwrap();socket.set_write_timeout(Some(TIMEOUT)).unwrap();
    let mut c=ClientConnection::new(Arc::new(cfg),ServerName::try_from("localhost".to_owned()).unwrap()).unwrap();
    while c.is_handshaking(){c.complete_io(&mut socket).unwrap();}StreamOwned::new(c,socket)
}
fn wire_send(s:&mut impl Write,b:&[u8]){s.write_all(&(b.len()as u32).to_be_bytes()).unwrap();s.write_all(b).unwrap();s.flush().unwrap();}
fn wire_reply(s:&mut impl Read)->Vec<u8>{let mut h=[0;4];s.read_exact(&mut h).unwrap();let mut b=vec![0;u32::from_be_bytes(h)as usize];s.read_exact(&mut b).unwrap();b}
fn login_failed(addr:SocketAddr,ca:&Path,name:&str,pw:&[u8],id:[u8;16],key:&OwnerSigningKey){
    let mut c=Client::connect(addr,"localhost",ca,TIMEOUT).unwrap();
    assert!(!c.authenticate_with_key(name,pw,id,key).is_ok_and(|r|r.status==server::OK));
}
#[test]
fn raw_live_reload_drains_admitted_write_rejects_old_sessions_and_valid_late_proof(){
    let d=tempfile::tempdir().unwrap();let (ca,cert,tls_key)=certs(d.path());
    let db=SharedDb::new(Db::create_encrypted(d.path().join("data"),4096,DB_PW,None).unwrap()).unwrap();
    let id=db.capture_rollback_anchor().unwrap().identity();let owner=OwnerSigningKey::generate().unwrap();let writer=OwnerSigningKey::generate().unwrap();
    let initial=staged_users(d.path(),id,false,&owner,&writer);let initial_bytes=fs::read(&initial).unwrap();
    let mut candidate=Users::load(&initial).unwrap();let expected=candidate.configuration_fingerprint().unwrap();
    candidate.revoke_account_key("writer").unwrap();let next=candidate.configuration_fingerprint().unwrap();
    let staged=d.path().join("users.revoked");candidate.save_new(&staged).unwrap();
    let audit=d.path().join("audit");let mut live=Running::new(Server::bind("127.0.0.1:0".parse().unwrap(),db.clone(),Users::load(&initial).unwrap(),server::tls_config(&cert,&tls_key).unwrap(),&audit,options()).unwrap());
    assert_eq!(live.handle.status().unwrap(),AccountConfigurationStatus{epoch:1,fingerprint:expected});
    let mut pending_writer=raw_client(live.addr,&ca,"writer",WRITER_PW,id,&writer);
    let mut idle_writer=raw_client(live.addr,&ca,"writer",WRITER_PW,id,&writer);
    // Hold a *valid* old key proof across the entire activation. The
    // challenge is bound to this real TLS exporter, not a fabricated packet.
    let mut challenge=raw_tls(live.addr,&ca);let mut request=vec![server::AUTH,6];request.extend_from_slice(b"writer");request.extend_from_slice(WRITER_PW);wire_send(&mut challenge,&request);
    let reply=wire_reply(&mut challenge);assert_eq!(reply[0],server::KEY_PROOF_REQUIRED);assert_eq!(&reply[1..17],&id);
    let nonce:[u8;32]=reply[17..].try_into().unwrap();
    let binding=challenge.conn.export_keying_material([0u8;32],b"EXPORTER-ATOMDB-MLDSA65-LOGIN-V1",Some(b"atomdb-raw-v1")).unwrap();
    let proof=writer.sign_login_challenge(id,nonce,binding,"writer").unwrap();
    wait_until(||live.handle.inflight()==0);
    let local=db.clone();let (held_tx,held_rx)=mpsc::channel();let (release_tx,release_rx)=mpsc::channel();
    let hold=thread::spawn(move||local.write(|_|{held_tx.send(()).unwrap();release_rx.recv_timeout(TIMEOUT).unwrap();Ok(())}));
    held_rx.recv_timeout(TIMEOUT).unwrap();
    // Remote command has passed epoch admission, but cannot obtain DB lock.
    let writer_thread=thread::spawn(move||{let response=pending_writer.put(1,b"admitted-before-reload").unwrap();(pending_writer,response.status)});
    wait_until(||live.handle.inflight()==1);
    // A bounded drain attempt must report failure without activating, even
    // if its already admitted writer is intentionally prevented from running.
    assert!(live.handle.reload_from_file_with_timeout(expected,&staged,Duration::from_millis(100)).is_err());
    assert!(!live.handle.is_pending());
    // status would block behind the still-held read guard only if a writer
    // remained queued; both old state and pending-clear are observable here.
    assert_eq!(live.handle.status().unwrap(),AccountConfigurationStatus{epoch:1,fingerprint:expected});
    let reload=live.handle.clone();let staged_clone=staged.clone();let (done_tx,done_rx)=mpsc::channel();
    let reloader=thread::spawn(move||{done_tx.send(reload.reload_from_file(expected,&staged_clone)).unwrap();});
    wait_until(||live.handle.is_pending());
    assert!(matches!(done_rx.try_recv(),Err(mpsc::TryRecvError::Empty)),"reload acknowledged before admitted write drained");
    // Existing idle old session cannot start another command while pending.
    assert_eq!(idle_writer.put(2,b"denied-during-reload").unwrap().status,server::AUTH_REQUIRED);drop(idle_writer);
    release_tx.send(()).unwrap();hold.join().unwrap().unwrap();
    let (mut old,status)=writer_thread.join().unwrap();assert_eq!(status,server::OK);
    assert_eq!(done_rx.recv_timeout(TIMEOUT).unwrap().unwrap(),AccountConfigurationStatus{epoch:2,fingerprint:next});reloader.join().unwrap();
    assert_eq!(old.put(3,b"denied-after-reload").unwrap().status,server::AUTH_REQUIRED);drop(old);
    let mut proof_frame=vec![server::KEY_PROOF];proof_frame.extend_from_slice(&proof);wire_send(&mut challenge,&proof_frame);
    assert_eq!(wire_reply(&mut challenge),[server::AUTH_REQUIRED]);drop(challenge);
    assert_eq!(db.get(1).unwrap().unwrap(),b"admitted-before-reload");assert!(db.get(2).unwrap().is_none());assert!(db.get(3).unwrap().is_none());
    login_failed(live.addr,&ca,"writer",WRITER_PW,id,&writer);
    let mut admin=raw_client(live.addr,&ca,"owner",OWNER_PW,id,&owner);assert_eq!(admin.get(1).unwrap().status,server::OK);
    // Candidate failures cannot advance epoch or revive retired credentials.
    assert!(live.handle.reload_from_file(expected,&staged).is_err()); // stale expected
    assert!(live.handle.reload_from_file(next,&initial).is_err()); // historical state
    let mut retired=Users::load(&staged).unwrap();retired.add("readded",Role::Writer,WRITER_PW).unwrap();retired.require_signing_key("readded",&writer.public_key().unwrap()).unwrap();let retired_file=d.path().join("retired");retired.save_new(&retired_file).unwrap();
    assert!(live.handle.reload_from_file(next,&retired_file).is_err());
    let mut legacy=Users::new().unwrap();legacy.add("owner",Role::Admin,OWNER_PW).unwrap();let legacy_file=d.path().join("legacy");legacy.save_new(&legacy_file).unwrap();
    assert!(live.handle.reload_from_file(next,&legacy_file).is_err());
    let mut bad=Users::new().unwrap();let mut wrong_id=id;wrong_id[0]^=1;bad.pin_database_identity(wrong_id).unwrap();bad.add("owner",Role::Admin,OWNER_PW).unwrap();bad.require_signing_key("owner",&owner.public_key().unwrap()).unwrap();let bad_file=d.path().join("bad");bad.save_new(&bad_file).unwrap();
    assert!(live.handle.reload_from_file(next,&bad_file).is_err());
    assert_eq!(live.handle.status().unwrap(),AccountConfigurationStatus{epoch:2,fingerprint:next});
    assert_eq!(admin.get(1).unwrap().data,b"admitted-before-reload");admin.quit().unwrap();drop(admin);
    assert_eq!(fs::read(&initial).unwrap(),initial_bytes);
    live.shutdown();assert!(live.handle.status().is_err());
    let log=fs::read_to_string(audit).unwrap();assert_eq!(log.matches("\tauth_reload\tactivate_epoch=2").count(),1);
    assert!(log.contains("session_configuration_changed")&&log.contains("\tauth\tconfiguration_changed"));
}
fn rel_client(addr:SocketAddr,ca:&Path,name:&str,pw:&[u8],id:[u8;16],key:&OwnerSigningKey)->RelClient{
    let mut c=RelClient::connect(addr,"localhost",ca,TIMEOUT).unwrap();assert_eq!(c.authenticate_with_key(name,pw,id,key).unwrap().status,server::OK);c
}
#[test]
fn relational_live_reload_waits_for_batch_and_revalidates_acl(){
    let d=tempfile::tempdir().unwrap();let (ca,cert,tls_key)=certs(d.path());
    let mut rel=RelDb::create_encrypted(d.path().join("rel"),4096,DB_PW,None).unwrap();
    sql::execute_script(&mut rel,"CREATE TABLE visible (id UNSIGNED PRIMARY KEY, word TEXT); CREATE TABLE hidden (id UNSIGNED PRIMARY KEY, word TEXT); INSERT INTO hidden VALUES(1,'private');",|_|Ok(())).unwrap();
    let db=SharedRelDb::new(rel).unwrap();let id=db.capture_rollback_anchor().unwrap().identity();let owner=OwnerSigningKey::generate().unwrap();let writer=OwnerSigningKey::generate().unwrap();let reader=OwnerSigningKey::generate().unwrap();
    let initial=staged_users(d.path(),id,true,&owner,&writer);
    let mut candidate=Users::load(&initial).unwrap();let expected=candidate.configuration_fingerprint().unwrap();
    candidate.revoke_account_key("writer").unwrap();
    let reader_key=reader.public_key().unwrap();let request=candidate.account_key_request(AccountKeyChange::Add,"reader",&reader_key).unwrap();let proof=reader.sign_account_key_request(&request).unwrap();
    candidate.add_account_key("reader",Role::ReadOnly,READER_PW,Some(&["visible".into()]),&reader_key,&request,&proof).unwrap();
    let staged=d.path().join("users.replacement");candidate.save_new(&staged).unwrap();let next=candidate.configuration_fingerprint().unwrap();
    let mut srv=Running::new(Server::bind_relational("127.0.0.1:0".parse().unwrap(),db.clone(),Users::load(&initial).unwrap(),server::tls_config_relational(&cert,&tls_key).unwrap(),d.path().join("audit"),options()).unwrap());
    let mut old=rel_client(srv.addr,&ca,"writer",WRITER_PW,id,&writer);
    let mut idle_admin=rel_client(srv.addr,&ca,"owner",OWNER_PW,id,&owner);
    wait_until(||srv.handle.inflight()==0);
    let local=db.clone();let (held_tx,held_rx)=mpsc::channel();let (release_tx,release_rx)=mpsc::channel();
    let hold=thread::spawn(move||local.write(|_|{held_tx.send(()).unwrap();release_rx.recv_timeout(TIMEOUT).unwrap();Ok(())}));held_rx.recv_timeout(TIMEOUT).unwrap();
    let in_flight=thread::spawn(move||{let status=old.execute_batch("INSERT INTO visible VALUES(1,'first'); INSERT INTO visible VALUES(2,'second')",&[],10,8192,|_|Ok(true)).unwrap();(old,status)});
    wait_until(||srv.handle.inflight()==1);
    let handle=srv.handle.clone();let (done_tx,done_rx)=mpsc::channel();
    let reloader=thread::spawn(move||done_tx.send(handle.reload_from_file(expected,staged)).unwrap());
    wait_until(||srv.handle.is_pending());assert!(matches!(done_rx.try_recv(),Err(mpsc::TryRecvError::Empty)));
    assert_eq!(idle_admin.execute("INSERT INTO visible VALUES(3,'pending-denied')",&[],10,8192,|_|Ok(true)).unwrap(),server::AUTH_REQUIRED);drop(idle_admin);
    release_tx.send(()).unwrap();hold.join().unwrap().unwrap();
    let (mut writer_client,status)=in_flight.join().unwrap();assert_eq!(status,server::OK);
    assert_eq!(done_rx.recv_timeout(TIMEOUT).unwrap().unwrap(),AccountConfigurationStatus{epoch:2,fingerprint:next});reloader.join().unwrap();
    assert_eq!(writer_client.execute_batch("INSERT INTO visible VALUES(4,'post-denied'); INSERT INTO visible VALUES(5,'post-denied')",&[],10,8192,|_|Ok(true)).unwrap(),server::AUTH_REQUIRED);drop(writer_client);
    assert!(db.get("visible",1).unwrap().is_some());assert!(db.get("visible",2).unwrap().is_some());for id in 3..=5{assert!(db.get("visible",id).unwrap().is_none());}
    let mut r=rel_client(srv.addr,&ca,"reader",READER_PW,id,&reader);
    assert_eq!(r.execute("SELECT * FROM visible",&[],10,8192,|_|Ok(true)).unwrap(),server::OK);
    assert_eq!(r.execute("SELECT * FROM hidden",&[],10,8192,|_|Ok(true)).unwrap(),server::DENIED);
    assert_eq!(r.execute_batch("INSERT INTO visible VALUES(6,'denied'); INSERT INTO visible VALUES(7,'denied')",&[],10,8192,|_|Ok(true)).unwrap(),server::DENIED);
    r.quit().unwrap();drop(r);
    let mut invalid=Users::new().unwrap();invalid.pin_database_identity(id).unwrap();invalid.add_relational("owner",Role::Admin,OWNER_PW,&[]).unwrap();invalid.require_signing_key("owner",&owner.public_key().unwrap()).unwrap();invalid.add_relational("reader",Role::ReadOnly,READER_PW,&["missing".into()]).unwrap();invalid.require_signing_key("reader",&reader_key).unwrap();let bad=d.path().join("bad-acl");invalid.save_new(&bad).unwrap();
    assert!(srv.handle.reload_from_file(next,&bad).is_err());assert_eq!(srv.handle.status().unwrap().epoch,2);
    let mut admin=rel_client(srv.addr,&ca,"owner",OWNER_PW,id,&owner);assert_eq!(admin.execute("SELECT * FROM hidden",&[],10,8192,|_|Ok(true)).unwrap(),server::OK);admin.quit().unwrap();drop(admin);
    srv.shutdown();
}

struct ChildGuard(Child);
impl Drop for ChildGuard{fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}
fn text_hash(bytes:[u8;32])->String{bytes.iter().map(|b|format!("{b:02x}")).collect()}
#[test]
fn real_cli_local_stdin_reload_no_listener_restart(){
    let d=tempfile::tempdir().unwrap();let (ca,cert,tls_key)=certs(d.path());
    let data=d.path().join("data");let id={let db=SharedDb::new(Db::create_encrypted(&data,4096,DB_PW,None).unwrap()).unwrap();db.capture_rollback_anchor().unwrap().identity()};
    let owner=OwnerSigningKey::generate().unwrap();let writer=OwnerSigningKey::generate().unwrap();let initial=staged_users(d.path(),id,false,&owner,&writer);
    let mut new=Users::load(&initial).unwrap();let expected=new.configuration_fingerprint().unwrap();new.revoke_account_key("writer").unwrap();let next=new.configuration_fingerprint().unwrap();
    let staged=d.path().join("next");new.save_new(&staged).unwrap();let pw=d.path().join("db-pw");fs::write(&pw,DB_PW).unwrap();
    let cmd=env!("CARGO_BIN_EXE_atomdb-server");
    let o=Command::new(cmd).arg("users-config-fingerprint").arg(&initial).output().unwrap();assert!(o.status.success());assert_eq!(String::from_utf8_lossy(&o.stdout).trim(),text_hash(expected));
    let mut p=ChildGuard(Command::new(cmd).arg("serve").arg(&data).arg(&pw).arg(&initial).arg(&cert).arg(&tls_key).arg(d.path().join("audit")).arg("127.0.0.1:0").args(["--require-owner-keys","--account-reload-stdin"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap());
    let stdout=p.0.stdout.take().unwrap();let (tx,rx)=mpsc::channel();
    let reader=thread::spawn(move||{for line in BufReader::new(stdout).lines(){if let Ok(line)=line{if tx.send(line).is_err(){break;}}else{break;}}});
    let listen=rx.recv_timeout(TIMEOUT).unwrap();let addr:SocketAddr=listen.split_whitespace().nth(6).unwrap().parse().unwrap();
    let ready=rx.recv_timeout(TIMEOUT).unwrap();assert_eq!(ready,format!("AUTH3-CONTROL READY epoch=1 fingerprint={}",text_hash(expected)));
    let mut writer_client=raw_client(addr,&ca,"writer",WRITER_PW,id,&writer);assert_eq!(writer_client.put(8,b"before").unwrap().status,server::OK);
    let stdin=p.0.stdin.as_mut().unwrap();
    writeln!(stdin,"reload\t{}\t{}",text_hash([0;32]),staged.display()).unwrap();stdin.flush().unwrap();assert!(rx.recv_timeout(TIMEOUT).unwrap().starts_with("AUTH3-CONTROL ERROR"));
    assert_eq!(writer_client.get(8).unwrap().data,b"before");
    writeln!(stdin,"reload\t{}\t{}",text_hash(expected),staged.display()).unwrap();stdin.flush().unwrap();
    assert_eq!(rx.recv_timeout(TIMEOUT).unwrap(),format!("AUTH3-CONTROL OK epoch=2 fingerprint={}",text_hash(next)));
    assert_eq!(writer_client.put(9,b"denied").unwrap().status,server::AUTH_REQUIRED);drop(writer_client);
    login_failed(addr,&ca,"writer",WRITER_PW,id,&writer);
    let mut admin=raw_client(addr,&ca,"owner",OWNER_PW,id,&owner);assert_eq!(admin.get(8).unwrap().data,b"before");assert_eq!(admin.get(9).unwrap().status,server::NOT_FOUND);admin.quit().unwrap();drop(admin);
    assert!(p.0.try_wait().unwrap().is_none(),"listener restarted unexpectedly");
    drop(p);reader.join().unwrap();
}
