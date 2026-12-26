#![cfg(all(feature="server",unix))]
use atomdb::{Db,server::{self,Client,Options,Role,Server,Users},snapshot::SharedDb};
use rustls::{ClientConfig,ClientConnection,RootCertStore,StreamOwned,pki_types::ServerName};
use std::{fs,io::{Read,Write,BufReader},net::{TcpListener,TcpStream,SocketAddr,Shutdown},path::{Path,PathBuf},process::Command,sync::{Arc,Mutex,Barrier,atomic::{AtomicBool,Ordering}},thread,time::{Duration,Instant}};

const PW_R:&[u8]=b"fixture readonly secret";
const PW_W:&[u8]=b"fixture writer secret";
const PW_A:&[u8]=b"fixture admin secret";
const PAYLOAD:&[u8]=b"TLS RAW PAYLOAD fixture should not be on wire";
const ALPN:&[u8]=b"atomdb-raw-v1";
const TIMEOUT:Duration=Duration::from_secs(10);

fn openssl(args:&[&str]){
    let output=Command::new("openssl").args(args).output().expect("openssl available for test certs");
    assert!(output.status.success(),"openssl fixture generation failed: {}",String::from_utf8_lossy(&output.stderr));
}
fn certs(dir:&Path)->(PathBuf,PathBuf,PathBuf,PathBuf){
    let ca=dir.join("ca.pem");let ca_key=dir.join("ca.key");let crt=dir.join("server.pem");let key=dir.join("server.key");let csr=dir.join("server.csr");let ext=dir.join("extensions");let wrong=dir.join("wrongca.pem");let wrong_key=dir.join("wrongca.key");
    let s=|p:&Path|p.to_str().unwrap().to_owned();
    openssl(&["req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=ATOM DB QA CA","-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign,cRLSign","-keyout",&s(&ca_key),"-out",&s(&ca)]);
    openssl(&["req","-newkey","rsa:2048","-nodes","-subj","/CN=localhost","-keyout",&s(&key),"-out",&s(&csr)]);
    fs::write(&ext,"subjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n").unwrap();
    openssl(&["x509","-req","-in",&s(&csr),"-CA",&s(&ca),"-CAkey",&s(&ca_key),"-CAcreateserial","-days","1","-extfile",&s(&ext),"-out",&s(&crt)]);
    openssl(&["req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=Wrong QA CA","-addext","basicConstraints=critical,CA:TRUE","-keyout",&s(&wrong_key),"-out",&s(&wrong)]);
    (ca,crt,key,wrong)
}
struct Fixture{
    _dir:tempfile::TempDir,
    ca:PathBuf,wrong_ca:PathBuf,audit:PathBuf,db:SharedDb,addr:SocketAddr,
    stop:Arc<AtomicBool>,thread:Option<thread::JoinHandle<atomdb::Result<()>>>,monitor:server::Monitor,
}
impl Fixture{
    fn new(options:Options)->Self{
        let dir=tempfile::tempdir().unwrap();
        let (ca,cert,key,wrong_ca)=certs(dir.path());
        let mut users=Users::new().unwrap();
        users.add("reader",Role::ReadOnly,PW_R).unwrap();users.add("writer",Role::Writer,PW_W).unwrap();users.add("admin",Role::Admin,PW_A).unwrap();
        let store=dir.path().join("users");users.save_new(&store).unwrap();assert!(users.save_new(&store).is_err());
        let encoded=fs::read(&store).unwrap();
        for p in [PW_R,PW_W,PW_A]{assert!(!encoded.windows(p.len()).any(|w|w==p));}
        assert!(String::from_utf8_lossy(&encoded).contains("$argon2id$v=19$m=65536,t=3,p=1$"));
        let db=SharedDb::new(Db::create_encrypted(dir.path().join("data.atomdb"),4096,b"fixture storage",None).unwrap()).unwrap();
        db.put(7,b"original").unwrap();
        if options.max_value_bytes<1024*1024{db.put(9,&vec![0;options.max_value_bytes+100]).unwrap();}
        let audit=dir.path().join("audit.log");
        let server=Server::bind("127.0.0.1:0".parse().unwrap(),db.clone(),Users::load(&store).unwrap(),server::tls_config(&cert,&key).unwrap(),&audit,options).unwrap();
        let addr=server.local_addr().unwrap();let monitor=server.monitor();
        let stop=Arc::new(AtomicBool::new(false));let s=stop.clone();
        let worker=thread::spawn(move||server.serve(s));
        Self{_dir:dir,ca,wrong_ca,audit,db,addr,stop,thread:Some(worker),monitor}
    }
    fn client(&self)->Client{Client::connect(self.addr,"localhost",&self.ca,TIMEOUT).unwrap()}
    fn shutdown(&mut self){self.stop.store(true,Ordering::Release);self.thread.take().unwrap().join().unwrap().unwrap();}
}
impl Drop for Fixture{fn drop(&mut self){self.stop.store(true,Ordering::Release);if let Some(t)=self.thread.take(){let _=t.join();}}}
fn raw_tls(addr:SocketAddr,ca:&Path)->StreamOwned<ClientConnection,TcpStream>{
    let mut roots=RootCertStore::empty();
    let mut f=BufReader::new(fs::File::open(ca).unwrap());
    for cert in rustls_pemfile::certs(&mut f){roots.add(cert.unwrap()).unwrap();}
    #[allow(deprecated)]
    let mut cfg=ClientConfig::builder_with_provider(server::tls_crypto_provider())
        .with_protocol_versions(&[&rustls::version::TLS13]).unwrap().with_root_certificates(roots).with_no_client_auth();
    cfg.alpn_protocols=vec![ALPN.to_vec()];
    let mut socket=TcpStream::connect(addr).unwrap();socket.set_read_timeout(Some(TIMEOUT)).unwrap();socket.set_write_timeout(Some(TIMEOUT)).unwrap();
    let mut c=ClientConnection::new(Arc::new(cfg),ServerName::try_from("localhost".to_string()).unwrap()).unwrap();
    while c.is_handshaking(){c.complete_io(&mut socket).unwrap();}
    assert_eq!(c.protocol_version(),Some(rustls::ProtocolVersion::TLSv1_3));
    #[cfg(feature="server-pq")]
    {
        assert_eq!(c.negotiated_key_exchange_group().unwrap().name(),rustls::NamedGroup::X25519MLKEM768);
        assert_eq!(c.negotiated_cipher_suite().unwrap().suite(),rustls::CipherSuite::TLS13_AES_256_GCM_SHA384);
    }
    StreamOwned::new(c,socket)
}
fn raw_frame(stream:&mut impl Write,b:&[u8]){stream.write_all(&(b.len()as u32).to_be_bytes()).unwrap();stream.write_all(b).unwrap();stream.flush().unwrap();}
fn raw_reply(stream:&mut impl Read)->Vec<u8>{let mut h=[0;4];stream.read_exact(&mut h).unwrap();let mut b=vec![0;u32::from_be_bytes(h)as usize];stream.read_exact(&mut b).unwrap();b}
fn auth_frame(name:&str,pw:&[u8])->Vec<u8>{let mut b=vec![server::AUTH,name.len()as u8];b.extend_from_slice(name.as_bytes());b.extend_from_slice(pw);b}
fn wait_until(f:impl Fn()->bool){let start=Instant::now();while !f(){assert!(start.elapsed()<TIMEOUT);thread::sleep(Duration::from_millis(5));}}

