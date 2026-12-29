//! Reproducible bounded-memory encrypted variable-width high-entropy
//! relational SQL mutation + overlapping immutable snapshot readers.
//! Not a distributed or general SQL MVCC benchmark.
use atomdb::{Error,Result,relational::{RelDb,Row,Value},snapshot::SharedRelDb,sql};
use std::{collections::BTreeSet,path::Path,time::Instant,sync::{Arc,Barrier},thread};

const PW:&[u8]=b"variable synthetic benchmark fixture";
fn splitmix(x:&mut u64)->u64{*x=x.wrapping_add(0x9e3779b97f4a7c15);let mut z=*x;z=(z^(z>>30)).wrapping_mul(0xbf58476d1ce4e5b9);z=(z^(z>>27)).wrapping_mul(0x94d049bb133111eb);z^(z>>31)}
fn row(id:u64,changed:bool)->Row{
    let mut seed=id^if changed{0x165667b19e3779f9}else{0xa5a55a5af1f20d17};
    let a=splitmix(&mut seed);let group=(a%1024) as i64;let len=48+(splitmix(&mut seed)%464)as usize;
    let mut payload=vec![0;len];
    for chunk in payload.chunks_mut(8){let x=splitmix(&mut seed).to_le_bytes();chunk.copy_from_slice(&x[..chunk.len()]);}
    Row{id,values:vec![Value::Integer(group),Value::Text(format!("မြန်မာ-{}-{}",id,u8::from(changed))),Value::Blob(payload)]}
}
#[derive(Debug)]
struct Lat{p50:f64,p95:f64,p99:f64,max:f64}
fn lat(mut v:Vec<u128>)->Lat{v.sort_unstable();let n=v.len();let get=|p:usize|v[((n*p).div_ceil(100)).max(1)-1]as f64/1000.;Lat{p50:get(50),p95:get(95),p99:get(99),max:v[n-1]as f64/1000.}}
#[cfg(unix)]
fn free_bytes(dir:&Path)->Result<u64>{
    use std::os::unix::ffi::OsStrExt;
    let path=std::ffi::CString::new(dir.as_os_str().as_bytes()).map_err(|_|Error::Invalid("scratch"))?;
    let mut st=std::mem::MaybeUninit::<libc::statvfs>::uninit();
    if unsafe{libc::statvfs(path.as_ptr(),st.as_mut_ptr())}!=0{return Err(Error::Io(std::io::Error::last_os_error()));}
    let st=unsafe{st.assume_init()};
    u64::try_from((st.f_bavail as u128)*(st.f_frsize as u128)).map_err(|_|Error::Invalid("capacity overflow"))
}
#[cfg(not(unix))]
fn free_bytes(_dir:&Path)->Result<u64>{Err(Error::Invalid("benchmark disk preflight currently Unix only"))}
fn main()->Result<()>{
    let a:Vec<String>=std::env::args().collect();if !(3..=9).contains(&a.len()){return Err(Error::Invalid("variable_sql_concurrency_bench RECORDS SCRATCH [MUTATION_TRIPLETS] [encrypted|plain] [append|reuse] [REFRESH_GROWTH_PAGES] [legacy|compact] [PAGE_SIZE]"));}
    let n:u64=a[1].parse().map_err(|_|Error::Invalid("record count"))?;
    let m:u64=a.get(3).map(|x|x.parse::<u64>().map_err(|_|Error::Invalid("mutation count"))).transpose()?.unwrap_or(10000);
    if !(1024..=1_000_000_000).contains(&n)||m==0||m>100_000||n<2*m{return Err(Error::Invalid("record/mutation bounds"));}
    let encrypted=match a.get(4).map(String::as_str).unwrap_or("encrypted"){"encrypted"=>true,"plain"=>false,_=>return Err(Error::Invalid("encryption mode"))};
    let reuse=match a.get(5).map(String::as_str).unwrap_or("append"){"append"=>false,"reuse"=>true,_=>return Err(Error::Invalid("reuse mode"))};
    let growth:u64=a.get(6).map(|v|v.parse().map_err(|_|Error::Invalid("refresh growth"))).transpose()?.unwrap_or(2048);
    if growth==0{return Err(Error::Invalid("refresh growth"));}
    let compact=match a.get(7).map(String::as_str).unwrap_or("legacy"){"legacy"=>false,"compact"=>true,_=>return Err(Error::Invalid("relational format"))};
    let ps:u32=a.get(8).map(|x|x.parse()).transpose().map_err(|_|Error::Invalid("page size"))?.unwrap_or(4096);
    let dir=Path::new(&a[2]);let need=n.checked_mul(1024).and_then(|x|x.checked_add(256*1024*1024)).ok_or(Error::Invalid("benchmark capacity overflow"))?;
    if free_bytes(dir)?<need{return Err(Error::Invalid("insufficient free disk for variable encrypted workload; need 1 KiB per record plus reserve"));}
    let temp=tempfile::tempdir_in(dir)?;let path=temp.path().join("events.atomdb");
    let mut db=match (compact,encrypted){(true,true)=>RelDb::create_compact_encrypted(&path,ps,PW,None)?,(true,false)=>RelDb::create_compact(&path,ps)?,(false,true)=>RelDb::create_encrypted(&path,ps,PW,None)?,(false,false)=>RelDb::create(&path,ps)?};
    db.configure_buffers(8*1024*1024,8*1024*1024)?;
    sql::execute_script(&mut db,"CREATE TABLE events(id UNSIGNED PRIMARY KEY, group_id INTEGER NOT NULL, label TEXT NOT NULL, payload BLOB NOT NULL)",|_|Ok(()))?;
    let start=Instant::now();let mut tx=db.transaction()?;
    tx.bulk_insert_sorted("events",(0..n).map(|id|Ok(row(id,false))))?;tx.commit()?;
    let insert_s=start.elapsed().as_secs_f64();let start=Instant::now();
    sql::execute_script(&mut db,"CREATE INDEX ix_group ON events(group_id)",|_|Ok(()))?;
    let index_s=start.elapsed().as_secs_f64();let before=db.stats()?.physical_file_bytes;
    drop(db);
    let mut db=match(compact,encrypted){(true,true)=>RelDb::open_compact_encrypted(&path,PW,None)?,(true,false)=>RelDb::open_compact(&path)?,(false,true)=>RelDb::open_encrypted(&path,PW,None)?,(false,false)=>RelDb::open(&path)?};db.configure_buffers(8*1024*1024,8*1024*1024)?;
    let start=Instant::now();let mut checked=0;
    db.scan("events",0,u64::MAX,|r|{if r!=row(checked,false){return Err(Error::Corrupt("initial exact mismatch"));}checked+=1;Ok(true)})?;
    if checked!=n||db.check()?!=(1,n){return Err(Error::Corrupt("initial validation count"));}
    let verify_initial=start.elapsed().as_secs_f64();
    let shared=SharedRelDb::new(db)?;
    let enable_start=Instant::now();
    if reuse{shared.enable_snapshot_page_reuse(atomdb::packed_reuse::ReusePolicy{bitmap_bytes:8*1024*1024,free_page_limit:262144,refresh_growth_pages:growth})?;}
    let enable_s=enable_start.elapsed().as_secs_f64();
    let stride=n/(2*m);let updates:BTreeSet<u64>=(0..m).map(|i|2*i*stride).collect();
    let deletes:BTreeSet<u64>=updates.iter().map(|k|k+1).collect();
    // Hold the original generation until writer and both readers finish,
    // independently of reader scheduling; equivalent to a pinned SQLite WAL snapshot.
    let retained=shared.snapshot()?;
    let b=Arc::new(Barrier::new(3));let mut handles=Vec::new();
    for i in 0..2{
        let snapshot=retained.clone();let gate=b.clone();
        handles.push(thread::spawn(move ||->Result<Lat>{
            let mut seed=501+i;let mut times=Vec::with_capacity(10000);gate.wait();
            for _ in 0..10000{let id=splitmix(&mut seed)%n;let t=Instant::now();
                let actual=snapshot.get("events",id)?.ok_or(Error::Corrupt("snapshot row missing"))?;
                times.push(t.elapsed().as_nanos());if actual!=row(id,false){return Err(Error::Corrupt("old snapshot changed"));}}
            Ok(lat(times))
        }));
    }
    #[cfg(feature="bench-profile")]
    atomdb::io_profile::reset();
    let start=Instant::now();b.wait();let mut writes=Vec::new();let keys:Vec<u64>=updates.iter().copied().collect();
    for (chunk_no,batch) in keys.chunks(100).enumerate(){
        let mut script=Vec::new();let mut params=Vec::new();
        for (j,&id) in batch.iter().enumerate(){
            let changed=row(id,true);let inserted=row(n+chunk_no as u64*100+j as u64,false);
            script.push("UPDATE events SET group_id=?,label=?,payload=? WHERE id=?");params.extend(changed.values);params.push(Value::Unsigned(id));
            script.push("DELETE FROM events WHERE id=?");params.push(Value::Unsigned(id+1));
            script.push("INSERT INTO events VALUES(?,?,?,?)");params.push(Value::Unsigned(inserted.id));params.extend(inserted.values);
        }
        let t=Instant::now();shared.local_atomic_batch(&script.join(";"),&params,|_|Ok(()))?;writes.push(t.elapsed().as_nanos());
    }
    let write_s=start.elapsed().as_secs_f64();
    #[cfg(feature="bench-profile")]
    println!("{}",atomdb::io_profile::report(write_s));
    let mut readers=Vec::new();
    for h in handles{readers.push(h.join().map_err(|_|Error::Invalid("reader panicked"))??);}
    let concurrent_s=start.elapsed().as_secs_f64();let w=lat(writes);drop(retained);
    let after=shared.stats()?.physical_file_bytes;let (reuse_stats,pins)=shared.snapshot_reuse_stats()?;drop(shared);
    let mut db=match(compact,encrypted){(true,true)=>RelDb::open_compact_encrypted(&path,PW,None)?,(true,false)=>RelDb::open_compact(&path)?,(false,true)=>RelDb::open_encrypted(&path,PW,None)?,(false,false)=>RelDb::open(&path)?};db.configure_buffers(8*1024*1024,8*1024*1024)?;
    let start=Instant::now();let mut id=0;let mut final_count=0u64;
    db.scan("events",0,u64::MAX,|actual|{
        while deletes.contains(&id){id+=1;}
        if actual!=row(id,updates.contains(&id)){return Err(Error::Corrupt("final exact row mismatch"));}
        id+=1;final_count+=1;Ok(true)
    })?;
    if final_count!=n||id!=n+m||db.check()?!=(1,n){return Err(Error::Corrupt("final exact count mismatch"));}
    let verify_final=start.elapsed().as_secs_f64();
    println!("records={n} mutation_triplets={m} final_verified={final_count} old_snapshot_reads=20000 encryption={encrypted} compact={compact} page_size={ps} cache_mib=8 dirty_mib=8 reuse={reuse}");
    println!("reuse_enable_s={enable_s:.6} refresh_growth_pages={growth} reused_allocations={} refreshes={} available_pages={} pinned_generations={pins} bitmap_limited={}",reuse_stats.reused_allocations,reuse_stats.refreshes,reuse_stats.available,reuse_stats.bitmap_limited);
    println!("bulk_s={insert_s:.6} index_s={index_s:.6} initial_verify_s={verify_initial:.6} write_s={write_s:.6} concurrent_wall_s={concurrent_s:.6} final_verify_s={verify_final:.6} before_bytes={before} after_bytes={after}");
    println!("batch_commit_us p50={:.3} p95={:.3} p99={:.3} max={:.3}",w.p50,w.p95,w.p99,w.max);
    for(i,r)in readers.iter().enumerate(){println!("snapshot_reader_{i}_us p50={:.3} p95={:.3} p99={:.3} max={:.3}",r.p50,r.p95,r.p99,r.max);}
    drop(db);temp.close()?;Ok(())
}
