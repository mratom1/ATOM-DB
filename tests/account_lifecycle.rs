#![cfg(all(feature="server-pq",unix))]
use atomdb::{
    Db,pq_identity::OwnerSigningKey,
    server::{self,AccountKeyChange,Client,Options,RelClient,Role,Server,Users},
    relational::RelDb,snapshot::{SharedDb,SharedRelDb},sql,
};
use std::{fs,path::{Path,PathBuf},net::SocketAddr,process::Command,sync::{Arc,atomic::{AtomicBool,Ordering}},thread,time::Duration};
const OLD_PASSWORD:&[u8]=b"fixture old owner password";
const NEW_PASSWORD:&[u8]=b"fixture new owner password";
const READER_PASSWORD:&[u8]=b"fixture readonly password";
const TIMEOUT:Duration=Duration::from_secs(10);

fn certs(d:&Path)->(PathBuf,PathBuf,PathBuf){
    let ca=d.join("ca.pem");let ca_key=d.join("ca.key");let cert=d.join("cert.pem");let key=d.join("key.pem");let csr=d.join("server.csr");let ext=d.join("extensions");
    let openssl=|args:&[&str]|{let o=Command::new("openssl").args(args).output().unwrap();assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));};
    let s=|p:&Path|p.to_str().unwrap().to_owned();
    openssl(&["req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=Atom QA CA","-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign,cRLSign","-keyout",&s(&ca_key),"-out",&s(&ca)]);
    openssl(&["req","-newkey","rsa:2048","-nodes","-subj","/CN=localhost","-keyout",&s(&key),"-out",&s(&csr)]);
    fs::write(&ext,"subjectAltName=DNS:localhost\nbasicConstraints=critical,CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n").unwrap();
    openssl(&["x509","-req","-in",&s(&csr),"-CA",&s(&ca),"-CAkey",&s(&ca_key),"-CAcreateserial","-days","1","-extfile",&s(&ext),"-out",&s(&cert)]);
    (ca,cert,key)
}
struct Running{addr:SocketAddr,stop:Arc<AtomicBool>,worker:Option<thread::JoinHandle<atomdb::Result<()>>>}
impl Running{
    fn new(srv:Server)->Self{let addr=srv.local_addr().unwrap();let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();let worker=thread::spawn(move||srv.serve(flag));Self{addr,stop,worker:Some(worker)}}
    fn shutdown(&mut self){self.stop.store(true,Ordering::Release);self.worker.take().unwrap().join().unwrap().unwrap();}
}
impl Drop for Running{fn drop(&mut self){self.stop.store(true,Ordering::Release);if let Some(w)=self.worker.take(){let _=w.join();}}}
fn options()->Options{
    let mut o=Options::default();o.require_owner_keys=true;o.attempts_per_window=100;// CLI key operations can exceed three seconds in unoptimized builds.
    o.io_timeout=Duration::from_secs(30);o
}
fn login(c:&mut Client,name:&str,pw:&[u8],id:[u8;16],key:&OwnerSigningKey)->bool{
    c.authenticate_with_key(name,pw,id,key).is_ok_and(|r|r.status==server::OK)
}
fn cli(args:&[&Path],ok:bool){
    let o=Command::new(env!("CARGO_BIN_EXE_atomdb-server")).args(args).output().unwrap();
    assert_eq!(o.status.success(),ok,"command {:?}: stdout={} stderr={}",args,String::from_utf8_lossy(&o.stdout),String::from_utf8_lossy(&o.stderr));
}
fn keypair_fixture(d:&Path,basename:&str)->(PathBuf,PathBuf){
    let der=d.join(format!("{basename}.der"));let public=d.join(format!("{basename}.public"));
    let o=Command::new("openssl").args(["genpkey","-algorithm","ML-DSA-65","-outform","DER","-out"]).arg(&der).output().unwrap();assert!(o.status.success());
    use std::os::unix::fs::PermissionsExt;fs::set_permissions(&der,fs::Permissions::from_mode(0o600)).unwrap();
    cli(&[Path::new("key-public"),&der,&public],true);(der,public)
}

