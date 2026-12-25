//! Encrypted composite exact equality compared against independent forced scans.
use atomdb::{Error,Result,relational::{RelDb,Row,Schema,Type,Column,Value},sql::{execute_prepared,execute_script,Event}};
use std::time::Instant;
fn word(i:u64)->String{format!("မြန်မာ စကား {:04}",i%1024)}
fn main()->Result<()>{
    let n=std::env::args().nth(1).and_then(|x|x.parse().ok()).unwrap_or(100_000u64);
    if n<1024||n>10_000_000{return Err(Error::Invalid("record count 1024..10M"));}
    let d=tempfile::tempdir()?;let p=d.path().join("composite.atomdb");let mut key=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *key).map_err(|_|Error::Invalid("RNG"))?;
    let mut db=RelDb::create_encrypted(&p,4096,&*key,None)?;
    let start=Instant::now();let mut t=db.transaction()?;
    t.create_table("t",Schema{columns:vec![Column{name:"word".into(),data_type:Type::Text,nullable:false},Column{name:"n".into(),data_type:Type::Unsigned,nullable:false}]})?;
    t.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![Value::Text(word(id)),Value::Unsigned(id/1024)]})))?;t.commit()?;
    let insert_s=start.elapsed().as_secs_f64();let before=db.stats()?.physical_file_bytes;
    let start=Instant::now();execute_script(&mut db,"CREATE UNIQUE INDEX ix_tuple ON t(word,n)",|_|Ok(()))?;let build_s=start.elapsed().as_secs_f64();let after=db.stats()?.physical_file_bytes;
    drop(db);let mut db=RelDb::open_encrypted(&p,&*key,None)?;
    let start=Instant::now();if db.check()?.1!=n{return Err(Error::Corrupt("composite map count"));}let check_s=start.elapsed().as_secs_f64();
    let mut scans=vec![];let mut indexed=vec![];let mut state=0x123456789abcdefu64;
    for _ in 0..32{
        state^=state<<13;state^=state>>7;state^=state<<17;let id=state%n;
        let values=[Value::Text(word(id)),Value::Unsigned(id/1024)];let start=Instant::now();let mut ref_id=None;
        db.scan("t",0,u64::MAX,|r|{if r.values==values{ref_id=Some(r.id);Ok(false)}else{Ok(true)}})?;scans.push(start.elapsed().as_nanos());
        let start=Instant::now();let mut ids=vec![];execute_prepared(&mut db,"SELECT id FROM t WHERE n=? AND word=?",&[values[1].clone(),values[0].clone()],|e|{if let Event::Row(r)=e{ids.push(r);}Ok(())})?;indexed.push(start.elapsed().as_nanos());
        if ref_id!=Some(id)||ids!=vec![vec![Value::Unsigned(id)]]{return Err(Error::Corrupt("composite equality mismatch"));}
    }
    let mut plan=String::new();execute_script(&mut db,"EXPLAIN SELECT id FROM t WHERE word='fixture' AND n=0",|e|{if let Event::Row(r)=e{if let Some(Value::Text(s))=r.first(){plan=s.clone();}}Ok(())})?;
    scans.sort_unstable();indexed.sort_unstable();let pct=|a:&Vec<u128>,p:usize|a[(a.len()*p).div_ceil(100)-1]as f64/1000.;
    println!("records={n} verified={n} exact_queries=32 encrypted=true page_size=4096 insert_s={insert_s:.6} build_s={build_s:.6} check_s={check_s:.6} pre_bytes={before} indexed_bytes={after} scan_p50_us={:.3} scan_p95_us={:.3} composite_p50_us={:.3} composite_p95_us={:.3} plan={plan}",pct(&scans,50),pct(&scans,95),pct(&indexed,50),pct(&indexed,95));
    Ok(())
}
