#![cfg(feature="server")]
use atomdb::distributed::{DistributedError as D,ShardMap,ShardSpec,MAX_SHARDS};
use std::path::PathBuf;

fn spec(first:u64,last:u64,identity:u8,port:u16)->ShardSpec{
    ShardSpec{first,last,database_id:[identity;16],address:std::net::SocketAddr::from(([127,0,0,1],port)),
        tls_hostname:format!("shard-{identity}.local"),trusted_ca:PathBuf::from("trusted-ca.pem"),leaf_der_blake2b512:[identity;64]}
}

#[test]
fn complete_unsigned_domain_sorted_lookup_and_transaction_scope(){
    let map=ShardMap::new(vec![spec(100,u64::MAX-1,2,7041),spec(0,99,1,7040),spec(u64::MAX,u64::MAX,3,7042)],1).unwrap();
    for (key,id) in [(0,1),(99,1),(100,2),(u64::MAX-1,2),(u64::MAX,3)]{
        assert_eq!(map.route(key).database_id,[id;16]);
    }
    assert_eq!(map.shards().len(),3);
    assert_eq!(map.intersecting(99,100).unwrap().len(),2);
    assert_eq!(map.intersecting(u64::MAX,u64::MAX).unwrap().len(),1);
    assert!(matches!(map.intersecting(1,0),Err(D::InvalidRequest(_))));
    assert_eq!(map.single_partition_scope(&[101,102,u64::MAX-1]).unwrap().database_id,[2;16]);
    assert_eq!(map.single_partition_scope(&[99,100]),Err(D::CrossShardTransactionUnsupported));
    assert!(matches!(map.single_partition_scope(&[]),Err(D::InvalidRequest(_))));
    // Single-shard topology also has correct u64::MAX boundary.
    let single=ShardMap::new(vec![spec(0,u64::MAX,1,7040)],1).unwrap();
    assert_eq!(single.route(u64::MAX).first,0);
}

#[test]
fn malformed_map_rejects_gaps_overlap_duplicate_identity_endpoint_and_replication(){
    let bad=vec![
        vec![],
        vec![spec(1,u64::MAX,1,7040)],
        vec![spec(0,u64::MAX-1,1,7040)],
        vec![spec(0,9,1,7040),spec(11,u64::MAX,2,7041)],
        vec![spec(0,10,1,7040),spec(10,u64::MAX,2,7041)],
        vec![spec(0,u64::MAX,1,7040),spec(9,1,2,7041)],
        vec![spec(0,10,1,7040),spec(11,u64::MAX,1,7041)],
        vec![spec(0,10,1,7040),spec(11,u64::MAX,2,7040)],
        vec![spec(0,u64::MAX,0,7040)],
        vec![spec(0,u64::MAX,1,0)],
        vec![spec(0,u64::MAX,1,7040);MAX_SHARDS+1],
    ];
    for map in bad{assert!(matches!(ShardMap::new(map,1),Err(D::InvalidMap(_))));}
    let mut s=spec(0,u64::MAX,1,7040);s.address="0.0.0.0:7040".parse().unwrap();
    assert!(matches!(ShardMap::new(vec![s],1),Err(D::InvalidMap(_))));
    let mut s=spec(0,u64::MAX,1,7040);s.tls_hostname="bad hostname".into();
    assert!(matches!(ShardMap::new(vec![s],1),Err(D::InvalidMap(_))));
    let mut s=spec(0,u64::MAX,1,7040);s.trusted_ca=PathBuf::new();
    assert!(matches!(ShardMap::new(vec![s],1),Err(D::InvalidMap(_))));
    let mut s=spec(0,u64::MAX,1,7040);s.leaf_der_blake2b512=[0;64];
    assert!(matches!(ShardMap::new(vec![s],1),Err(D::InvalidMap(_))));
    let mut s=spec(11,u64::MAX,2,7041);s.leaf_der_blake2b512=[1;64];
    assert!(matches!(ShardMap::new(vec![spec(0,10,1,7040),s],1),Err(D::InvalidMap(_))));
    let mut alias=spec(11,u64::MAX,2,7040);alias.address="[::ffff:127.0.0.1]:7040".parse().unwrap();
    assert!(matches!(ShardMap::new(vec![spec(0,10,1,7040),alias],1),Err(D::InvalidMap(_))));
    assert!(matches!(ShardMap::new(vec![spec(0,u64::MAX,1,7040)],2),Err(D::UnsupportedReplication)));
    assert!(matches!(ShardMap::new(vec![spec(0,u64::MAX,1,7040)],0),Err(D::UnsupportedReplication)));
}

