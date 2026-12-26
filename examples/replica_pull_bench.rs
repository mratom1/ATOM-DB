//! Real loopback strict-PQ replica pull with independently pinned head and
//! exact relational content verification. Certificate fixtures supplied locally.
#[cfg(all(unix,feature="server-pq"))]
fn main()->std::result::Result<(),Box<dyn std::error::Error>>{
    use atomdb::{pitr,pq_identity::OwnerSigningKey,relational::{RelDb,Row,Value},snapshot::SharedRelDb,server::{Options,Users,Role,Server,ReplicaClient,ReplicaPullOptions}};
    use std::{path::{Path,PathBuf},sync::{Arc,atomic::{AtomicBool,Ordering}},thread,time::{Duration,Instant},os::unix::fs::DirBuilderExt,fs};
    use blake2::{Blake2b512,Digest};
    const PW:&[u8]=b"replica pull benchmark disposable DB password";
    const KEY:&[u8;32]=&[0x77;32];const MAX:u64=16*1024*1024*1024;
    let a:Vec<String>=std::env::args().collect();
    if !(6..=7).contains(&a.len()){return Err("RECORDS TEMP_PARENT ROOT_PEM LEAF_PEM LEAF_KEY [batch|row]".into());}
    let mode=a.get(6).map(String::as_str).unwrap_or("batch");
    if !matches!(mode,"batch"|"row"){return Err("update mode must be batch or row".into());}
    let n=a[1].parse::<u64>()?;if !(100..=100_000_000).contains(&n){return Err("record count outside benchmark bounds".into());}
    let ca=Path::new(&a[3]);let cert=Path::new(&a[4]);let tlskey=Path::new(&a[5]);
    let mut reader=std::io::BufReader::new(fs::File::open(cert)?);
    let leaf=rustls_pemfile::certs(&mut reader).next().ok_or("certificate missing")??;
    let pin:[u8;64]=Blake2b512::digest(leaf.as_ref()).into();
    let d=tempfile::tempdir_in(PathBuf::from(&a[2]))?;let p=d.path();let source=p.join("source");let arc=p.join("primary_archive");
    let spool=p.join("spool");fs::DirBuilder::new().mode(0o700).create(&spool)?;let replica=p.join("replica");
    fn value(k:u64,updated:bool)->Value{
        let mut b=vec![0u8;32];b[..8].copy_from_slice(&k.to_le_bytes());b[8..16].copy_from_slice(&(!k).to_le_bytes());
        b[16..24].copy_from_slice(&k.wrapping_mul(0x9e3779b97f4a7c15).to_le_bytes());b[24..].copy_from_slice(if updated{b"updated!"}else{b"original"});Value::Blob(b)
    }
    fn row(k:u64,updated:bool)->Row{Row{id:k,values:vec![value(k,updated)]}}
    let mut db=RelDb::create_encrypted_journaled(&source,4096,PW,None)?;
    atomdb::sql::execute_script(&mut db,"CREATE TABLE data(id UNSIGNED PRIMARY KEY,body BLOB)",|_|Ok(()))?;
    pitr::create_relational_archive(&mut db,&arc,KEY)?;
    let start=Instant::now();
    {let mut tx=db.transaction()?;assert_eq!(tx.bulk_insert_sorted("data",(0..n).map(|k|Ok(row(k,false))))?,n);tx.commit()?;}
    let bulk_s=start.elapsed().as_secs_f64();
    let base=pitr::relational_checkpoint(&db)?;let db=SharedRelDb::new(db)?;
    let signer=OwnerSigningKey::generate()?;let mut users=Users::new()?;users.pin_database_identity(base.database_identity)?;
    users.add_relational("replica",Role::Admin,PW,&[])?;users.require_signing_key("replica",&signer.public_key()?)?;
    let mut opt=Options::default();opt.require_owner_keys=true;opt.io_timeout=Duration::from_secs(60);
    let server=Server::bind_relational_replica("127.0.0.1:0".parse()?,db.clone(),users,cert,tlskey,p.join("audit"),opt,
        ReplicaPullOptions{account:"replica".into(),spool_directory:spool,max_bundle_bytes:MAX})?;
    let addr=server.local_addr()?;let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();
    let join=thread::spawn(move||server.serve(flag));
    let operation=(||->atomdb::Result<_>{
        let connect=||ReplicaClient::connect(addr,"localhost",ca,Duration::from_secs(60),pin,"replica",PW,base.database_identity,&signer);
        let start=Instant::now();let initial=connect()?.pull(&replica,KEY,None,base,MAX)?;let bootstrap_s=start.elapsed().as_secs_f64();
        let updates=n/100;let start=Instant::now();db.write(|tx|{
            if mode=="batch"{assert_eq!(tx.update_many("data",(0..updates).map(|k|Ok(row(k,true))))?,updates);}
            else{for k in 0..updates{tx.update("data",row(k,true))?;}}
            Ok(())
        })?;let update_s=start.elapsed().as_secs_f64();
        let head=db.pitr_checkpoint()?;let start=Instant::now();let delta=connect()?.pull(&replica,KEY,Some(base),head,MAX)?;let delta_s=start.elapsed().as_secs_f64();
        Ok((initial,delta,head,updates,bootstrap_s,update_s,delta_s))
    })();
    stop.store(true,Ordering::Release);join.join().map_err(|_|"server panic")??;
    let (initial,delta,head,updates,bootstrap_s,update_s,delta_s)=operation?;drop(db);
    fs::rename(&source,p.join("offline-primary"))?;fs::rename(&arc,p.join("offline-archive"))?;
    let start=Instant::now();let out=p.join("recovered");let report=pitr::recover(&replica,&out,head.generation,KEY,Some(head),PW,None)?;assert_eq!(report.selected,head);
    let restore_s=start.elapsed().as_secs_f64();let start=Instant::now();let mut out=RelDb::open_encrypted(out,PW,None)?;
    let mut seen=0;out.scan("data",0,u64::MAX,|r|{if r!=row(seen,seen<updates){return Err(atomdb::Error::Corrupt("replica pull exact mismatch"));}seen+=1;Ok(true)})?;
    assert_eq!(seen,n);assert_eq!(out.check()?,(1,n));let exact_s=start.elapsed().as_secs_f64();
    println!("{{\"update_mode\":\"{mode}\",\"rows\":{n},\"updated\":{updates},\"bytes_per_value\":32,\"bootstrap_bytes\":{},\"delta_bytes\":{},\"bulk_s\":{bulk_s:.6},\"bootstrap_pull_import_s\":{bootstrap_s:.6},\"update_s\":{update_s:.6},\"delta_pull_import_s\":{delta_s:.6},\"restore_s\":{restore_s:.6},\"exact_check_s\":{exact_s:.6},\"all_exact\":true}}",initial.bundle_bytes,delta.bundle_bytes);
    Ok(())
}
#[cfg(not(all(unix,feature="server-pq")))]
fn main(){eprintln!("requires Unix and server-pq");std::process::exit(1);}