#[test]
fn actual_tls_verified_ca_hostname_auth_roles_malformed_and_audit(){
    let mut options=Options::default();options.attempts_per_window=50;options.max_value_bytes=4096;
    let mut f=Fixture::new(options);
    assert!(Client::connect(f.addr,"localhost",&f.wrong_ca,TIMEOUT).is_err());
    assert!(Client::connect(f.addr,"wrong.example",&f.ca,TIMEOUT).is_err());
    let mut anonymous=f.client();assert_eq!(anonymous.get(7).unwrap().status,server::AUTH_REQUIRED);drop(anonymous);
    let mut wrong=f.client();assert_eq!(wrong.authenticate("reader",b"wrong password").unwrap().status,server::AUTH_REQUIRED);drop(wrong);
    let mut unknown=f.client();assert_eq!(unknown.authenticate("nobody",PW_R).unwrap().status,server::AUTH_REQUIRED);drop(unknown);
    let mut r=f.client();assert_eq!(r.authenticate("reader",PW_R).unwrap().status,server::OK);
    assert_eq!(r.get(7).unwrap().data,b"original");
    assert_eq!(r.get(9).unwrap().status,server::INVALID); // exceeds configured bound, no full blob read
    assert_eq!(r.get(8).unwrap().status,server::NOT_FOUND);
    assert_eq!(r.put(7,b"denied").unwrap().status,server::DENIED);
    assert_eq!(r.delete(7).unwrap().status,server::DENIED);
    assert_eq!(r.check().unwrap().status,server::DENIED);
    assert_eq!(r.request(&[server::GET]).unwrap().status,server::INVALID);
    assert_eq!(r.quit().unwrap().status,server::OK);drop(r);
    let mut w=f.client();assert_eq!(w.authenticate("writer",PW_W).unwrap().status,server::OK);
    assert_eq!(w.put(u64::MAX,PAYLOAD).unwrap().status,server::OK);assert_eq!(w.get(u64::MAX).unwrap().data,PAYLOAD);
    assert_eq!(w.check().unwrap().status,server::DENIED);assert_eq!(w.delete(8).unwrap().status,server::NOT_FOUND);
    assert_eq!(w.put(8,b"delete me").unwrap().status,server::OK);assert_eq!(w.delete(8).unwrap().status,server::OK);
    w.quit().unwrap();drop(w);
    let mut a=f.client();assert_eq!(a.authenticate("admin",PW_A).unwrap().status,server::OK);
    assert_eq!(u64::from_le_bytes(a.check().unwrap().data.try_into().unwrap()),3);a.quit().unwrap();drop(a);
    // Malformed and oversized pre-auth TLS frame, server rejects before allocating.
    let mut raw=raw_tls(f.addr,&f.ca);
    raw.write_all(&u32::MAX.to_be_bytes()).unwrap();raw.flush().unwrap();
    let mut b=[0];assert!(match raw.read(&mut b){Ok(0)|Err(_)=>true,_=>false});drop(raw);
    // Authenticated oversized frame header also fail closed.
    let mut raw=raw_tls(f.addr,&f.ca);raw_frame(&mut raw,&auth_frame("writer",PW_W));assert_eq!(raw_reply(&mut raw),[server::OK]);
    raw.write_all(&5000u32.to_be_bytes()).unwrap();raw.flush().unwrap();
    assert!(match raw.read(&mut b){Ok(0)|Err(_)=>true,_=>false});drop(raw);
    // Non-TLS raw bytes are not accepted.
    let mut plain=TcpStream::connect(f.addr).unwrap();plain.set_read_timeout(Some(TIMEOUT)).unwrap();
    let b=auth_frame("writer",PW_W);
    let _=plain.write_all(&(b.len()as u32).to_be_bytes());let _=plain.write_all(&b);
    let _=plain.shutdown(Shutdown::Both);drop(plain);
    wait_until(||f.monitor.active()==0);
    assert_eq!(f.db.get(7).unwrap().unwrap(),b"original");assert_eq!(f.db.get(u64::MAX).unwrap().unwrap(),PAYLOAD);assert_eq!(f.db.check().unwrap(),3);
    f.shutdown();
    let audit=fs::read(&f.audit).unwrap();
    for forbidden in [PW_R,PW_W,PW_A,PAYLOAD,b"wrong password"]{assert!(!audit.windows(forbidden.len()).any(|w|w==forbidden));}
    let audit=String::from_utf8(audit).unwrap();
    assert!(audit.contains("\tauth\tdenied"));assert!(audit.contains("\tput\tintent"));assert!(audit.contains("\tput\tdenied"));assert!(audit.contains("\tframe\tmalformed"));
}