#[cfg(all(feature="server-pq",unix))]
mod real_nodes{
    use super::*;
    use atomdb::{Db,distributed::{Router,ShardCredentials,Health},pq_identity::OwnerSigningKey,
        server::{self,Options,Role,Server,Users},snapshot::SharedDb};
    use std::{fs,path::{Path,PathBuf},process::Command,sync::{Arc,atomic::{AtomicBool,Ordering}},
        thread,time::Duration,net::SocketAddr};
    const TIMEOUT:Duration=Duration::from_secs(8);
    const DB_PASSWORD:&[u8]=b"isolated shard QA storage password";

    fn openssl(args:&[&str]){
        let o=Command::new("openssl").args(args).output().unwrap();
        assert!(o.status.success(),"openssl fixture setup: {}",String::from_utf8_lossy(&o.stderr));
    }
    fn ca(d:&Path)->(PathBuf,PathBuf){
        let cert=d.join("ca.pem");let key=d.join("ca.key");
        openssl(&["req","-x509","-newkey","ML-DSA-65","-nodes","-days","2","-subj","/CN=ATOMDB Shard QA",
            "-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign,cRLSign",
            "-keyout",key.to_str().unwrap(),"-out",cert.to_str().unwrap()]);
        (cert,key)
    }
    fn leaf(d:&Path,hostname:&str,ca:&Path,ca_key:&Path)->(PathBuf,PathBuf){
        let cert=d.join(format!("{hostname}.pem"));let key=d.join(format!("{hostname}.key"));
        let csr=d.join(format!("{hostname}.csr"));let ext=d.join(format!("{hostname}.ext"));
        openssl(&["req","-new","-newkey","ML-DSA-65","-nodes","-subj",&format!("/CN={hostname}"),
            "-keyout",key.to_str().unwrap(),"-out",csr.to_str().unwrap()]);
        fs::write(&ext,format!("subjectAltName=DNS:{hostname}\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\n")).unwrap();
        openssl(&["x509","-req","-in",csr.to_str().unwrap(),"-CA",ca.to_str().unwrap(),"-CAkey",ca_key.to_str().unwrap(),
            "-CAcreateserial","-days","2","-extfile",ext.to_str().unwrap(),"-out",cert.to_str().unwrap()]);
        (cert,key)
    }
    fn account_key(d:&Path,name:&str)->Vec<u8>{
        let der=d.join(format!("{name}.der"));
        openssl(&["genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",der.to_str().unwrap()]);
        fs::read(der).unwrap()
    }
    struct Node{
        path:PathBuf,hostname:String,ca:PathBuf,address:SocketAddr,id:[u8;16],leaf_pin:[u8;64],audit:PathBuf,db:Option<SharedDb>,
        writer_key:Vec<u8>,reader_key:Option<Vec<u8>>,stop:Arc<AtomicBool>,thread:Option<thread::JoinHandle<atomdb::Result<()>>>,
    }
    impl Node{
        fn start(d:&Path,name:&str,ca:&Path,ca_key:&Path,reader:bool)->Self{
            let hostname=format!("{name}.local");
            let (cert,key)=leaf(d,&hostname,ca,ca_key);
            use blake2::{Blake2b512,Digest};
            let mut pem=std::io::BufReader::new(fs::File::open(&cert).unwrap());
            let der=rustls_pemfile::certs(&mut pem).next().unwrap().unwrap();
            let leaf_pin=Blake2b512::digest(der.as_ref()).into();
            let path=d.join(format!("{name}.atomdb"));
            let mut native=Db::create_encrypted(&path,4096,DB_PASSWORD,None).unwrap();
            let id=native.capture_rollback_anchor().unwrap().identity();
            let db=SharedDb::new(native).unwrap();
            let mut users=Users::new().unwrap();users.pin_database_identity(id).unwrap();
            let writer_key=account_key(d,&format!("{name}-writer"));
            let writer=OwnerSigningKey::from_pkcs8(&writer_key).unwrap();
            users.add("writer",Role::Writer,&Self::password(name,"writer")).unwrap();
            users.require_signing_key("writer",&writer.public_key().unwrap()).unwrap();
            let reader_key=if reader{
                let k=account_key(d,&format!("{name}-reader"));let owner=OwnerSigningKey::from_pkcs8(&k).unwrap();
                users.add("reader",Role::ReadOnly,&Self::password(name,"reader")).unwrap();
                users.require_signing_key("reader",&owner.public_key().unwrap()).unwrap();Some(k)
            }else{None};
            let mut options=Options::default();
            options.require_owner_keys=true;
            options.attempts_per_window=500;
            options.io_timeout=Duration::from_secs(3);
            let tls=server::tls_config_strict_pq(&cert,&key).unwrap();
            let audit=d.join(format!("{name}.audit"));
            let server=Server::bind("127.0.0.1:0".parse().unwrap(),db.clone(),users,tls,&audit,options).unwrap();
            let address=server.local_addr().unwrap();
            let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();
            let thread=thread::spawn(move||server.serve(flag));
            Self{path,hostname,ca:ca.into(),address,id,leaf_pin,audit,db:Some(db),writer_key,reader_key,stop,thread:Some(thread)}
        }
        fn password(name:&str,user:&str)->Vec<u8>{format!("isolated QA {name} {user} password").into_bytes()}
        fn cred(&self,user:&str)->ShardCredentials{
            let name=self.hostname.strip_suffix(".local").unwrap();
            let key=if user=="reader"{self.reader_key.as_ref().unwrap()}else{&self.writer_key};
            ShardCredentials::new(self.id,user,Self::password(name,user),OwnerSigningKey::from_pkcs8(key).unwrap()).unwrap()
        }
        fn spec(&self,first:u64,last:u64)->ShardSpec{
            ShardSpec{first,last,address:self.address,database_id:self.id,tls_hostname:self.hostname.clone(),trusted_ca:self.ca.clone(),leaf_der_blake2b512:self.leaf_pin}
        }
        fn local(&self)->&SharedDb{self.db.as_ref().unwrap()}
        fn shutdown(&mut self){
            self.stop.store(true,Ordering::Release);
            if let Some(t)=self.thread.take(){t.join().unwrap().unwrap();}
        }
        fn reopen(&mut self)->Db{
            self.shutdown();drop(self.db.take());
            Db::open_encrypted(&self.path,DB_PASSWORD,None).unwrap()
        }
    }
    impl Drop for Node{fn drop(&mut self){self.shutdown();}}

