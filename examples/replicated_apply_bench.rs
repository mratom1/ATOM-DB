//! Reproducible local quorum and native replica apply benchmark; no WAN or
//! multi-host claim. Actual independently locked node stores/files, exact
//! verification of every committed value on both reopened replicas.
#[cfg(all(unix,feature="pq-identity"))]
fn main()->atomdb::Result<()> {
    use atomdb::{consensus_election::{self as e,Member,Membership,VerifiedMembership,ElectionNode,LogPosition,CommitCertificate,ENTRY_HEADER_BYTES},pq_identity::OwnerSigningKey,replicated_apply::{Mutation,encode_batch,ReplicatedRawDb},Error};
    use std::{fs,io::Write,path::Path,os::unix::fs::{PermissionsExt,OpenOptionsExt},time::{Duration,Instant}};
    fn value(k:u64)->[u8;64]{
        let mut out=[0u8;64];out[..8].copy_from_slice(&k.to_le_bytes());let mut x=k.wrapping_mul(0x9e3779b97f4a7c15);
        for b in out[8..].chunks_exact_mut(8){x^=x<<13;x^=x>>7;x^=x<<17;b.copy_from_slice(&x.to_le_bytes());}out
    }
    fn floor(dir:&Path,n:&ElectionNode)->atomdb::Result<()>{
        let checkpoint=n.state()?.checkpoint;
        let p=dir.join(format!("floor-{:020}.pin",checkpoint.sequence));
        let mut file=fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(p)?;
        file.write_all(&checkpoint.to_bytes())?;file.sync_all()?;fs::File::open(dir)?.sync_all()?;Ok(())
    }
    fn percentile(v:&mut [f64],q:f64)->f64{v.sort_by(f64::total_cmp);v[((v.len() as f64*q).ceil() as usize).saturating_sub(1).min(v.len()-1)]}
    let records: u64=std::env::args().nth(1).unwrap_or("100000".into()).parse().map_err(|_|Error::Invalid("benchmark record count"))?;
    let batch:u64=std::env::args().nth(2).unwrap_or("4096".into()).parse().map_err(|_|Error::Invalid("benchmark batch count"))?;
    if !(1..=1_000_000).contains(&records)||!(1..=4096).contains(&batch){return Err(Error::Invalid("this bounded benchmark supports 1..1000000 records and 1..4096 batch"));}
    let d=tempfile::tempdir()?;let path=d.path();
    let owner=OwnerSigningKey::generate()?;let akey=OwnerSigningKey::generate()?;let bkey=OwnerSigningKey::generate()?;let unused=OwnerSigningKey::generate()?;
    let member=|i,key:&OwnerSigningKey|->atomdb::Result<Member>{Ok(Member{id:[i;16],public_key:key.public_key()?})};
    let artifact=Membership::new_raw([0x21;32],1,vec![member(1,&akey)?,member(2,&bkey)?,member(3,&unused)?])?.sign(&owner)?;
    let membership=VerifiedMembership::verify(&artifact,&owner.public_key()?,[0x21;32],1,VerifiedMembership::artifact_digest(&artifact))?;
    let ad=path.join("node-a");let bd=path.join("node-b");let af=path.join("floor-a");let bf=path.join("floor-b");
    for p in [&ad,&bd,&af,&bf]{fs::create_dir(p)?;fs::set_permissions(p,fs::Permissions::from_mode(0o700))?;}
    let mut a=ElectionNode::create(&ad,&[0x31;32],membership.clone(),[1;16],akey,LogPosition::GENESIS,LogPosition::GENESIS)?;
    let mut b=ElectionNode::create(&bd,&[0x32;32],membership.clone(),[2;16],bkey,LogPosition::GENESIS,LogPosition::GENESIS)?;
    a.enable_replicated_log()?;b.enable_replicated_log()?;floor(&af,&a)?;floor(&bf,&b)?;
    let (request,v)=a.start_election()?;floor(&af,&a)?;let back=b.grant(&request)?.ok_or(Error::Invalid("benchmark election denied"))?;floor(&bf,&b)?;
    let cert=e::certificate(&membership,&request,&[v,back])?;
    let ap=path.join("a.atomdb");let bp=path.join("b.atomdb");let password=b"benchmark disposable native replica password";
    let mut da=ReplicatedRawDb::create(&ap,4096,password,None,&a)?;let mut db=ReplicatedRawDb::create(&bp,4096,password,None,&b)?;
    let mut log_time=Duration::ZERO;let mut apply_time=Duration::ZERO;let mut batch_ms=Vec::new();let start=Instant::now();
    for first in (1..=records).step_by(batch as usize){
        let last=records.min(first+batch-1);
        let values=(first..=last).map(value).collect::<Vec<_>>();
        let ops=values.iter().enumerate().map(|(i,v)|Mutation::Put{key:first+i as u64,value:v}).collect::<Vec<_>>();
        let payload=encode_batch(&ops)?;
        let t=Instant::now();let (entry,ack)=a.propose_entry(&cert,&payload)?;floor(&af,&a)?;let back=b.append_entry(&cert,&entry)?;floor(&bf,&b)?;
        let proof=CommitCertificate::build(&membership,&cert,&entry[..ENTRY_HEADER_BYTES],&[ack,back])?;a.commit_entry(&proof)?;floor(&af,&a)?;b.commit_entry(&proof)?;floor(&bf,&b)?;log_time+=t.elapsed();
        let t2=Instant::now();if !da.apply_next(&a)?||!db.apply_next(&b)?{return Err(Error::Corrupt("benchmark failed to apply commit"));}apply_time+=t2.elapsed();batch_ms.push(t.elapsed().as_secs_f64()*1000.);
    }
    let elapsed=start.elapsed();let applied=da.progress(&a)?.applied;
    if applied!=a.state()?.committed||applied!=db.progress(&b)?.applied{return Err(Error::Corrupt("benchmark replica position mismatch"));}
    drop(da);drop(db);
    let verify=Instant::now();let mut da=ReplicatedRawDb::open(&ap,password,None,&a)?;let mut db=ReplicatedRawDb::open(&bp,password,None,&b)?;
    for key in 1..=records{let expected=value(key);if da.get(&a,key)?.as_deref()!=Some(expected.as_slice())||db.get(&b,key)?.as_deref()!=Some(expected.as_slice()){return Err(Error::Corrupt("benchmark exact value mismatch"));}}
    if da.check(&a)?!=records||db.check(&b)?!=records||da.apply_next(&a)?||db.apply_next(&b)?{return Err(Error::Corrupt("benchmark count/idempotence mismatch"));}
    let verify_time=verify.elapsed();
    let log_bytes=|p:&std::path::Path|->atomdb::Result<u64>{let mut total=0u64;for e in fs::read_dir(p)?{let n=e?.metadata()?.len();total=total.checked_add(n).ok_or(Error::Invalid("benchmark byte count"))?;}Ok(total)};
    println!("records={records} row_bytes=64 batch={batch} local_nodes=2 configured_members=3 page_size=4096 durable=true independently_synced_floors=true encrypted=true committed_index={}",applied.index);
    println!("elapsed_s={:.6} quorum_log_s={:.6} native_apply_two_s={:.6} exact_reopen_verify_two_s={:.6} end_to_end_records_per_s={:.2}",elapsed.as_secs_f64(),log_time.as_secs_f64(),apply_time.as_secs_f64(),verify_time.as_secs_f64(),records as f64/elapsed.as_secs_f64());
    let p50=percentile(&mut batch_ms,0.5);let p95=percentile(&mut batch_ms,0.95);let p99=percentile(&mut batch_ms,0.99);
    println!("batch_p50_ms={p50:.3} batch_p95_ms={p95:.3} batch_p99_ms={p99:.3} batch_max_ms={:.3}",batch_ms.last().unwrap());
    println!("native_a_bytes={} native_b_bytes={} log_a_bytes={} log_b_bytes={} floor_a_bytes={} floor_b_bytes={} exact_verified_records_per_replica={records}",fs::metadata(&ap)?.len(),fs::metadata(&bp)?.len(),log_bytes(&ad)?,log_bytes(&bd)?,log_bytes(&af)?,log_bytes(&bf)?);
    Ok(())
}
#[cfg(not(all(unix,feature="pq-identity")))]
fn main(){eprintln!("requires Unix and pq-identity");std::process::exit(2);}
