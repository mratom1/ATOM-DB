#![cfg(feature="server-pq")]
use atomdb::{topology::{Topology,Partition,VerifiedTopology},pq_identity::OwnerSigningKey};
fn p(first:u64,last:u64,id:u8)->Partition{Partition{first,last,database_identity:[id;16],leaf_der_blake2b512:[id;64]}}
#[test]
fn signed_topology_canonical_exact_independent_pins(){
    let cluster=[4;32];let t=Topology::new(cluster,7,vec![p(100,u64::MAX,2),p(0,99,1)]).unwrap();
    let signer=OwnerSigningKey::generate().unwrap();let public=signer.public_key().unwrap();let signed=t.sign(&signer).unwrap();
    let digest=Topology::artifact_digest(&signed);
    let v=VerifiedTopology::verify(&signed,&public,cluster,7,digest).unwrap();
    assert_eq!(v.topology(),&t);assert_eq!(v.digest(),digest);assert!(v.topology().assignment([1;16]).unwrap().owns(99));assert!(!v.topology().assignment([1;16]).unwrap().owns(100));
    assert!(VerifiedTopology::verify(&signed,&public,cluster,8,digest).is_err());
    assert!(VerifiedTopology::verify(&signed,&public,[3;32],7,digest).is_err());
    assert!(VerifiedTopology::verify(&signed,&public,cluster,7,[0;64]).is_err());
    let wrong=OwnerSigningKey::generate().unwrap().public_key().unwrap();
    assert!(VerifiedTopology::verify(&signed,&wrong,cluster,7,digest).is_err());
    let mut bad=signed.clone();let last=bad.len()-1;bad[last]^=1;
    assert!(VerifiedTopology::verify(&bad,&public,cluster,7,Topology::artifact_digest(&bad)).is_err());
    let mut bad=signed.clone();bad.swap(52,53);
    // Even if a malicious caller supplies the altered exact hash, signature
    // must fail (or malformed canonical topology must be rejected).
    if bad!=signed{assert!(VerifiedTopology::verify(&bad,&public,cluster,7,Topology::artifact_digest(&bad)).is_err());}
    let same_epoch_fork=Topology::new(cluster,7,vec![p(0,50,1),p(51,u64::MAX,2)]).unwrap().sign(&signer).unwrap();
    assert!(VerifiedTopology::verify(&same_epoch_fork,&public,cluster,7,digest).is_err());
    for bad in [vec![],vec![p(1,u64::MAX,1)],vec![p(0,98,1),p(100,u64::MAX,2)],vec![p(0,100,1),p(100,u64::MAX,2)],vec![p(0,99,1),p(100,u64::MAX,1)],vec![p(0,u64::MAX-1,1)]]{
        assert!(Topology::new(cluster,7,bad).is_err());
    }
    assert!(Topology::new([0;32],7,vec![p(0,u64::MAX,1)]).is_err());
    assert!(Topology::new(cluster,0,vec![p(0,u64::MAX,1)]).is_err());
    assert!(Topology::new(cluster,7,vec![p(0,u64::MAX,0)]).is_err());
    let mut duplicate=p(100,u64::MAX,2);duplicate.leaf_der_blake2b512=[1;64];
    assert!(Topology::new(cluster,7,vec![p(0,99,1),duplicate]).is_err());
}