    #[test]
    fn three_native_tls_nodes_exact_routing_bounded_cache_and_reopened_data(){
        let dir=tempfile::tempdir().unwrap();let p=dir.path();let (root,key)=ca(p);
        let mut a=Node::start(p,"shard-a",&root,&key,false);
        let mut b=Node::start(p,"shard-b",&root,&key,false);
        let mut c=Node::start(p,"shard-c",&root,&key,false);
        assert_ne!(a.id,b.id);assert_ne!(b.id,c.id);assert_ne!(a.id,c.id);
        let map=ShardMap::new(vec![b.spec(10,u64::MAX-1),c.spec(u64::MAX,u64::MAX),a.spec(0,9)],1).unwrap();
        assert_eq!(map.single_partition_scope(&[9,10]),Err(D::CrossShardTransactionUnsupported));
        let mut router=Router::new(map,vec![c.cred("writer"),a.cred("writer"),b.cred("writer")],1,TIMEOUT).unwrap();
        assert_eq!(router.cached_connections(),0,"construction must not open network");
        router.put(0,b"").unwrap();router.put(9,"မြန်မာ".as_bytes()).unwrap();
        assert_eq!(router.cached_connections(),1);
        router.put(10,b"B boundary").unwrap();router.put(u64::MAX-1,b"B maximum-1").unwrap();
        assert_eq!(router.cached_connections(),1);
        router.put(u64::MAX,b"C maximum").unwrap();
        assert_eq!(router.cached_connections(),1);
        assert_eq!(router.get(u64::MAX).unwrap(),Some(b"C maximum".to_vec()));
        assert_eq!(router.get(10).unwrap(),Some(b"B boundary".to_vec()));
        assert_eq!(router.get(0).unwrap(),Some(Vec::new()));
        assert_eq!(router.get(9).unwrap(),Some("မြန်မာ".as_bytes().to_vec()));
        assert_eq!(router.get(8).unwrap(),None);
        assert_eq!(router.cached_connections(),1);
        // Each original native storage instance sees only its actual routed keys.
        for (node,expected,absent) in [
            (&a,vec![0,9],vec![10,u64::MAX-1,u64::MAX]),
            (&b,vec![10,u64::MAX-1],vec![0,9,u64::MAX]),
            (&c,vec![u64::MAX],vec![0,9,10,u64::MAX-1]),
        ]{
            for k in expected.iter().copied(){assert!(node.local().get(k).unwrap().is_some());}
            for k in absent{assert!(node.local().get(k).unwrap().is_none());}
            assert_eq!(node.local().check().unwrap(),expected.len() as u64);
        }
        assert!(router.delete(10).unwrap());assert!(!router.delete(10).unwrap());
        router.put(u64::MAX-1,b"updated B").unwrap();
        assert_eq!(router.cached_connections(),1);
        drop(router);
        let mut a=a.reopen();let mut b=b.reopen();let mut c=c.reopen();
        assert_eq!(a.check().unwrap(),2);
        assert_eq!(a.get(0).unwrap(),Some(vec![]));
        assert_eq!(a.get(9).unwrap(),Some("မြန်မာ".as_bytes().to_vec()));
        assert_eq!(b.check().unwrap(),1);assert_eq!(b.get(10).unwrap(),None);
        assert_eq!(b.get(u64::MAX-1).unwrap(),Some(b"updated B".to_vec()));
        assert_eq!(c.check().unwrap(),1);assert_eq!(c.get(u64::MAX).unwrap(),Some(b"C maximum".to_vec()));
    }