fn proxy_copy(mut from:TcpStream,mut to:TcpStream,capture:Arc<Mutex<Vec<u8>>>){
    let mut b=[0;4096];
    loop{
        let n=match from.read(&mut b){Ok(0)|Err(_)=>break,Ok(n)=>n};
        {let mut cap=capture.lock().unwrap();assert!(cap.len()+n<1024*1024);cap.extend_from_slice(&b[..n]);}
        if to.write_all(&b[..n]).is_err(){break;}
    }
    let _=to.shutdown(Shutdown::Write);
}
#[test]
fn actual_tls_proxy_capture_no_plaintext_password_or_value(){
    let mut f=Fixture::new(Options::default());
    let listener=TcpListener::bind("127.0.0.1:0").unwrap();let proxy_addr=listener.local_addr().unwrap();
    let cap=Arc::new(Mutex::new(Vec::new()));let captured=cap.clone();let addr=f.addr;
    let proxy=thread::spawn(move||{
        let (client,_)=listener.accept().unwrap();let server=TcpStream::connect(addr).unwrap();
        client.set_read_timeout(Some(TIMEOUT)).unwrap();server.set_read_timeout(Some(TIMEOUT)).unwrap();
        let tcap=captured.clone();let c=client.try_clone().unwrap();let s=server.try_clone().unwrap();
        let t=thread::spawn(move||proxy_copy(c,s,tcap));proxy_copy(server,client,captured);t.join().unwrap();
    });
    let mut client=Client::connect(proxy_addr,"localhost",&f.ca,TIMEOUT).unwrap();
    assert_eq!(client.authenticate("writer",PW_W).unwrap().status,server::OK);
    assert_eq!(client.put(11,PAYLOAD).unwrap().status,server::OK);assert_eq!(client.get(11).unwrap().data,PAYLOAD);
    client.quit().unwrap();drop(client);proxy.join().unwrap();
    let bytes=cap.lock().unwrap();assert!(bytes.len()>PAYLOAD.len()+PW_W.len());
    for sensitive in [PW_W,PAYLOAD]{assert!(!bytes.windows(sensitive.len()).any(|w|w==sensitive));}
    drop(bytes);assert_eq!(f.db.get(11).unwrap().unwrap(),PAYLOAD);f.shutdown();
}
#[test]
fn bounded_connection_and_auth_rate_limits(){
    let mut options=Options::default();
    options.max_connections=1;options.max_auth_inflight=1;options.attempts_per_window=2;
    let mut f=Fixture::new(options);
    let mut first=f.client();assert_eq!(first.authenticate("reader",PW_R).unwrap().status,server::OK);
    assert!(Client::connect(f.addr,"localhost",&f.ca,TIMEOUT).is_err());assert!(f.monitor.rejected()>=1);
    first.quit().unwrap();drop(first);wait_until(||f.monitor.active()==0);
    let mut bad=f.client();assert_eq!(bad.authenticate("reader",b"wrong").unwrap().status,server::AUTH_REQUIRED);drop(bad);wait_until(||f.monitor.active()==0);
    let mut limited=f.client();assert_eq!(limited.authenticate("reader",PW_R).unwrap().status,server::RATE_LIMITED);drop(limited);
    f.shutdown();let audit=fs::read_to_string(&f.audit).unwrap();assert!(audit.contains("rate_limited"));
}
#[test]
fn concurrent_tls_clients_bound_argon2_inflight(){
    let mut options=Options::default();options.max_connections=6;options.max_auth_inflight=1;options.attempts_per_window=30;
    let mut f=Fixture::new(options);let barrier=Arc::new(Barrier::new(5));let mut threads=vec![];
    for _ in 0..4{
        let addr=f.addr;let ca=f.ca.clone();let b=barrier.clone();
        threads.push(thread::spawn(move||{
            let mut client=Client::connect(addr,"localhost",ca,TIMEOUT).unwrap();b.wait();
            let status=client.authenticate("writer",PW_W).unwrap().status;
            if status==server::OK{client.quit().unwrap();}
            status
        }));
    }
    barrier.wait();let statuses:Vec<_>=threads.into_iter().map(|t|t.join().unwrap()).collect();
    assert!(statuses.contains(&server::OK)&&statuses.contains(&server::BUSY));
    assert!(statuses.iter().all(|s|*s==server::OK||*s==server::BUSY));
    f.shutdown();assert_eq!(f.db.check().unwrap(),1);
}
#[test]
fn strict_phc_config_rejects_expensive_or_malformed_parameters(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("users");
    let mut users=Users::new().unwrap();users.add("reader",Role::ReadOnly,PW_R).unwrap();users.save_new(&p).unwrap();
    assert!(Users::load(&p).is_ok());
    let valid=fs::read_to_string(&p).unwrap();
    fs::write(&p,valid.replace("m=65536","m=999999999")).unwrap();
    assert!(Users::load(&p).is_err());
    fs::write(&p,valid.replace("argon2id","argon2i")).unwrap();assert!(Users::load(&p).is_err());
    fs::write(&p,valid).unwrap();
    use std::os::unix::fs::PermissionsExt;fs::set_permissions(&p,fs::Permissions::from_mode(0o644)).unwrap();
    assert!(Users::load(&p).is_err());
}