#[cfg(unix)]
mod unix{
use super::*;
use atomdb::{Db,topology::{enroll,inspect_associated},server::{self,Options,Role,Server,Users},distributed::{ShardSpec,ShardMap,ShardCredentials,Router,DistributedError}};
use blake2::{Blake2b512,Digest};
use std::{fs,io::BufReader,path::{Path,PathBuf},process::Command,sync::{Arc,atomic::{AtomicBool,Ordering}},thread,time::Duration};
const PW:&[u8]=b"disposable encrypted source secret";
const ACCOUNT:&[u8]=b"disposable writer account secret";
const CLUSTER:[u8;32]=[9;32];
fn openssl(args:&[&str]){let r=Command::new("openssl").args(args).output().unwrap();assert!(r.status.success(),"{}",String::from_utf8_lossy(&r.stderr));}
fn ca(d:&Path)->(PathBuf,PathBuf){
    let cert=d.join("root.pem");let key=d.join("root.key");
    openssl(&["req","-x509","-newkey","ML-DSA-65","-nodes","-days","2","-subj","/CN=ATOMDB topology QA","-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign,cRLSign","-keyout",key.to_str().unwrap(),"-out",cert.to_str().unwrap()]);(cert,key)
}
fn leaf(d:&Path,name:&str,ca:&Path,ca_key:&Path)->(PathBuf,PathBuf,[u8;64]){
    let cert=d.join(format!("{name}.pem"));let key=d.join(format!("{name}.key"));let csr=d.join(format!("{name}.csr"));let ext=d.join(format!("{name}.ext"));
    openssl(&["req","-new","-newkey","ML-DSA-65","-nodes","-subj",&format!("/CN={name}"),"-keyout",key.to_str().unwrap(),"-out",csr.to_str().unwrap()]);
    fs::write(&ext,format!("subjectAltName=DNS:{name}\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\n")).unwrap();
    openssl(&["x509","-req","-in",csr.to_str().unwrap(),"-CA",ca.to_str().unwrap(),"-CAkey",ca_key.to_str().unwrap(),"-CAcreateserial","-days","2","-extfile",ext.to_str().unwrap(),"-out",cert.to_str().unwrap()]);
    let mut pem=BufReader::new(fs::File::open(&cert).unwrap());let der=rustls_pemfile::certs(&mut pem).next().unwrap().unwrap();let pin=Blake2b512::digest(der.as_ref()).into();(cert,key,pin)
}
fn db(d:&Path,name:&str,initial:Option<u64>)->(PathBuf,[u8;16]){
    let path=d.join(format!("{name}.atomdb"));let mut db=Db::create_encrypted(&path,4096,PW,None).unwrap();
    if let Some(id)=initial{db.put(id,b"seed").unwrap();}
    (path,db.capture_rollback_anchor().unwrap().identity())
}
fn signer(t:&Topology)->VerifiedTopology{
    let key=OwnerSigningKey::generate().unwrap();let public=key.public_key().unwrap();let bytes=t.sign(&key).unwrap();VerifiedTopology::verify(&bytes,&public,t.cluster(),t.epoch(),Topology::artifact_digest(&bytes)).unwrap()
}
fn users(id:[u8;16],key:&OwnerSigningKey)->Users{
    let mut u=Users::new().unwrap();u.pin_database_identity(id).unwrap();u.add("writer",Role::Writer,ACCOUNT).unwrap();u.require_signing_key("writer",&key.public_key().unwrap()).unwrap();u
}
fn opts()->Options{let mut o=Options::default();o.require_owner_keys=true;o.attempts_per_window=64;o.io_timeout=Duration::from_secs(30);o}
fn start(s:Server)->(std::net::SocketAddr,Arc<AtomicBool>,thread::JoinHandle<atomdb::Result<()>>){
    let addr=s.local_addr().unwrap();let stop=Arc::new(AtomicBool::new(false));let go=stop.clone();let t=thread::spawn(move||s.serve(go));(addr,stop,t)
}
fn client(addr:std::net::SocketAddr,name:&str,ca:&Path,id:[u8;16],key:&OwnerSigningKey)->server::Client{
    let mut c=server::Client::connect_with_pq_cert(addr,name,ca,Duration::from_secs(30)).unwrap();
    assert_eq!(c.authenticate_with_key("writer",ACCOUNT,id,key).unwrap().status,server::OK);c
}
fn marker(path:&Path)->PathBuf{let mut s=fs::canonicalize(path).unwrap().into_os_string();s.push(".wal.shard-association");s.into()}
#[test]
fn durable_enrollment_refuses_outside_rows_wrong_source_and_tamper(){
    let d=tempfile::tempdir().unwrap();let (a,aid)=db(d.path(),"a",Some(101));let (b,bid)=db(d.path(),"b",Some(100));let t=Topology::new(CLUSTER,1,vec![Partition{first:0,last:99,database_identity:aid,leaf_der_blake2b512:[1;64]},Partition{first:100,last:u64::MAX,database_identity:bid,leaf_der_blake2b512:[2;64]}]).unwrap();let v=signer(&t);
    assert!(enroll(&a,PW,None,&v).is_err());assert!(!marker(&a).exists());
    let before=fs::read(&b).unwrap();let binfo=enroll(&b,PW,None,&v).unwrap();assert_eq!(binfo.partition.first,100);
    assert_eq!(fs::read(&b).unwrap(),before);assert!(Db::open_encrypted(&b,PW,None).is_err());assert!(Db::open(&b).is_err());assert!(enroll(&b,PW,None,&v).is_err());
    assert_eq!(inspect_associated(&b,PW,None,&v).unwrap(),binfo);
    assert!(inspect_associated(&b,b"wrong",None,&v).is_err());
    let fork=Topology::new(CLUSTER,1,vec![Partition{first:0,last:100,database_identity:aid,leaf_der_blake2b512:[1;64]},Partition{first:101,last:u64::MAX,database_identity:bid,leaf_der_blake2b512:[2;64]}]).unwrap();
    assert!(inspect_associated(&b,PW,None,&signer(&fork)).is_err());
    let m=marker(&b);let original=fs::read(&m).unwrap();let mut bad=original.clone();let n=bad.len()-1;bad[n]^=1;fs::write(&m,&bad).unwrap();
    assert!(inspect_associated(&b,PW,None,&v).is_err());assert!(Db::open_encrypted(&b,PW,None).is_err());
    fs::write(&m,&original).unwrap();assert_eq!(inspect_associated(&b,PW,None,&v).unwrap(),binfo);assert_eq!(fs::read(&b).unwrap(),before);
    // Another actual native identity cannot adopt the signed mapping.
    let (other,_)=db(d.path(),"other",None);assert!(enroll(&other,PW,None,&v).is_err());assert!(!marker(&other).exists());
    let mut new=Db::open_encrypted(&a,PW,None).unwrap();new.delete(101).unwrap();drop(new);enroll(&a,PW,None,&v).unwrap();
    fs::write(marker(&a),&original).unwrap();assert!(inspect_associated(&a,PW,None,&v).is_err());
}
#[test]
fn direct_clients_cannot_bypass_signed_partition_router_and_restart(){
    let d=tempfile::tempdir().unwrap();let (ca,ca_key)=ca(d.path());let (cert_a,key_a,pin_a)=leaf(d.path(),"a.local",&ca,&ca_key);let (cert_b,key_b,pin_b)=leaf(d.path(),"b.local",&ca,&ca_key);
    let (a,aid)=db(d.path(),"a",Some(99));let (b,bid)=db(d.path(),"b",Some(100));
    let v=signer(&Topology::new(CLUSTER,9,vec![Partition{first:0,last:99,database_identity:aid,leaf_der_blake2b512:pin_a},Partition{first:100,last:u64::MAX,database_identity:bid,leaf_der_blake2b512:pin_b}]).unwrap());
    enroll(&a,PW,None,&v).unwrap();enroll(&b,PW,None,&v).unwrap();
    let account_a=d.path().join("account-a.der");let account_b=d.path().join("account-b.der");
    for file in [&account_a,&account_b]{openssl(&["genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",file.to_str().unwrap()]);}
    let der_a=fs::read(&account_a).unwrap();let der_b=fs::read(&account_b).unwrap();
    let owner_a=OwnerSigningKey::from_pkcs8(&der_a).unwrap();let owner_b=OwnerSigningKey::from_pkcs8(&der_b).unwrap();
    let bad_cert=Server::bind_partition("127.0.0.1:0".parse().unwrap(),&a,PW,None,&v,users(aid,&owner_a),&cert_b,&key_b,d.path().join("wrong-leaf.audit"),opts());
    assert!(bad_cert.is_err());assert!(!d.path().join("wrong-leaf.audit").exists());
    let bad_users=Server::bind_partition("127.0.0.1:0".parse().unwrap(),&a,PW,None,&v,users(bid,&owner_b),&cert_a,&key_a,d.path().join("wrong-users.audit"),opts());
    assert!(bad_users.is_err());
    let (addr_a,stop_a,t_a)=start(Server::bind_partition("127.0.0.1:0".parse().unwrap(),&a,PW,None,&v,users(aid,&owner_a),&cert_a,&key_a,d.path().join("a.audit"),opts()).unwrap());
    let (addr_b,stop_b,t_b)=start(Server::bind_partition("127.0.0.1:0".parse().unwrap(),&b,PW,None,&v,users(bid,&owner_b),&cert_b,&key_b,d.path().join("b.audit"),opts()).unwrap());
    let mut direct_a=client(addr_a,"a.local",&ca,aid,&owner_a);
    let mut direct_b=client(addr_b,"b.local",&ca,bid,&owner_b);
    let ba=direct_a.topology_binding().unwrap();let bb=direct_b.topology_binding().unwrap();assert_eq!(ba.status,server::OK);assert_eq!(bb.status,server::OK);assert_ne!(ba.data,bb.data);
    for (c,id) in [(&mut direct_a,100),(&mut direct_b,99)]{
        assert_eq!(c.get(id).unwrap().status,server::DENIED);assert_eq!(c.put(id,b"out of range").unwrap().status,server::DENIED);assert_eq!(c.delete(id).unwrap().status,server::DENIED);
    }
    assert_eq!(direct_a.put(0,"မြန်မာ".as_bytes()).unwrap().status,server::OK);
    assert_eq!(direct_b.put(u64::MAX,b"end").unwrap().status,server::OK);
    assert_eq!(direct_a.get(99).unwrap().data,b"seed");assert_eq!(direct_b.get(100).unwrap().data,b"seed");
    assert_eq!(direct_a.get(0).unwrap().data,"မြန်မာ".as_bytes());assert_eq!(direct_b.get(u64::MAX).unwrap().data,b"end");
    direct_a.quit().unwrap();direct_b.quit().unwrap();drop(direct_a);drop(direct_b);
    let sa=ShardSpec{first:0,last:99,database_id:aid,address:addr_a,tls_hostname:"a.local".into(),trusted_ca:ca.clone(),leaf_der_blake2b512:pin_a};
    let sb=ShardSpec{first:100,last:u64::MAX,database_id:bid,address:addr_b,tls_hostname:"b.local".into(),trusted_ca:ca.clone(),leaf_der_blake2b512:pin_b};
    let mut bad_a=sa.clone();bad_a.last=100;let mut bad_b=sb.clone();bad_b.first=101;
    assert!(v.validate_route_map(&ShardMap::new(vec![bad_a,bad_b],1).unwrap()).is_err());
    let map=ShardMap::new(vec![sa,sb],1).unwrap();v.validate_route_map(&map).unwrap();
    // Real credentials are separately owned; signers from test PKCS#8.
    assert!(matches!(Router::new_with_topology(map.clone(),&v,vec![],2,Duration::from_secs(3)),Err(DistributedError::InvalidRequest(_))));
    let credentials=vec![
        ShardCredentials::new(aid,"writer",ACCOUNT.to_vec(),OwnerSigningKey::from_pkcs8(&der_a).unwrap()).unwrap(),
        ShardCredentials::new(bid,"writer",ACCOUNT.to_vec(),OwnerSigningKey::from_pkcs8(&der_b).unwrap()).unwrap(),
    ];
    let mut router=Router::new_with_topology(map,&v,credentials,2,Duration::from_secs(30)).unwrap();
    router.put(98,b"a route").unwrap();router.put(101,b"b route").unwrap();
    assert_eq!(router.get(98).unwrap().unwrap(),b"a route");
    assert_eq!(router.get(101).unwrap().unwrap(),b"b route");
    assert!(router.delete(98).unwrap());assert!(router.get(98).unwrap().is_none());drop(router);
    stop_a.store(true,Ordering::Release);stop_b.store(true,Ordering::Release);t_a.join().unwrap().unwrap();t_b.join().unwrap().unwrap();
    assert!(Db::open_encrypted(&a,PW,None).is_err());assert!(Db::open_encrypted(&b,PW,None).is_err());
    let audit=fs::read_to_string(d.path().join("a.audit")).unwrap();
    assert_eq!(audit.lines().filter(|l|l.ends_with("\tpartition_denied")).count(),3);
    // No ordinary server startup, even after reboot/reopen, until original
    // exact manifest is verified through dedicated open.
    let (addr,stop,t)=start(Server::bind_partition("127.0.0.1:0".parse().unwrap(),&b,PW,None,&v,users(bid,&owner_b),&cert_b,&key_b,d.path().join("restart.audit"),opts()).unwrap());
    let mut c=client(addr,"b.local",&ca,bid,&owner_b);assert_eq!(c.get(u64::MAX).unwrap().data,b"end");assert_eq!(c.get(99).unwrap().status,server::DENIED);c.quit().unwrap();drop(c);stop.store(true,Ordering::Release);t.join().unwrap().unwrap();
}
#[test]
fn strict_router_rejects_correct_identity_and_leaf_without_enrollment(){
    let d=tempfile::tempdir().unwrap();let (ca,ca_key)=ca(d.path());let (cert,key,pin)=leaf(d.path(),"standalone.local",&ca,&ca_key);
    let (path,id)=db(d.path(),"standalone",Some(42));
    let v=signer(&Topology::new(CLUSTER,1,vec![Partition{first:0,last:u64::MAX,database_identity:id,leaf_der_blake2b512:pin}]).unwrap());
    let account=d.path().join("account.der");openssl(&["genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",account.to_str().unwrap()]);
    let der=fs::read(account).unwrap();let owner=OwnerSigningKey::from_pkcs8(&der).unwrap();
    let native=Db::open_encrypted(&path,PW,None).unwrap();
    let shared=atomdb::snapshot::SharedDb::new(native).unwrap();
    let tls=server::tls_config_strict_pq(&cert,&key).unwrap();
    let (addr,stop,t)=start(Server::bind("127.0.0.1:0".parse().unwrap(),shared,users(id,&owner),tls,d.path().join("standalone.audit"),opts()).unwrap());
    let spec=ShardSpec{first:0,last:u64::MAX,database_id:id,address:addr,tls_hostname:"standalone.local".into(),trusted_ca:ca,leaf_der_blake2b512:pin};
    let creds=vec![ShardCredentials::new(id,"writer",ACCOUNT.to_vec(),OwnerSigningKey::from_pkcs8(&der).unwrap()).unwrap()];
    let mut router=Router::new_with_topology(ShardMap::new(vec![spec],1).unwrap(),&v,creds,1,Duration::from_secs(30)).unwrap();
    assert!(matches!(router.put(42,b"should not execute"),Err(DistributedError::TopologyBindingMismatch{..})));
    drop(router);stop.store(true,Ordering::Release);t.join().unwrap().unwrap();
    let mut native=Db::open_encrypted(&path,PW,None).unwrap();assert_eq!(native.get(42).unwrap().unwrap(),b"seed");
}

}
