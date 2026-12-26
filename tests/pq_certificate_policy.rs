//! Real OpenSSL-generated ML-DSA-65 X.509 chains, actual loopback TLS,
//! independently pinned account login proof, and negative downgrade tests.
#![cfg(all(feature="server-pq",unix))]
use atomdb::{
    Db,pq_identity::OwnerSigningKey,relational::RelDb,
    server::{self,Client,RelClient,Options,Role,Users,Server},
    snapshot::{SharedDb,SharedRelDb},
};
use std::{fs,path::{Path,PathBuf},process::Command,sync::{Arc,atomic::{AtomicBool,Ordering}},
    thread,time::Duration,net::SocketAddr};

const PW:&[u8]=b"test only secret password";
const TIMEOUT:Duration=Duration::from_secs(8);

fn openssl(args:&[&str]){
    let o=Command::new("openssl").args(args).output().expect("openssl executable");
    assert!(o.status.success(),"openssl command failed: {}",String::from_utf8_lossy(&o.stderr));
}
fn mk_ca(d:&Path,name:&str,algorithm:&str)->(PathBuf,PathBuf){
    let cert=d.join(format!("{name}.crt"));let key=d.join(format!("{name}.key"));
    openssl(&["req","-x509","-newkey",algorithm,"-nodes","-days","2","-subj",&format!("/CN={name}"),
        "-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign,cRLSign",
        "-keyout",key.to_str().unwrap(),"-out",cert.to_str().unwrap()]);
    (cert,key)
}
fn issue(d:&Path,name:&str,algorithm:&str,ca:&Path,ca_key:&Path,intermediate:bool)->(PathBuf,PathBuf){
    let cert=d.join(format!("{name}.crt"));let key=d.join(format!("{name}.key"));
    let csr=d.join(format!("{name}.csr"));let ext=d.join(format!("{name}.ext"));
    openssl(&["req","-new","-newkey",algorithm,"-nodes","-subj",&format!("/CN={name}"),
        "-keyout",key.to_str().unwrap(),"-out",csr.to_str().unwrap()]);
    fs::write(&ext,if intermediate{
        "basicConstraints=critical,CA:TRUE,pathlen:0\nkeyUsage=critical,keyCertSign,cRLSign\nsubjectKeyIdentifier=hash\n"
    }else{
        "basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:localhost\n"
    }).unwrap();
    openssl(&["x509","-req","-in",csr.to_str().unwrap(),"-CA",ca.to_str().unwrap(),
        "-CAkey",ca_key.to_str().unwrap(),"-CAcreateserial","-days","2","-extfile",ext.to_str().unwrap(),
        "-out",cert.to_str().unwrap()]);
    (cert,key)
}
fn chain(d:&Path,name:&str,certs:&[&Path])->PathBuf{
    let file=d.join(name);let mut bytes=Vec::new();
    for cert in certs{bytes.extend_from_slice(&fs::read(cert).unwrap());}
    fs::write(&file,bytes).unwrap();file
}

struct Running{
    addr:SocketAddr,stop:Arc<AtomicBool>,join:Option<thread::JoinHandle<atomdb::Result<()>>>,
}
impl Running{
    fn start(s:Server)->Self{
        let addr=s.local_addr().unwrap();let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();
        let join=thread::spawn(move||s.serve(flag));Self{addr,stop,join:Some(join)}
    }
}
impl Drop for Running{
    fn drop(&mut self){
        self.stop.store(true,Ordering::Release);
        if let Some(t)=self.join.take(){assert!(t.join().unwrap().is_ok());}
    }
}
fn raw_server(d:&Path,label:&str,tls:Arc<rustls::ServerConfig>)->Running{
    let db=SharedDb::new(Db::create_encrypted(d.join(format!("{label}.atomdb")),4096,PW,None).unwrap()).unwrap();
    let mut users=Users::new().unwrap();users.add("admin",Role::Admin,PW).unwrap();
    let mut opts=Options::default();opts.attempts_per_window=100;
    let s=Server::bind("127.0.0.1:0".parse().unwrap(),db,users,tls,d.join(format!("{label}.audit")),opts).unwrap();
    Running::start(s)
}