#[test]
fn actual_cli_key_rotation_recovery_revocation_and_drained_restart(){
    let d=tempfile::tempdir().unwrap();
    let (ca,cert,key)=certs(d.path());
    let db=SharedDb::new(Db::create_encrypted(d.path().join("data"),4096,b"fixture db password",None).unwrap()).unwrap();
    db.put(7,b"original").unwrap();let id=db.capture_rollback_anchor().unwrap().identity();
    let owner=OwnerSigningKey::generate().unwrap();let reader=OwnerSigningKey::generate().unwrap();
    let mut users=Users::new().unwrap();users.pin_database_identity(id).unwrap();
    users.add("owner",Role::Admin,OLD_PASSWORD).unwrap();users.require_signing_key("owner",&owner.public_key().unwrap()).unwrap();
    users.add("reader",Role::ReadOnly,READER_PASSWORD).unwrap();users.require_signing_key("reader",&reader.public_key().unwrap()).unwrap();
    let initial=d.path().join("initial");users.save_new(&initial).unwrap();let initial_bytes=fs::read(&initial).unwrap();
    let (new_der,new_public)=keypair_fixture(d.path(),"new");
    let new_key=OwnerSigningKey::from_pkcs8(&fs::read(&new_der).unwrap()).unwrap();
    let request=d.path().join("request");let proof=d.path().join("proof");let rotated=d.path().join("rotated");
    let user=Path::new("owner");
    let rotate_args=[Path::new("users-rotate-key"),&initial,&rotated,user,&new_public,&request,&proof];
    // A key-owner proof is specific to the new key and exact configuration.
    cli(&[Path::new("users-key-request"),&initial,Path::new("rotate"),user,&new_public,&request],true);
    cli(&[Path::new("users-key-request"),&initial,Path::new("rotate"),user,&new_public,&request],false);
    assert!(owner.sign_account_key_request(&fs::read(&request).unwrap()).is_err());
    cli(&[Path::new("key-sign-request"),&new_der,&request,&proof],true);
    let original_proof=fs::read(&proof).unwrap();let mut damaged=original_proof.clone();damaged[100]^=1;fs::write(&proof,&damaged).unwrap();
    cli(&rotate_args,false);assert!(!rotated.exists());fs::write(&proof,&original_proof).unwrap();
    // Last admin may not be revoked even when there is another reader.
    let forbidden=d.path().join("forbidden");
    cli(&[Path::new("users-revoke-key"),&initial,&forbidden,user],false);assert!(!forbidden.exists());
    let bind=|store:&Path,audit:&str|Running::new(Server::bind("127.0.0.1:0".parse().unwrap(),db.clone(),Users::load(store).unwrap(),server::tls_config(&cert,&key).unwrap(),d.path().join(audit),options()).unwrap());
    let mut before=bind(&initial,"audit-initial");let mut active=Client::connect(before.addr,"localhost",&ca,TIMEOUT).unwrap();
    assert!(login(&mut active,"owner",OLD_PASSWORD,id,&owner));assert_eq!(active.get(7).unwrap().data,b"original");
    cli(&rotate_args,true);let rotated_bytes=fs::read(&rotated).unwrap();cli(&rotate_args,false);
    assert_eq!(fs::read(&rotated).unwrap(),rotated_bytes);assert_eq!(fs::read(&initial).unwrap(),initial_bytes);
    assert_eq!(String::from_utf8_lossy(&rotated_bytes).lines().next(),String::from_utf8_lossy(&initial_bytes).lines().next());
    let initial_text=String::from_utf8_lossy(&initial_bytes);let rotated_text=String::from_utf8_lossy(&rotated_bytes);
    let owner_prev=initial_text.lines().find(|l|l.starts_with("owner\t")).unwrap().split('\t').collect::<Vec<_>>();
    let owner_post=rotated_text.lines().find(|l|l.starts_with("owner\t")).unwrap().split('\t').collect::<Vec<_>>();
    assert_eq!(&owner_prev[..4],&owner_post[..4]);assert_ne!(owner_prev[4],owner_post[4]);
    assert_eq!(initial_text.lines().find(|l|l.starts_with("reader\t")),rotated_text.lines().find(|l|l.starts_with("reader\t")));
    // Staging is not live activation: old session still works until shutdown.
    assert_eq!(active.get(7).unwrap().data,b"original");
    before.shutdown();assert!(active.get(7).is_err());drop(active);
    let mut after=bind(&rotated,"audit-rotated");let connect=||Client::connect(after.addr,"localhost",&ca,TIMEOUT).unwrap();
    assert!(!login(&mut connect(),"owner",OLD_PASSWORD,id,&owner));
    let mut new=connect();assert!(login(&mut new,"owner",OLD_PASSWORD,id,&new_key));assert_eq!(new.put(7,b"rotated").unwrap().status,server::OK);new.quit().unwrap();drop(new);
    let mut r=connect();assert!(login(&mut r,"reader",READER_PASSWORD,id,&reader));assert_eq!(r.get(7).unwrap().data,b"rotated");assert_eq!(r.put(7,b"forbidden").unwrap().status,server::DENIED);r.quit().unwrap();drop(r);
    after.shutdown();

    // Recover sole administrator while its existing private key is unavailable.
    let (recover_der,recover_public)=keypair_fixture(d.path(),"recover");
    let recover_key=OwnerSigningKey::from_pkcs8(&fs::read(&recover_der).unwrap()).unwrap();
    let recover_request=d.path().join("recover-request");let recover_proof=d.path().join("recover-proof");let recovered=d.path().join("recovered");
    cli(&[Path::new("users-key-request"),&rotated,Path::new("recover"),user,&recover_public,&recover_request],true);
    cli(&[Path::new("key-sign-request"),&recover_der,&recover_request,&recover_proof],true);
    let pwd=d.path().join("new-password");fs::write(&pwd,OLD_PASSWORD).unwrap();
    let rec=[Path::new("users-recover-key"),&rotated,&recovered,user,&pwd,&recover_public,&recover_request,&recover_proof];
    cli(&rec,false);assert!(!recovered.exists());
    fs::write(&pwd,NEW_PASSWORD).unwrap();
    // Recovery proof cannot authorize the different rotation action.
    cli(&[Path::new("users-rotate-key"),&rotated,&recovered,user,&recover_public,&recover_request,&recover_proof],false);
    cli(&rec,true);
    let recovered_bytes=fs::read(&recovered).unwrap();
    for pw in [OLD_PASSWORD,NEW_PASSWORD,READER_PASSWORD]{assert!(!recovered_bytes.windows(pw.len()).any(|w|w==pw));}
    assert_eq!(fs::read(&rotated).unwrap(),rotated_bytes);
    // State-bound request from before rotation cannot authorize a new store.
    let mut stale=Users::load(&recovered).unwrap();
    assert!(stale.rotate_account_key("owner",&fs::read(&new_public).unwrap(),&fs::read(&request).unwrap(),&original_proof).is_err());
    let mut server=bind(&recovered,"audit-recovered");let connect=||Client::connect(server.addr,"localhost",&ca,TIMEOUT).unwrap();
    assert!(!login(&mut connect(),"owner",OLD_PASSWORD,id,&recover_key));
    assert!(!login(&mut connect(),"owner",NEW_PASSWORD,id,&new_key));
    let mut a=connect();assert!(login(&mut a,"owner",NEW_PASSWORD,id,&recover_key));assert_eq!(a.get(7).unwrap().data,b"rotated");a.quit().unwrap();drop(a);
    server.shutdown();
    let revoked=d.path().join("revoked");cli(&[Path::new("users-revoke-key"),&recovered,&revoked,Path::new("reader")],true);
    let mut final_server=bind(&revoked,"audit-revoked");let connect=||Client::connect(final_server.addr,"localhost",&ca,TIMEOUT).unwrap();
    assert!(!login(&mut connect(),"reader",READER_PASSWORD,id,&reader));
    let mut a=connect();assert!(login(&mut a,"owner",NEW_PASSWORD,id,&recover_key));assert_eq!(a.get(7).unwrap().data,b"rotated");a.quit().unwrap();drop(a);
    final_server.shutdown();
    assert_eq!(db.get(7).unwrap().unwrap(),b"rotated");
}

