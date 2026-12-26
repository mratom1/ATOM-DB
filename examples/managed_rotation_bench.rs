//! Synthetic managed journaled full-DEK rewrite/cutover with exact verification.
#[cfg(unix)]
fn main()->atomdb::Result<()>{
    use atomdb::{Error,managed_rotation::ManagedRelDb,relational::{Column,Schema,Row,Type,Value}};
    use std::time::Instant;
    use zeroize::Zeroizing;
    let n:u64=std::env::args().nth(1).ok_or(Error::Invalid("records required"))?.parse().map_err(|_|Error::Invalid("records required"))?;
    if n==0{return Err(Error::Invalid("positive records required"));}
    let d=tempfile::tempdir()?;let root=d.path().join("managed");
    let mut mg=Zeroizing::new([0;32]);let mut pw=Zeroizing::new([0;32]);let mut new=Zeroizing::new([0;32]);
    for x in [&mut *mg,&mut *pw,&mut *new]{getrandom::getrandom(x).map_err(|_|Error::Invalid("secure RNG unavailable"))?;}
    fn row(id:u64)->Row{
        let mut payload=vec![0u8;64];payload[..8].copy_from_slice(&id.to_le_bytes());
        Row{id,values:vec![Value::Blob(payload)]}
    }
    let mut m=ManagedRelDb::create(&root,4096,&*pw,None,&mg)?;
    let db=m.shared();
    let t=Instant::now();
    db.write(|tx|{
        tx.create_table("items",Schema{columns:vec![Column{name:"payload".into(),data_type:Type::Blob,nullable:false}]})?;
        tx.bulk_insert_sorted("items",(0..n).map(|id|Ok(row(id))))?;
        Ok(())
    })?;
    let insert=t.elapsed().as_secs_f64();
    let before=db.stats()?;
    let t=Instant::now();
    let r=m.rotate_data_key(&*new,None)?;
    let rotation=t.elapsed().as_secs_f64();
    let checkpoint=m.checkpoint();drop(db);drop(m);
    let t=Instant::now();
    let m=ManagedRelDb::open_with_checkpoint(root,&*new,None,&mg,Some(checkpoint))?;
    let reopened=t.elapsed().as_secs_f64();
    let db=m.shared();let snap=db.snapshot()?;
    let t=Instant::now();let mut count=0;
    snap.scan("items",0,u64::MAX,|found|{
        if found!=row(count){return Err(Error::Corrupt("managed benchmark row mismatch"));}
        count+=1;Ok(true)
    })?;
    if count!=n||db.check()? !=(1,n){return Err(Error::Corrupt("managed benchmark count mismatch"));}
    let verify=t.elapsed().as_secs_f64();
    println!("records={n} exact_verified={count} committed_pages={} before_bytes={} new_bytes={} insert_s={insert:.6} quiesced_rotation_s={rotation:.6} reopen_s={reopened:.6} post_reopen_exact_verify_s={verify:.6} epoch={} generation={}",r.pages,before.physical_file_bytes,r.physical_bytes,r.current.epoch,r.generation);
    Ok(())
}
#[cfg(not(unix))]
fn main(){eprintln!("managed rotation requires Unix directory durability");std::process::exit(2);}