#[test]
fn real_strict_mldsa65_three_certificate_chain_pq_account_auth_and_crud(){
    let d=tempfile::tempdir().unwrap();let p=d.path();
    let (ca,ca_key)=mk_ca(p,"pq-root","ML-DSA-65");
    let (inter,inter_key)=issue(p,"pq-inter","ML-DSA-65",&ca,&ca_key,true);
    let (leaf,key)=issue(p,"pq-leaf","ML-DSA-65",&inter,&inter_key,false);
    let chain_file=chain(p,"valid-chain.pem",&[&leaf,&inter,&ca]);
    let tls=server::tls_config_strict_pq(&chain_file,&key).unwrap();
    assert_eq!(tls.crypto_provider().signature_verification_algorithms.supported_schemes(),vec![rustls::SignatureScheme::ML_DSA_65]);
    let raw=raw_server(p,"strict",tls);
    assert!(Client::connect_with_pq_cert(raw.addr,"wrong.example",&ca,TIMEOUT).is_err());
    let mut c=Client::connect_with_pq_cert(raw.addr,"localhost",&ca,TIMEOUT).unwrap();
    assert_eq!(c.authenticate("admin",PW).unwrap().status,server::OK);
    assert_eq!(c.put(77,"မြန်မာ".as_bytes()).unwrap().status,server::OK);
    assert_eq!(c.get(77).unwrap().data,"မြန်မာ".as_bytes());
    assert_eq!(c.quit().unwrap().status,server::OK);
    drop(c);drop(raw);

    let tls=server::tls_config_relational_strict_pq(&chain_file,&key).unwrap();
    let mut db=RelDb::create_encrypted(p.join("strict-rel.atomdb"),4096,PW,None).unwrap();
    atomdb::sql::execute_script(&mut db,"CREATE TABLE demo(id UNSIGNED PRIMARY KEY, note TEXT)",|_|Ok(())).unwrap();
    let id=db.capture_rollback_anchor().unwrap().identity();
    let db=SharedRelDb::new(db).unwrap();
    let owner_der=p.join("owner.der");
    openssl(&["genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",owner_der.to_str().unwrap()]);
    let der=fs::read(&owner_der).unwrap();
    let owner=OwnerSigningKey::from_pkcs8(&der).unwrap();
    let bad=OwnerSigningKey::generate().unwrap();
    let mut users=Users::new().unwrap();users.pin_database_identity(id).unwrap();
    users.add_relational("owner",Role::Admin,PW,&[]).unwrap();
    users.require_signing_key("owner",&owner.public_key().unwrap()).unwrap();
    let mut opts=Options::default();opts.require_owner_keys=true;opts.attempts_per_window=100;
    let runner=Running::start(Server::bind_relational("127.0.0.1:0".parse().unwrap(),db,users,tls,p.join("strict-rel.audit"),opts).unwrap());
    let mut wrong=RelClient::connect_with_pq_cert(runner.addr,"localhost",&ca,TIMEOUT).unwrap();
    assert!(wrong.authenticate_with_key("owner",PW,id,&bad).map(|r|r.status!=server::OK).unwrap_or(true));
    drop(wrong);
    let mut c=RelClient::connect_with_pq_cert(runner.addr,"localhost",&ca,TIMEOUT).unwrap();
    assert_eq!(c.authenticate_with_key("owner",PW,id,&owner).unwrap().status,server::OK);
    assert_eq!(c.execute("INSERT INTO demo VALUES(1,?)",&[atomdb::relational::Value::Text("လက်တွေ့".into())],4,4096,|_|Ok(true)).unwrap(),server::OK);
    let mut seen=vec![];
    assert_eq!(c.execute("SELECT note FROM demo WHERE id=1",&[],4,4096,|evt|{
        if evt.kind==atomdb::remote_sql::ROW{seen.extend(evt.values);}
        Ok(true)
    }).unwrap(),server::OK);
    assert_eq!(seen,vec![atomdb::relational::Value::Text("လက်တွေ့".into())]);
    assert_eq!(c.quit().unwrap().status,server::OK);
    drop(c);

    // Exercise the new strict C ABI entry point directly, including rejection
    // and zeroed output handle on failed certificate authentication.
    use atomdb::ffi;
    let addr=runner.addr.to_string();let ca=ca.to_str().unwrap();
    let open=|hostname:&str,h:&mut u64|unsafe{
        ffi::atomdb_remote_open_pq_cert(addr.as_ptr(),addr.len(),hostname.as_ptr(),hostname.len(),
            ca.as_ptr(),ca.len(),b"owner".as_ptr(),5,PW.as_ptr(),PW.len(),
            id.as_ptr(),id.len(),der.as_ptr(),der.len(),8000,h)
    };
    let mut h=111u64;
    assert_ne!(open("wrong.example",&mut h),ffi::OK);assert_eq!(h,0);
    assert_eq!(open("localhost",&mut h),ffi::OK);assert_ne!(h,0);
    let input="SELECT note FROM demo WHERE id=1";
    unsafe extern "C" fn capture(user:*mut std::ffi::c_void,event:*const ffi::AtomEvent)->i32{
        let event=unsafe{&*event};
        if event.kind==ffi::ROW {
            if event.count!=1{return 1;}
            let value=unsafe{&*event.values};
            if value.tag!=ffi::TEXT{return 1;}
            let output=unsafe{&mut *(user as *mut Vec<u8>)};
            output.extend_from_slice(unsafe{std::slice::from_raw_parts(value.bytes,value.len)});
        }
        0
    }
    let mut output=Vec::<u8>::new();
    assert_eq!(unsafe{ffi::atomdb_remote_query(h,input.as_ptr(),input.len(),std::ptr::null(),0,
        ffi::BASE_TYPES,4,4096,Some(capture),&mut output as *mut _ as *mut std::ffi::c_void)},ffi::OK);
    assert_eq!(output,"လက်တွေ့".as_bytes());
    assert_eq!(ffi::atomdb_close(h),ffi::OK);
}

