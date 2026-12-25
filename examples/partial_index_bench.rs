//! Exact eligible subset plus full index, encrypted same workload, measured physical deltas.
use atomdb::{Error,Result,relational::{RelDb,Row,Schema,Type,Column,Value},sql::{execute_prepared,execute_script,Event}};
use std::time::Instant;
fn main()->Result<()>{
    let n=std::env::args().nth(1).and_then(|x|x.parse().ok()).unwrap_or(100_000u64);
    if n<100||n>10_000_000{return Err(Error::Invalid("record count 100..10M"));}
    let d=tempfile::tempdir()?;let p=d.path().join("partial.atomdb");let mut pw=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *pw).map_err(|_|Error::Invalid("RNG"))?;
    let mut db=RelDb::create_encrypted(&p,4096,&*pw,None)?;
    let start=Instant::now();let mut tx=db.transaction()?;tx.create_table("t",Schema{columns:vec![Column{name:"n".into(),data_type:Type::Unsigned,nullable:false},Column{name:"active".into(),data_type:Type::Boolean,nullable:false}]})?;
    tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![Value::Unsigned(id),Value::Boolean(id%10==0)]})))?;tx.commit()?;
    let insert_s=start.elapsed().as_secs_f64();let pre=db.stats()?.physical_file_bytes;
    let start=Instant::now();execute_script(&mut db,"CREATE UNIQUE INDEX ix_partial ON t(n) WHERE active=true",|_|Ok(()))?;
    let partial_s=start.elapsed().as_secs_f64();let partial_bytes=db.stats()?.physical_file_bytes;
    let start=Instant::now();execute_script(&mut db,"CREATE UNIQUE INDEX ix_full ON t(n)",|_|Ok(()))?;
    let full_s=start.elapsed().as_secs_f64();let full_bytes=db.stats()?.physical_file_bytes;
    drop(db);let mut db=RelDb::open_encrypted(&p,&*pw,None)?;let start=Instant::now();if db.check()?.1!=n{return Err(Error::Corrupt("partial map count"));}
    let check=start.elapsed().as_secs_f64();let t=db.table("t")?;let entries=t.indexes.iter().find(|i|i.name=="ix_partial").unwrap().entries;
    if entries!=n.div_ceil(10){return Err(Error::Corrupt("partial eligible count mismatch"));}
    let mut partial_times=vec![];let mut full_times=vec![];let mut state=0xabcdef123456789u64;
    for _ in 0..64{
        state^=state<<13;state^=state>>7;state^=state<<17;
        let id=(state%(n/10))*10;let start=Instant::now();let mut r=vec![];
        execute_prepared(&mut db,"SELECT id FROM t WHERE n=? AND active=?",&[Value::Unsigned(id),Value::Boolean(true)],|e|{if let Event::Row(v)=e{r.push(v);}Ok(())})?;partial_times.push(start.elapsed().as_nanos());
        if r!=vec![vec![Value::Unsigned(id)]]{return Err(Error::Corrupt("partial reference mismatch"));}
        let start=Instant::now();let mut r=vec![];
        execute_prepared(&mut db,"SELECT id FROM t WHERE n=?",&[Value::Unsigned(id+1)],|e|{if let Event::Row(v)=e{r.push(v);}Ok(())})?;full_times.push(start.elapsed().as_nanos());
        if r!=vec![vec![Value::Unsigned(id+1)]]{return Err(Error::Corrupt("full reference mismatch"));}
        let mut r=vec![];execute_prepared(&mut db,"SELECT id FROM t WHERE n=? AND active=?",&[Value::Unsigned(id+1),Value::Boolean(true)],|e|{if let Event::Row(v)=e{r.push(v);}Ok(())})?;
        if !r.is_empty(){return Err(Error::Corrupt("ineligible partial result"));}
    }
    let mut plan=String::new();execute_script(&mut db,"EXPLAIN SELECT id FROM t WHERE n=0 AND active=true",|e|{if let Event::Row(v)=e{if let Some(Value::Text(s))=v.first(){plan=s.clone();}}Ok(())})?;
    partial_times.sort_unstable();full_times.sort_unstable();let pct=|a:&Vec<u128>|a[(a.len()*95).div_ceil(100)-1]as f64/1000.;
    println!("rows={n} eligible={entries} full_entries={n} exact_queries=192 encrypted=true page_size=4096 insert_s={insert_s:.6} partial_build_s={partial_s:.6} full_build_s={full_s:.6} check_s={check:.6} pre_bytes={pre} partial_bytes={partial_bytes} full_bytes={full_bytes} partial_delta={} full_delta={} partial_p95_us={:.3} full_p95_us={:.3} plan={plan}",partial_bytes-pre,full_bytes-partial_bytes,pct(&partial_times),pct(&full_times));
    Ok(())
}