#[test]
fn relational_new_account_proof_restart_acl_and_new_admin(){
    let d=tempfile::tempdir().unwrap();let (ca,cert,tls_key)=certs(d.path());
    let mut rel=RelDb::create_encrypted(d.path().join("data"),4096,b"fixture db password",None).unwrap();
    sql::execute_script(&mut rel,"CREATE TABLE visible (id UNSIGNED PRIMARY KEY, word TEXT); CREATE TABLE hidden (id UNSIGNED PRIMARY KEY, word TEXT); INSERT INTO visible VALUES(1,'မြန်မာ'); INSERT INTO hidden VALUES(1,'private');",|_|Ok(())).unwrap();
    let db=SharedRelDb::new(rel).unwrap();let id=db.capture_rollback_anchor().unwrap().identity();
    let owner=OwnerSigningKey::generate().unwrap();let backup=OwnerSigningKey::generate().unwrap();
    let (reader_der,reader_public)=keypair_fixture(d.path(),"reader");let reader=OwnerSigningKey::from_pkcs8(&fs::read(&reader_der).unwrap()).unwrap();
    let mut users=Users::new().unwrap();users.pin_database_identity(id).unwrap();users.add_relational("owner",Role::Admin,OLD_PASSWORD,&[]).unwrap();users.require_signing_key("owner",&owner.public_key().unwrap()).unwrap();
    let original=d.path().join("original");users.save_new(&original).unwrap();
    let key=reader.public_key().unwrap();let request=users.account_key_request(AccountKeyChange::Add,"reader",&key).unwrap();let proof=reader.sign_account_key_request(&request).unwrap();
    let backup_key=backup.public_key().unwrap();let backup_request=users.account_key_request(AccountKeyChange::Add,"backup",&backup_key).unwrap();let backup_proof=backup.sign_account_key_request(&backup_request).unwrap();
    assert!(users.add_account_key("reader",Role::ReadOnly,READER_PASSWORD,Some(&[]),&key,&request,&proof).is_err());
    let reader_req=d.path().join("reader-request");let reader_proof=d.path().join("reader-proof");let reader_pwd=d.path().join("reader-pwd");let with_reader=d.path().join("with-reader");
    fs::write(&reader_req,&request).unwrap();fs::write(&reader_proof,proof).unwrap();fs::write(&reader_pwd,READER_PASSWORD).unwrap();
    cli(&[Path::new("users-add-rel-key"),&original,&with_reader,Path::new("reader"),Path::new("readonly"),Path::new("visible"),&reader_pwd,&reader_public,&reader_req,&reader_proof],true);
    let mut users=Users::load(&with_reader).unwrap();
    // Prior state was superseded by a reader enrollment.
    assert!(users.add_account_key("backup",Role::Admin,NEW_PASSWORD,Some(&[]),&backup_key,&backup_request,&backup_proof).is_err());
    let req=users.account_key_request(AccountKeyChange::Add,"backup",&backup_key).unwrap();let proof=backup.sign_account_key_request(&req).unwrap();users.add_account_key("backup",Role::Admin,NEW_PASSWORD,Some(&[]),&backup_key,&req,&proof).unwrap();
    users.revoke_account_key("owner").unwrap();assert!(users.revoke_account_key("backup").is_err());
    let staged=d.path().join("staged");users.save_new(&staged).unwrap();
    let mut legacy=Users::new().unwrap();legacy.add("foo",Role::Admin,OLD_PASSWORD).unwrap();assert!(legacy.account_key_request(AccountKeyChange::Add,"backup",&backup_key).is_err());
    let mut srv=Running::new(Server::bind_relational("127.0.0.1:0".parse().unwrap(),db.clone(),Users::load(&staged).unwrap(),server::tls_config_relational(&cert,&tls_key).unwrap(),d.path().join("audit"),options()).unwrap());
    let connect=||RelClient::connect(srv.addr,"localhost",&ca,TIMEOUT).unwrap();
    let mut r=connect();assert_eq!(r.authenticate_with_key("reader",READER_PASSWORD,id,&reader).unwrap().status,server::OK);
    assert_eq!(r.execute("SELECT * FROM visible",&[],10,4096,|_|Ok(true)).unwrap(),server::OK);
    assert_eq!(r.execute("SELECT * FROM hidden",&[],10,4096,|_|Ok(true)).unwrap(),server::DENIED);
    assert_eq!(r.execute("UPDATE visible SET word='bad' WHERE id=1",&[],10,4096,|_|Ok(true)).unwrap(),server::DENIED);r.quit().unwrap();drop(r);
    let mut owner_client=connect();assert!(owner_client.authenticate_with_key("owner",OLD_PASSWORD,id,&owner).is_err());drop(owner_client);
    let mut a=connect();assert_eq!(a.authenticate_with_key("backup",NEW_PASSWORD,id,&backup).unwrap().status,server::OK);
    assert_eq!(a.execute("SELECT * FROM hidden",&[],10,4096,|_|Ok(true)).unwrap(),server::OK);a.quit().unwrap();drop(a);
    srv.shutdown();
}