#[test]
fn absolute_auth_frame_deadline_releases_slow_peer(){
    let mut options=Options::default();options.io_timeout=Duration::from_secs(1);options.attempts_per_window=50;
    let mut f=Fixture::new(options);
    let mut raw=raw_tls(f.addr,&f.ca);
    // Drip bytes with each gap shorter than the idle timeout; complete
    // frame never arrives by absolute deadline.
    // Send only three of four length bytes; an idle-only timeout
    // would keep the connection alive after the most recent byte.
    for _ in 0..3{
        if raw.write_all(&[0]).and_then(|_|raw.flush()).is_err(){break;}
        thread::sleep(Duration::from_millis(400));
    }
    let deadline=Instant::now()+Duration::from_millis(300);
    while f.monitor.active()!=0&&Instant::now()<deadline{thread::sleep(Duration::from_millis(5));}
    assert_eq!(f.monitor.active(),0,"absolute deadline must close before fourth byte/idle timeout");
    drop(raw);let mut client=f.client();
    assert_eq!(client.authenticate("reader",PW_R).unwrap().status,server::OK);
    client.quit().unwrap();drop(client);f.shutdown();
}

#[test]
fn actual_cli_provision_serve_and_verified_tls_client(){
    let d=tempfile::tempdir().unwrap();let (ca,cert,key,_)=certs(d.path());
    let dbpath=d.path().join("raw.atomdb");let dbpw=d.path().join("db-pw");let userpw=d.path().join("user-pw");
    let store=d.path().join("users");let audit=d.path().join("audit");let value=d.path().join("value");
    fs::write(&dbpw,b"fixture storage").unwrap();fs::write(&userpw,PW_A).unwrap();fs::write(&value,PAYLOAD).unwrap();
    let db=Db::create_encrypted(&dbpath,4096,b"fixture storage",None).unwrap();drop(db);
    let exe=env!("CARGO_BIN_EXE_atomdb-server");
    let output=Command::new(exe).arg("users-create").arg(&store).args(["admin","admin"]).arg(&userpw).output().unwrap();
    assert!(output.status.success(),"provision CLI: {}",String::from_utf8_lossy(&output.stderr));
    let mut child=Command::new(exe).arg("serve").arg(&dbpath).arg(&dbpw).arg(&store).arg(&cert).arg(&key).arg(&audit).arg("127.0.0.1:0").stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    struct KillChild(std::process::Child);
    impl Drop for KillChild{fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}
    let stdout=child.stdout.take().unwrap();let mut child=KillChild(child);
    let mut line=String::new();use std::io::BufRead;
    BufReader::new(stdout).read_line(&mut line).unwrap();
    let addr=line.split_whitespace().find(|s|s.starts_with("127.0.0.1:")).expect("actual server bind address");
    let invoke=|cmd:&str,extra:Vec<&str>|{
        let mut c=Command::new(exe);c.args([cmd,addr,"localhost"]).arg(&ca).arg("admin").arg(&userpw);c.args(extra);
        let o=c.output().unwrap();assert!(o.status.success(),"CLI {cmd}: {}",String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    };
    assert!(invoke("client-put",vec!["1",value.to_str().unwrap()]).contains("committed"));
    assert_eq!(invoke("client-get",vec!["1"]).trim(),PAYLOAD.iter().map(|b|format!("{b:02x}")).collect::<String>());
    assert!(invoke("client-check",vec![]).contains("verified_records=1"));
    child.0.kill().unwrap();child.0.wait().unwrap();
    let mut db=Db::open_encrypted(&dbpath,b"fixture storage",None).unwrap();assert_eq!(db.get(1).unwrap().unwrap(),PAYLOAD);
}

#[cfg(feature="server-pq")]
#[test]
fn pq_server_denies_classical_downgrade_before_authentication(){
    let f=Fixture::new(Options::default());
    let mut roots=RootCertStore::empty();
    let mut file=BufReader::new(fs::File::open(&f.ca).unwrap());
    for cert in rustls_pemfile::certs(&mut file){roots.add(cert.unwrap()).unwrap();}
    #[allow(deprecated)]
    let provider=Arc::new(rustls::crypto::ring::default_provider());
    let mut cfg=ClientConfig::builder_with_provider(provider)
      .with_protocol_versions(&[&rustls::version::TLS13]).unwrap().with_root_certificates(roots).with_no_client_auth();
    cfg.alpn_protocols=vec![ALPN.to_vec()];
    let mut conn=ClientConnection::new(Arc::new(cfg),ServerName::try_from("localhost".to_owned()).unwrap()).unwrap();
    let mut socket=TcpStream::connect(f.addr).unwrap();socket.set_read_timeout(Some(TIMEOUT)).unwrap();socket.set_write_timeout(Some(TIMEOUT)).unwrap();
    let mut rejected=false;
    while conn.is_handshaking(){if conn.complete_io(&mut socket).is_err(){rejected=true;break;}}
    assert!(rejected,"classical-only peer must fail during handshake");
    // No user data or authentication delivered through a fallback link.
    let mut c=f.client();assert_eq!(c.authenticate("reader",PW_R).unwrap().status,server::OK);
    assert_eq!(c.get(7).unwrap().data,b"original");
}

#[cfg(feature="server-pq")]
#[test]
fn pq_key_bound_admin_and_reader_no_password_bypass_or_replay(){
    use atomdb::pq_identity::OwnerSigningKey;
    let dir=tempfile::tempdir().unwrap();let (ca,cert,tls_key,_)=certs(dir.path());
    let db=SharedDb::new(Db::create_encrypted(dir.path().join("db.atomdb"),4096,b"storage secret",None).unwrap()).unwrap();
    db.put(7,b"original").unwrap();let id=db.capture_rollback_anchor().unwrap().identity();
    let owner=OwnerSigningKey::generate().unwrap();let reader=OwnerSigningKey::generate().unwrap();
    let mut users=Users::new().unwrap();users.pin_database_identity(id).unwrap();
    users.add("owner",Role::Admin,PW_A).unwrap();users.add("reader",Role::ReadOnly,PW_R).unwrap();
    users.require_signing_key("owner",&owner.public_key().unwrap()).unwrap();
    assert!(users.require_signing_key("reader",&owner.public_key().unwrap()).is_err());
    assert!(users.save_new(dir.path().join("incomplete")).is_err());
    users.require_signing_key("reader",&reader.public_key().unwrap()).unwrap();
    let store=dir.path().join("users");users.save_new(&store).unwrap();
    assert!(fs::read_to_string(&store).unwrap().starts_with("ATOMDB-AUTH3\t"));
    let other=SharedDb::new(Db::create_encrypted(dir.path().join("other.atomdb"),4096,b"storage secret",None).unwrap()).unwrap();
    let mut options=Options::default();options.require_owner_keys=true;options.attempts_per_window=50;
    assert!(Server::bind("127.0.0.1:0".parse().unwrap(),other,Users::load(&store).unwrap(),server::tls_config(&cert,&tls_key).unwrap(),dir.path().join("bad-audit"),options.clone()).is_err());
    let mut legacy=Users::new().unwrap();legacy.add("owner",Role::Admin,PW_A).unwrap();
    assert!(Server::bind("127.0.0.1:0".parse().unwrap(),db.clone(),legacy,server::tls_config(&cert,&tls_key).unwrap(),dir.path().join("legacy-audit"),options.clone()).is_err());
    let audit=dir.path().join("audit");let srv=Server::bind("127.0.0.1:0".parse().unwrap(),db.clone(),Users::load(&store).unwrap(),server::tls_config(&cert,&tls_key).unwrap(),&audit,options).unwrap();
    let addr=srv.local_addr().unwrap();let stop=Arc::new(AtomicBool::new(false));let s=stop.clone();let worker=thread::spawn(move||srv.serve(s));
    let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
        let connect=||Client::connect(addr,"localhost",&ca,TIMEOUT).unwrap();
        let mut old=connect();assert_eq!(old.authenticate("owner",PW_A).unwrap().status,server::KEY_PROOF_REQUIRED);
        assert_ne!(old.put(7,b"bypass").unwrap().status,server::OK);drop(old);
        let mut wrong=connect();assert_eq!(wrong.authenticate_with_key("owner",PW_A,id,&reader).unwrap().status,server::AUTH_REQUIRED);drop(wrong);
        let mut wrong_db=connect();assert!(wrong_db.authenticate_with_key("owner",PW_A,[1;16],&owner).is_err());drop(wrong_db);
        let mut wrong_pw=connect();assert!(wrong_pw.authenticate_with_key("owner",PW_R,id,&owner).is_err());drop(wrong_pw);
        // Real raw challenge proof then captured proof replay on new TLS session.
        let mut raw=raw_tls(addr,&ca);raw_frame(&mut raw,&auth_frame("owner",PW_A));let ch=raw_reply(&mut raw);
        assert_eq!(ch[0],server::KEY_PROOF_REQUIRED);assert_eq!(&ch[1..17],&id);
        let binding=raw.conn.export_keying_material([0;32],b"EXPORTER-ATOMDB-MLDSA65-LOGIN-V1",Some(ALPN)).unwrap();
        let sig=owner.sign_login_challenge(id,ch[17..].try_into().unwrap(),binding,"owner").unwrap();
        let mut proof=vec![server::KEY_PROOF];proof.extend_from_slice(&sig);
        raw_frame(&mut raw,&proof);assert_eq!(raw_reply(&mut raw),[server::OK]);
        raw_frame(&mut raw,&[server::QUIT]);assert_eq!(raw_reply(&mut raw),[server::OK]);drop(raw);
        let mut replay=raw_tls(addr,&ca);raw_frame(&mut replay,&auth_frame("owner",PW_A));let fresh=raw_reply(&mut replay);assert_ne!(&fresh[17..],&ch[17..]);
        raw_frame(&mut replay,&proof);assert_eq!(raw_reply(&mut replay),[server::AUTH_REQUIRED]);drop(replay);
        let mut r=connect();assert_eq!(r.authenticate_with_key("reader",PW_R,id,&reader).unwrap().status,server::OK);
        assert_eq!(r.get(7).unwrap().data,b"original");assert_eq!(r.put(7,b"denied").unwrap().status,server::DENIED);
        assert_eq!(r.delete(7).unwrap().status,server::DENIED);r.quit().unwrap();drop(r);
        let mut a=connect();assert_eq!(a.authenticate_with_key("owner",PW_A,id,&owner).unwrap().status,server::OK);
        assert_eq!(a.put(7,b"approved").unwrap().status,server::OK);assert_eq!(a.check().unwrap().status,server::OK);a.quit().unwrap();
        assert_eq!(db.get(7).unwrap().unwrap(),b"approved");
    }));
    stop.store(true,Ordering::Release);worker.join().unwrap().unwrap();result.unwrap();
    let text=fs::read_to_string(audit).unwrap();assert!(text.contains("key_auth\tok"));assert!(text.contains("key_auth\tdenied"));
}