#[test]
fn strict_policy_rejects_classical_mixed_extra_wrong_anchor_and_key_without_fallback(){
    let d=tempfile::tempdir().unwrap();let p=d.path();
    let (pq_ca,pq_key)=mk_ca(p,"pq-ca","ML-DSA-65");
    let (rsa_ca,rsa_key)=mk_ca(p,"rsa-ca","rsa:2048");
    let (rsa_leaf,rsa_leaf_key)=issue(p,"rsa-leaf","rsa:2048",&rsa_ca,&rsa_key,false);
    let (pq_leaf,pq_leaf_key)=issue(p,"pq-leaf","ML-DSA-65",&pq_ca,&pq_key,false);
    let (other_ca,_)=mk_ca(p,"wrong-pq-ca","ML-DSA-65");
    let (lower_ca,lower_key)=mk_ca(p,"lower-pq-ca","ML-DSA-44");
    let (lower_leaf,lower_leaf_key)=issue(p,"lower-pq-leaf","ML-DSA-44",&lower_ca,&lower_key,false);
    assert!(server::tls_config_strict_pq(&lower_leaf,&lower_leaf_key).is_err());
    let (classical_signed_pq,csp_key)=issue(p,"rsa-signs-pq","ML-DSA-65",&rsa_ca,&rsa_key,false);
    let (pq_signed_classical,psc_key)=issue(p,"pq-signs-rsa","rsa:2048",&pq_ca,&pq_key,false);
    let (rsa_inter,rsa_inter_key)=issue(p,"rsa-inter","rsa:2048",&pq_ca,&pq_key,true);
    let (mixed,mixed_key)=issue(p,"mixed-pq-leaf","ML-DSA-65",&rsa_inter,&rsa_inter_key,false);
    let mixed_chain=chain(p,"mixed.pem",&[&mixed,&rsa_inter]);
    let extra_chain=chain(p,"extra.pem",&[&pq_leaf,&rsa_ca]);
    let wrong_bundle=chain(p,"mixed-roots.pem",&[&pq_ca,&rsa_ca]);
    // Preserve the ML-DSA algorithm and public key, corrupt only the actual
    // certificate signature. An algorithm-tag-only verifier would miss this.
    let corrupt_der=p.join("corrupt.der");let corrupt_pem=p.join("corrupt.pem");
    openssl(&["x509","-in",pq_leaf.to_str().unwrap(),"-outform","DER","-out",corrupt_der.to_str().unwrap()]);
    let mut bytes=fs::read(&corrupt_der).unwrap();*bytes.last_mut().unwrap()^=1;fs::write(&corrupt_der,&bytes).unwrap();
    openssl(&["x509","-inform","DER","-in",corrupt_der.to_str().unwrap(),"-out",corrupt_pem.to_str().unwrap()]);

    assert!(server::tls_config_strict_pq(&rsa_leaf,&rsa_leaf_key).is_err());
    assert!(server::tls_config_strict_pq(&classical_signed_pq,&csp_key).is_err());
    assert!(server::tls_config_strict_pq(&pq_signed_classical,&psc_key).is_err());
    assert!(server::tls_config_strict_pq(&mixed_chain,&mixed_key).is_err());
    assert!(server::tls_config_strict_pq(&extra_chain,&pq_leaf_key).is_err());
    assert!(server::tls_config_strict_pq(&pq_leaf,&csp_key).is_err(), "mismatched private key");

    // Historical hybrid/classical-PKI profile remains explicitly available,
    // but the strict client rejects it, including a mixed path that a legacy
    // client can legitimately verify.
    let legacy=raw_server(p,"legacy",server::tls_config(&rsa_leaf,&rsa_leaf_key).unwrap());
    let mut ordinary=Client::connect(legacy.addr,"localhost",&rsa_ca,TIMEOUT).unwrap();
    assert_eq!(ordinary.authenticate("admin",PW).unwrap().status,server::OK);ordinary.quit().unwrap();drop(ordinary);
    assert!(Client::connect_with_pq_cert(legacy.addr,"localhost",&rsa_ca,TIMEOUT).is_err());
    assert!(Client::connect_with_pq_cert(legacy.addr,"localhost",&pq_ca,TIMEOUT).is_err());
    drop(legacy);

    let compat_mixed=raw_server(p,"mixed",server::tls_config(&mixed_chain,&mixed_key).unwrap());
    let mut ordinary=Client::connect(compat_mixed.addr,"localhost",&pq_ca,TIMEOUT).unwrap();
    assert_eq!(ordinary.authenticate("admin",PW).unwrap().status,server::OK);ordinary.quit().unwrap();drop(ordinary);
    assert!(Client::connect_with_pq_cert(compat_mixed.addr,"localhost",&pq_ca,TIMEOUT).is_err());
    drop(compat_mixed);

    let psc=raw_server(p,"psc",server::tls_config(&pq_signed_classical,&psc_key).unwrap());
    assert!(Client::connect_with_pq_cert(psc.addr,"localhost",&pq_ca,TIMEOUT).is_err());drop(psc);

    let extra=raw_server(p,"extra",server::tls_config(&extra_chain,&pq_leaf_key).unwrap());
    assert!(Client::connect_with_pq_cert(extra.addr,"localhost",&pq_ca,TIMEOUT).is_err());drop(extra);

    let corrupt=raw_server(p,"corrupt",server::tls_config_strict_pq(&corrupt_pem,&pq_leaf_key).unwrap());
    assert!(Client::connect_with_pq_cert(corrupt.addr,"localhost",&pq_ca,TIMEOUT).is_err());drop(corrupt);
    let strict=raw_server(p,"trusted",server::tls_config_strict_pq(&pq_leaf,&pq_leaf_key).unwrap());
    assert!(Client::connect_with_pq_cert(strict.addr,"localhost",&wrong_bundle,TIMEOUT).is_err());
    assert!(Client::connect_with_pq_cert(strict.addr,"localhost",&other_ca,TIMEOUT).is_err());
    assert!(Client::connect_with_pq_cert(strict.addr,"localhost",&lower_ca,TIMEOUT).is_err());
    let mut c=Client::connect_with_pq_cert(strict.addr,"localhost",&pq_ca,TIMEOUT).unwrap();
    assert_eq!(c.authenticate("admin",PW).unwrap().status,server::OK);c.quit().unwrap();
}
