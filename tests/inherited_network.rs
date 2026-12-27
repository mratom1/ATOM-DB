//! Actual independent CLI processes: resolve inherited majority-accepted
//! entries without re-signing or dropping them, then commit current-term barrier.
#![cfg(all(unix,feature="server-pq"))]
use atomdb::{consensus_election::{self as e,ElectionNode,Membership,Member,VerifiedMembership,LogPosition,Checkpoint},pq_identity::OwnerSigningKey,replicated_apply::{Mutation,encode_batch,ReplicatedRawDb},server::ElectionPeerMap};
use blake2::{Blake2b512,Digest};
use std::{fs,io::{BufRead,BufReader,Write},net::TcpListener,os::unix::fs::PermissionsExt,path::{Path,PathBuf},process::{Child,ChildStdin,Command,Stdio},sync::mpsc::{self,Receiver},thread,time::Duration};
const CLUSTER:[u8;32]=[0x76;32];
const PASSWORD:&[u8]=b"test inherited online native application";
fn hex(b:&[u8])->String{b.iter().map(|x|format!("{x:02x}")).collect()}
fn p(path:&Path)->String{path.to_str().unwrap().to_owned()}
fn private(path:&Path){fs::set_permissions(path,fs::Permissions::from_mode(0o600)).unwrap();}
fn directory(path:&Path){fs::create_dir(path).unwrap();fs::set_permissions(path,fs::Permissions::from_mode(0o700)).unwrap();}
fn openssl(args:&[&str])->Vec<u8>{let o=Command::new("openssl").args(args).output().unwrap();assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));o.stdout}
fn key(path:&Path)->OwnerSigningKey{openssl(&["genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",path.to_str().unwrap()]);private(path);load(path)}
fn load(path:&Path)->OwnerSigningKey{OwnerSigningKey::from_pkcs8(&fs::read(path).unwrap()).unwrap()}
fn ca(root:&Path)->(PathBuf,PathBuf){
    let cert=root.join("root.pem");let key=root.join("root.key");
    openssl(&["req","-x509","-newkey","ML-DSA-65","-nodes","-days","2","-subj","/CN=InheritedRoot","-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign,cRLSign","-keyout",key.to_str().unwrap(),"-out",cert.to_str().unwrap()]);
    (cert,key)
}
fn leaf(root:&Path,i:u8,ca:&Path,ca_key:&Path)->(PathBuf,PathBuf,[u8;64]){
    let cert=root.join(format!("leaf{i}.pem"));let key=root.join(format!("leaf{i}.key"));let csr=root.join(format!("leaf{i}.csr"));let ext=root.join(format!("leaf{i}.ext"));
    openssl(&["req","-new","-newkey","ML-DSA-65","-nodes","-subj",&format!("/CN=leaf{i}"),"-keyout",key.to_str().unwrap(),"-out",csr.to_str().unwrap()]);
    fs::write(&ext,"basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:localhost\n").unwrap();
    openssl(&["x509","-req","-in",csr.to_str().unwrap(),"-CA",ca.to_str().unwrap(),"-CAkey",ca_key.to_str().unwrap(),"-CAcreateserial","-days","2","-extfile",ext.to_str().unwrap(),"-out",cert.to_str().unwrap()]);
    let der=openssl(&["x509","-in",cert.to_str().unwrap(),"-outform","DER"]);(cert,key,Blake2b512::digest(der).into())
}
struct Running{child:Child,input:ChildStdin,lines:Receiver<String>}
impl Running{
    fn start(args:&[String])->Self{
        let mut child=Command::new(env!("CARGO_BIN_EXE_atomdb-election")).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap();
        let input=child.stdin.take().unwrap();let output=child.stdout.take().unwrap();let (tx,lines)=mpsc::channel();
        thread::spawn(move||for line in BufReader::new(output).lines(){if let Ok(line)=line{if tx.send(line).is_err(){break;}}else{break;}});
        let this=Self{child,input,lines};this.wait("election_listener_ready=true");this
    }
    fn wait(&self,prefix:&str)->String{
        loop{let line=self.lines.recv_timeout(Duration::from_secs(45)).expect("child response timeout");if line.starts_with(prefix){return line;}assert!(!line.starts_with("election_control_error"),"{line}");}
    }
    fn command(&mut self,request:&str,prefix:&str)->String{writeln!(self.input,"{request}").unwrap();self.input.flush().unwrap();self.wait(prefix)}
}
impl Drop for Running{fn drop(&mut self){let _=writeln!(self.input,"stop");let _=self.input.flush();for _ in 0..200{if self.child.try_wait().ok().flatten().is_some(){return;}thread::sleep(Duration::from_millis(10));}let _=self.child.kill();let _=self.child.wait();}}
#[test]
fn actual_processes_resolve_inherited_prefix_and_online_native_barrier(){
    let temp=tempfile::tempdir().unwrap();let root=temp.path();let owner=OwnerSigningKey::generate().unwrap();
    let mut members=Vec::new();let mut dirs=Vec::new();let mut floor_dirs=Vec::new();let mut keys=Vec::new();let mut state_keys=Vec::new();let mut native=Vec::new();let mut floors=Vec::new();
    for i in 1..=3u8{
        let k=root.join(format!("node{i}.der"));let s=key(&k);members.push(Member{id:[i;16],public_key:s.public_key().unwrap()});keys.push(k);
        let d=root.join(format!("state{i}"));directory(&d);dirs.push(d);
        let f=root.join(format!("floor{i}"));directory(&f);floor_dirs.push(f);
        let sk=root.join(format!("secret{i}"));fs::write(&sk,[i+31;32]).unwrap();private(&sk);state_keys.push(sk);
        native.push(root.join(format!("native{i}.atomdb")));floors.push(root.join(format!("initial{i}.pin")));
    }
    let membership_file=root.join("membership");let authority_file=root.join("authority.pub");
    let artifact=Membership::new_raw(CLUSTER,1,members).unwrap().sign(&owner).unwrap();let pin=VerifiedMembership::artifact_digest(&artifact);
    fs::write(&membership_file,&artifact).unwrap();fs::write(&authority_file,owner.public_key().unwrap()).unwrap();
    let m=VerifiedMembership::verify(&artifact,&owner.public_key().unwrap(),CLUSTER,1,pin).unwrap();
    let node=|i:usize|ElectionNode::create(&dirs[i],&[(i as u8)+32;32],m.clone(),[(i as u8)+1;16],load(&keys[i]),LogPosition::GENESIS,LogPosition::GENESIS).unwrap();
    let mut a=node(0);let mut b=node(1);let mut c=node(2);
    for n in [&mut a,&mut b,&mut c]{n.enable_replicated_log().unwrap();}
    let (req,v)=a.start_election().unwrap();let other=b.grant(&req).unwrap().unwrap();let old=e::certificate(&m,&req,&[v,other]).unwrap();
    let first=encode_batch(&[Mutation::Put{key:1,value:b"exact inherited one"}]).unwrap();
    let second=encode_batch(&[Mutation::Put{key:2,value:b"exact inherited two"}]).unwrap();
    for payload in [&first,&second]{let (entry,_)=a.propose_entry(&old,payload).unwrap();b.append_entry(&old,&entry).unwrap();}
    let positions=[a.accepted_header(1).unwrap().position(),a.accepted_header(2).unwrap().position()];
    for (i,n) in [&a,&b,&c].into_iter().enumerate(){
        fs::write(&floors[i],n.state().unwrap().checkpoint.to_bytes()).unwrap();
        ReplicatedRawDb::create(&native[i],4096,PASSWORD,None,n).unwrap();
    }
    let pw=root.join("password");fs::write(&pw,PASSWORD).unwrap();private(&pw);
    drop(a);drop(b);drop(c);
    let (ca,ca_key)=ca(root);let mut tls=Vec::new();let mut sockets=Vec::new();
    for i in 1..=3u8{tls.push(leaf(root,i,&ca,&ca_key));sockets.push(TcpListener::bind("127.0.0.1:0").unwrap());}
    let mut map=format!("ATOMDB-ELECTION-ENDPOINTS-V1\t{}\n",hex(&pin));
    for (i,(cert,key,digest)) in tls.iter().enumerate(){let _=(cert,key);map.push_str(&format!("{}\t{}\tlocalhost\t{}\t{}\n",hex(&[(i as u8)+1;16]),sockets[i].local_addr().unwrap(),p(&ca),hex(digest)));}
    let endpoint_map=root.join("endpoints");fs::write(&endpoint_map,&map).unwrap();let endpoint_pin=ElectionPeerMap::artifact_digest(map.as_bytes());drop(sockets);
    let arguments=|i:usize|vec!["node-serve-raw".into(),p(&membership_file),p(&authority_file),hex(&CLUSTER),"1".into(),hex(&pin),hex(&[(i as u8)+1;16]),p(&keys[i]),p(&state_keys[i]),p(&dirs[i]),p(&floors[i]),p(&endpoint_map),hex(&endpoint_pin),p(&tls[i].0),p(&tls[i].1),p(&floor_dirs[i]),"3000".into(),"4".into(),p(&native[i]),p(&pw),"none".into()];
    let mut b=Running::start(&arguments(1));let mut c=Running::start(&arguments(2));
    let new=root.join("term2.cert");assert!(b.command(&format!("campaign\t{}",p(&new)),"election_campaign").contains("certified=true"));
    let report=b.command(&format!("resolve-inherited\t{}",p(&new)),"replication_result");
    assert!(report.contains("local_committed=true")&&report.contains("remote_committed=1")&&report.contains("native_last_verified_applied_index=3"),"{report}");
    let exact1=root.join("v1");let exact2=root.join("v2");fs::write(&exact1,b"exact inherited one").unwrap();fs::write(&exact2,b"exact inherited two").unwrap();
    for node in [&mut b,&mut c]{
        let s=node.command("status","election_status");assert!(s.contains("committed_index=3")&&s.contains("native_last_verified_applied_index=3"),"{s}");
        for (key,value) in [(1,&exact1),(2,&exact2)]{assert!(node.command(&format!("native-check\t{key}\t{}",p(value)),"verified_online_native_value").contains("applied_index=3"));}
    }
    // Exact retry of the current-term barrier remains idempotent.
    let report=b.command(&format!("resolve-inherited\t{}",p(&new)),"replication_result");
    assert!(report.contains("local_committed=true")&&report.contains("remote_committed=1"),"{report}");
    // Move to a newer election after the barrier; the old inherited
    // positions no longer have an exact individual commit proof. A
    // committed follower must still transfer their terminal-proof ancestry.
    let newer=root.join("term3.cert");assert!(b.command(&format!("campaign\t{}",p(&newer)),"election_campaign").contains("certified=true"));
    let mut a=Running::start(&arguments(0));
    let a_id=hex(&[1;16]);
    let report=c.command(&format!("catchup\t{a_id}\t1\t3"),"historical_catchup");
    assert!(report.contains("confirmed=3 next_index=4"),"{report}");
    let s=a.command("status","election_status");assert!(s.contains("committed_index=3")&&s.contains("native_last_verified_applied_index=3"),"{s}");
    assert!(a.command(&format!("native-check\t1\t{}",p(&exact1)),"verified_online_native_value").contains("applied_index=3"));
    drop(a);drop(b);drop(c);
    for i in 0..3{
        let latest=fs::read_dir(&floor_dirs[i]).unwrap().filter_map(|e|{let x=e.unwrap().path();x.extension().is_some_and(|x|x=="pin").then_some(x)}).max().unwrap();
        let floor=Checkpoint::from_bytes(&fs::read(latest).unwrap()).unwrap();
        let n=ElectionNode::open(&dirs[i],&[(i as u8)+32;32],m.clone(),[(i as u8)+1;16],load(&keys[i]),floor).unwrap();
        assert_eq!(n.state().unwrap().committed.index,3);
        assert_eq!(n.accepted_header(1).unwrap().position(),positions[0]);assert_eq!(n.accepted_header(2).unwrap().position(),positions[1]);
        assert_eq!(&*n.committed_payload(3).unwrap(),b"ATDBNOP1");
        let mut db=ReplicatedRawDb::open(&native[i],PASSWORD,None,&n).unwrap();assert_eq!(db.check(&n).unwrap(),2);
        assert!(!db.apply_next(&n).unwrap());
    }
}
