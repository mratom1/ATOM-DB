//! Synthetic Burmese/UTF-8 dictionary-like exact equality index benchmark.
//! Same protected table and data, forced scan vs actual text hash equality.
use atomdb::{Error,Result,compact,relational::{RelDb,Schema,Column,Type,Value,Row},sql::{execute_script,Event}};
use std::time::Instant;
fn word(id:u64)->String{format!("မြန်မာ စကားလုံး {id:08}")}
fn main()->Result<()>{
    let n=std::env::args().nth(1).and_then(|x|x.parse::<u64>().ok()).unwrap_or(100000);
    if n<100{return Err(Error::Invalid("at least 100 rows required"));}
    let dir=tempfile::tempdir()?;let path=dir.path().join("dictionary.atomdb");let packed=dir.path().join("packed.atomdb");
    let mut pw=zeroize::Zeroizing::new([0u8;32]);let mut outpw=zeroize::Zeroizing::new([0u8;32]);
    getrandom::getrandom(&mut *pw).map_err(|_|Error::Invalid("secure RNG unavailable"))?;
    getrandom::getrandom(&mut *outpw).map_err(|_|Error::Invalid("secure RNG unavailable"))?;
    let mut db=RelDb::create_encrypted(&path,4096,&*pw,None)?;
    let mut tx=db.transaction()?;
    tx.create_table("words",Schema{columns:vec![Column{name:"word".into(),data_type:Type::Text,nullable:false},Column{name:"meaning".into(),data_type:Type::Text,nullable:false}]})?;
    let start=Instant::now();
    tx.bulk_insert_sorted("words",(0..n).map(|id|Ok(Row{id,values:vec![Value::Text(word(id)),Value::Text(format!("အနက်အဓိပ္ပာယ် {id}"))]})))?;
    tx.commit()?;
    let insertion=start.elapsed().as_secs_f64();let pre=db.stats()?.physical_file_bytes;
    let start=Instant::now();let mut tx=db.transaction()?;tx.create_unique_index("ix_word","words","word")?;tx.commit()?;
    let build=start.elapsed().as_secs_f64();let indexed=db.stats()?.physical_file_bytes;
    let descriptor=db.table("words")?.indexes[0].clone();
    drop(db);let mut db=RelDb::open_encrypted(&path,&*pw,None)?;
    let start=Instant::now();let verified=db.check()?.1;let check=start.elapsed().as_secs_f64();
    if verified!=n{return Err(Error::Corrupt("text benchmark verification count"));}
    let mut plan=String::new();execute_script(&mut db,"EXPLAIN SELECT id FROM words WHERE word='မြန်မာ စကားလုံး 00000042'",|e|{
        if let Event::Row(r)=e{if let Some(Value::Text(s))=r.first(){plan=s.clone();}}Ok(())
    })?;
    let mut scans=Vec::new();let mut lookups=Vec::new();let mut state=0x9e3779b97f4a7c15u64;
    for _ in 0..64{
        state^=state<<13;state^=state>>7;state^=state<<17;
        let id=state%n;let wanted=Value::Text(word(id));let mut forced=None;
        let t=Instant::now();db.scan("words",0,u64::MAX,|row|{if row.values[0]==wanted{forced=Some(row);Ok(false)}else{Ok(true)}})?;
        scans.push(t.elapsed().as_nanos());
        let t=Instant::now();let actual=db.lookup_unique("words","word",&wanted)?;lookups.push(t.elapsed().as_nanos());
        if actual!=forced||actual.as_ref().is_none_or(|r|r.id!=id){return Err(Error::Corrupt("text benchmark lookup mismatch"));}
    }
    let start=Instant::now();let report=compact::encrypted_relational(&mut db,&packed,&*outpw,None)?;
    let compact_s=start.elapsed().as_secs_f64();if report.records!=n{return Err(Error::Corrupt("text packed count"));}
    let mut packed_db=RelDb::open_encrypted(&packed,&*outpw,None)?;if packed_db.check()?.1!=n{return Err(Error::Corrupt("text packed integrity"));}
    scans.sort_unstable();lookups.sort_unstable();
    let pct=|v:&Vec<u128>,p|v[(v.len()*p as usize).div_ceil(100)-1] as f64/1000.;
    println!("records={n} page_size=4096 encrypted=true exact_queries=64 verified={verified} hash_buckets={} index_entries={} sorted_insert_s={insertion:.6} index_build_s={build:.6} check_s={check:.6} pre_index_physical_bytes={pre} indexed_physical_bytes={indexed} packed_physical_bytes={} compact_s={compact_s:.6} scan_p50_us={:.3} scan_p95_us={:.3} hash_p50_us={:.3} hash_p95_us={:.3} plan={plan}",descriptor.distinct_values,descriptor.entries,report.destination_physical_bytes,pct(&scans,50),pct(&scans,95),pct(&lookups,50),pct(&lookups,95));
    Ok(())
}
