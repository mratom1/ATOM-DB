//! Skewed nonunique numeric index benchmark: 80% one hot value, 20% across 128 values.
//! Same encrypted engine/table, durable writes, exact lookup comparisons and packed output.
use atomdb::{Error,Result,compact,relational::{RelDb,Schema,Column,Type,Value,Row},sql::{execute_script,Event}};
use std::time::Instant;
fn group(id:u64)->u64{if id%5!=0{0}else{1+(id/5)%128}}
fn main()->Result<()>{
    let n=std::env::args().nth(1).and_then(|s|s.parse::<u64>().ok()).unwrap_or(100000);
    if n<1000{return Err(Error::Invalid("at least 1000 rows required"));}
    let dir=tempfile::tempdir()?;let path=dir.path().join("posting.atomdb");let output=dir.path().join("packed.atomdb");
    let mut source_pw=zeroize::Zeroizing::new([0u8;32]);let mut dest_pw=zeroize::Zeroizing::new([0u8;32]);
    getrandom::getrandom(&mut *source_pw).map_err(|_|Error::Invalid("secure RNG unavailable"))?;
    getrandom::getrandom(&mut *dest_pw).map_err(|_|Error::Invalid("secure RNG unavailable"))?;
    let mut db=RelDb::create_encrypted(&path,4096,&*source_pw,None)?;
    let mut tx=db.transaction()?;
    tx.create_table("t",Schema{columns:vec![Column{name:"g".into(),data_type:Type::Unsigned,nullable:false},Column{name:"payload".into(),data_type:Type::Blob,nullable:false}]})?;
    let t=Instant::now();tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![Value::Unsigned(group(id)),Value::Blob(vec![7;48])]})))?;tx.commit()?;
    let insert=t.elapsed().as_secs_f64();let pre=db.stats()?.physical_file_bytes;
    let t=Instant::now();let mut tx=db.transaction()?;tx.create_index("ix_group","t","g")?;tx.commit()?;
    let build=t.elapsed().as_secs_f64();let before=db.stats()?.physical_file_bytes;drop(db);
    let mut db=RelDb::open_encrypted(&path,&*source_pw,None)?;
    let t=Instant::now();let checked=db.check()?.1;let check=t.elapsed().as_secs_f64();
    if checked!=n{return Err(Error::Corrupt("posting benchmark count"));}
    let mut plan=String::new();execute_script(&mut db,"EXPLAIN SELECT id FROM t WHERE g=17",|e|{if let Event::Row(r)=e{if let Some(Value::Text(s))=r.first(){plan=s.clone();}}Ok(())})?;
    let mut scans=Vec::new();let mut indexed=Vec::new();
    let mut matches=0u64;
    for query in 0..32u64{
        let value=1+(query*37)%128;
        let mut forced=Vec::new();let start=Instant::now();
        db.scan("t",0,u64::MAX,|r|{if r.values[0]==Value::Unsigned(value){forced.push(r.id);}Ok(true)})?;
        scans.push(start.elapsed().as_nanos());
        let mut found=Vec::new();let start=Instant::now();
        db.scan_posting_range("t","g",&Value::Unsigned(value),&Value::Unsigned(value),|r|{found.push(r.id);Ok(true)})?;
        indexed.push(start.elapsed().as_nanos());
        if found!=forced{return Err(Error::Corrupt("posting benchmark exact query mismatch"));}
        matches+=found.len() as u64;
    }
    let mut hot=0u64;let t=Instant::now();db.scan_posting_range("t","g",&Value::Unsigned(0),&Value::Unsigned(0),|r|{
        if group(r.id)!=0{return Err(Error::Corrupt("hot posting mismatch"));}
        hot+=1;Ok(true)
    })?;let hot_s=t.elapsed().as_secs_f64();
    if hot!=n-n.div_ceil(5){return Err(Error::Corrupt("hot posting count mismatch"));}
    let t=Instant::now();let rep=compact::encrypted_relational(&mut db,&output,&*dest_pw,None)?;let compact_s=t.elapsed().as_secs_f64();
    if rep.records!=n{return Err(Error::Corrupt("posting compaction count mismatch"));}
    let mut out=RelDb::open_encrypted(&output,&*dest_pw,None)?;
    if out.check()?.1!=n{return Err(Error::Corrupt("packed posting check mismatch"));}
    scans.sort_unstable();indexed.sort_unstable();
    let pct=|v:&Vec<u128>,p|v[(v.len()*p as usize).div_ceil(100)-1] as f64/1000.;
    println!("records={n} page_size=4096 payload_bytes=48 encrypted=true select_queries=32 exact_matches={matches} hot_posting_rows={hot} hot_scan_s={hot_s:.6} insert_s={insert:.6} build_s={build:.6} check_s={check:.6} pre_index_physical_bytes={pre} indexed_physical_bytes={before} packed_physical_bytes={} compact_s={compact_s:.6} forced_scan_p50_us={:.3} forced_scan_p95_us={:.3} posting_p50_us={:.3} posting_p95_us={:.3} checked={checked} plan={plan}",rep.destination_physical_bytes,pct(&scans,50),pct(&scans,95),pct(&indexed,50),pct(&indexed,95));
    Ok(())
}
