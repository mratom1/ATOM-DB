//! Encrypted exact Unicode token membership versus unindexed scans.
use atomdb::{Error,Result,relational::{RelDb,Row,Schema,Type,Column,Value},sql::{execute_prepared,execute_script,Event}};
use std::time::Instant;
fn sample(db:&mut RelDb,n:u64)->Result<(Vec<u128>,String)>{
    let mut plan=String::new();execute_script(db,"EXPLAIN SELECT id FROM t WHERE body MATCH 'term0'",|e|{if let Event::Row(r)=e{if let Some(Value::Text(s))=r.first(){plan=s.clone();}}Ok(())})?;
    let mut times=vec![];
    for i in 0..16{let id=(i*7919)%n;let start=Instant::now();let mut hits=vec![];
        execute_prepared(db,"SELECT id FROM t WHERE body MATCH ?",&[Value::Text(format!("term{id}"))],|e|{if let Event::Row(r)=e{hits.push(r);}Ok(())})?;
        times.push(start.elapsed().as_nanos());if hits!=vec![vec![Value::Unsigned(id)]]{return Err(Error::Corrupt("fulltext reference mismatch"));}
    }
    times.sort_unstable();Ok((times,plan))
}
fn main()->Result<()>{
    let n=std::env::args().nth(1).and_then(|s|s.parse().ok()).unwrap_or(100_000u64);
    if !(100..=10_000_000).contains(&n){return Err(Error::Invalid("100..10M rows"));}
    let d=tempfile::tempdir()?;let p=d.path().join("text.atomdb");let mut pw=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *pw).map_err(|_|Error::Invalid("RNG"))?;
    let mut db=RelDb::create_encrypted(&p,4096,&*pw,None)?;let start=Instant::now();let mut tx=db.transaction()?;
    tx.create_table("t",Schema{columns:vec![Column{name:"body".into(),data_type:Type::Text,nullable:false}]})?;
    tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![Value::Text(format!("မြန်မာ term{id} category{}",id%128))]})))?;tx.commit()?;
    let insert=start.elapsed().as_secs_f64();let pre=db.stats()?.physical_file_bytes;
    let (scan,scan_plan)=sample(&mut db,n)?;
    let start=Instant::now();execute_script(&mut db,"CREATE FULLTEXT INDEX ix ON t(body)",|_|Ok(()))?;let build=start.elapsed().as_secs_f64();let indexed=db.stats()?.physical_file_bytes;
    drop(db);let mut db=RelDb::open_encrypted(&p,&*pw,None)?;
    let (hash,hash_plan)=sample(&mut db,n)?;
    let start=Instant::now();let mut hits=0u64;db.scan_fulltext_match("t","body","မြန်မာ",|row|{if row.id!=hits{return Err(Error::Corrupt("hot posting mismatch"));}hits+=1;Ok(true)})?;let hot=start.elapsed().as_secs_f64();if hits!=n{return Err(Error::Corrupt("hot posting count"));}
    let start=Instant::now();if db.check()?.1!=n{return Err(Error::Corrupt("integrity count"));}let check=start.elapsed().as_secs_f64();
    let pct=|v:&Vec<u128>,p:usize|v[(v.len()*p).div_ceil(100)-1]as f64/1000.;
    println!("rows={n} exact_queries_each=16 hot_matches={hits} encrypted=true page_size=4096 insert_s={insert:.6} build_s={build:.6} check_s={check:.6} hot_s={hot:.6} pre_bytes={pre} indexed_bytes={indexed} scan_p50_us={:.3} scan_p95_us={:.3} hash_p50_us={:.3} hash_p95_us={:.3} scan_plan={scan_plan} indexed_plan={hash_plan}",pct(&scan,50),pct(&scan,95),pct(&hash,50),pct(&hash,95));
    Ok(())
}