    #[test]
    fn strict_identity_auth_acl_and_unavailable_shard_never_fall_back(){
        let dir=tempfile::tempdir().unwrap();let p=dir.path();let(root,key)=ca(p);
        let mut a=Node::start(p,"left",&root,&key,true);
        let mut b=Node::start(p,"right",&root,&key,false);
        let map=ShardMap::new(vec![a.spec(0,9),b.spec(10,u64::MAX)],1).unwrap();
        assert!(Router::new(map.clone(),vec![a.cred("writer")],2,TIMEOUT).is_err());
        assert!(Router::new(map.clone(),vec![a.cred("writer"),a.cred("writer")],2,TIMEOUT).is_err());
        assert!(Router::new(map.clone(),vec![a.cred("writer"),b.cred("writer")],0,TIMEOUT).is_err());
        let mut r=Router::new(map,vec![a.cred("writer"),b.cred("writer")],2,TIMEOUT).unwrap();
        r.put(1,b"left safe").unwrap();r.put(10,b"right safe").unwrap();
        assert_eq!(r.cached_connections(),2);
        assert_eq!(r.probe(a.id).unwrap(),Health::BoundaryAbsent);
        assert_eq!(r.probe(b.id).unwrap(),Health::BoundaryPresent);
        assert!(matches!(r.probe([0;16]),Err(D::InvalidRequest(_))));
        // Stop the exact target while its authenticated socket was cached.
        // A failed mutation cannot prove no commit, so expose uncertainty.
        b.shutdown();
        assert_eq!(r.put(10,b"must not reroute"),Err(D::MutationOutcomeUnknown{shard:b.id}));
        assert_eq!(r.get(10),Err(D::ConnectionUnverified{shard:b.id}));
        assert_eq!(r.probe(b.id),Err(D::ConnectionUnverified{shard:b.id}));
        assert_eq!(r.delete(10),Err(D::ConnectionUnverified{shard:b.id}));
        r.disconnect(a.id).unwrap(); // explicit new operation/connection
        assert_eq!(r.get(1).unwrap(),Some(b"left safe".to_vec()));
        assert!(a.local().get(10).unwrap().is_none());
        assert_eq!(b.local().get(10).unwrap(),Some(b"right safe".to_vec()));
        drop(r);

        // Correct CA and hostname but wrong independently supplied leaf pin.
        // Fail before ever sending AUTH credentials, including on a real
        // server that shares a CA with the other node.
        let before=fs::read_to_string(&a.audit).unwrap();
        let mut wrong=a.spec(0,u64::MAX);wrong.leaf_der_blake2b512=b.leaf_pin;
        let mut pinned_wrong=Router::new(ShardMap::new(vec![wrong],1).unwrap(),vec![a.cred("writer")],1,TIMEOUT).unwrap();
        assert_eq!(pinned_wrong.get(1),Err(D::CertificatePinMismatch{shard:a.id}));
        assert_eq!(pinned_wrong.cached_connections(),0);
        drop(pinned_wrong);
        // Give the server's pre-authentication connection handler time to
        // consume the TLS close alert. This must not produce a user auth
        // or key-proof audit record.
        thread::sleep(Duration::from_millis(100));
        let after=fs::read_to_string(&a.audit).unwrap();
        let additional=after.strip_prefix(&before).unwrap();
        assert!(!additional.contains("\tauth\t")&&!additional.contains("\tkey_auth\t"),"{additional}");

        // The address/hostname/CA and leaf pin are correct for A, but the independently
        // pinned database identity is B. AUTH3 challenge mismatch fails closed.
        let mut wrong=a.spec(0,u64::MAX);wrong.database_id=b.id;
        // Valid A credentials, but an incorrect operator-supplied database ID;
        // password reaches the independently pinned A endpoint and verifies,
        // then the actual A-ID challenge must stop login before key proof.
        let wrong_id_cred=ShardCredentials::new(b.id,"writer",Node::password("left","writer"),
            OwnerSigningKey::from_pkcs8(&a.writer_key).unwrap()).unwrap();
        let before=fs::read_to_string(&a.audit).unwrap();
        let mut mis=Router::new(ShardMap::new(vec![wrong],1).unwrap(),vec![wrong_id_cred],1,TIMEOUT).unwrap();
        assert_eq!(mis.put(10,b"wrong db"),Err(D::AuthenticationUnverified{shard:b.id}));
        assert_eq!(mis.cached_connections(),0);
        drop(mis);
        thread::sleep(Duration::from_millis(100));
        let after=fs::read_to_string(&a.audit).unwrap();
        let additional=after.strip_prefix(&before).unwrap();
        assert!(additional.contains("\tkey_auth\tchallenge")&&!additional.contains("\twriter\tauth\tok"),"{additional}");
        // A correct CA/name/leaf/database ID does not compensate for a wrong
        // account signing key. Real server rejects proof.
        let wrong_key=ShardCredentials::new(a.id,"writer",Node::password("left","writer"),
            OwnerSigningKey::from_pkcs8(&b.writer_key).unwrap()).unwrap();
        let mut bad_key=Router::new(ShardMap::new(vec![a.spec(0,u64::MAX)],1).unwrap(),vec![wrong_key],1,TIMEOUT).unwrap();
        assert_eq!(bad_key.get(1),Err(D::AuthenticationUnverified{shard:a.id}));
        drop(bad_key);
        let mut wrong=a.spec(0,u64::MAX);wrong.tls_hostname="wrong.local".into();
        let mut wrong_host=Router::new(ShardMap::new(vec![wrong],1).unwrap(),vec![a.cred("writer")],1,TIMEOUT).unwrap();
        assert_eq!(wrong_host.get(1),Err(D::ConnectionUnverified{shard:a.id}));
        drop(wrong_host);
        let wrong=ShardCredentials::new(a.id,"writer",b"wrong-long-password".to_vec(),OwnerSigningKey::from_pkcs8(&a.writer_key).unwrap()).unwrap();
        let mut wrong_pw=Router::new(ShardMap::new(vec![a.spec(0,u64::MAX)],1).unwrap(),vec![wrong],1,TIMEOUT).unwrap();
        assert_eq!(wrong_pw.probe(a.id),Err(D::AuthenticationUnverified{shard:a.id}));
        drop(wrong_pw);

        // The router cannot elevate a user's read-only native ACL.
        let mut read=Router::new(ShardMap::new(vec![a.spec(0,u64::MAX)],1).unwrap(),vec![a.cred("reader")],1,TIMEOUT).unwrap();
        assert_eq!(read.get(1).unwrap(),Some(b"left safe".to_vec()));
        // No administrator CHECK permission is required for this read-only probe.
        assert_eq!(read.probe(a.id).unwrap(),Health::BoundaryAbsent);
        assert_eq!(read.put(1,b"cannot write"),Err(D::Rejected{shard:a.id,status:server::DENIED}));
        assert_eq!(read.delete(1),Err(D::Rejected{shard:a.id,status:server::DENIED}));
        assert_eq!(read.get(1).unwrap(),Some(b"left safe".to_vec()));
        drop(read);
        let mut left=a.reopen();let mut right=b.reopen();
        assert_eq!(left.check().unwrap(),1);assert_eq!(left.get(1).unwrap(),Some(b"left safe".to_vec()));
        assert_eq!(left.get(10).unwrap(),None);
        assert_eq!(right.check().unwrap(),1);assert_eq!(right.get(10).unwrap(),Some(b"right safe".to_vec()));
    }
}
