//! Same encrypted projection before/after actual index-only covering index.
use atomdb::{Error,Result,relational::{RelDb,Row,Schema,Type,Column,Value},sql::{execute_prepared,execute_script,Event}};
use std::time::Instant;
fn word(i:u64)->String{format!("မြန်မာ {i}")}
fn sample(db:&mut RelDb,ids:&[u64])->Result<(Vec<u128>,u64,String)>{
    let mut plan=String::new();execute_script(db,"EXPLAIN SELECT id,n,word,active FROM t WHERE n=0",|e|{if let Event::Row(r)=e{if let Some(Value::Text(s))=r.first(){plan=s.clone();}}Ok(())})?;
    let before=db.stats()?;let mut times=vec![];
    for id in ids{
        let start=Instant::now();let mut result=vec![];
        execute_prepared(db,"SELECT id,n,word,active FROM t WHERE n=?",&[Value::Unsigned(*id)],|e|{if let Event::Row(r)=e{result.push(r);}Ok(())})?;
        times.push(start.elapsed().as_nanos());
        if result!=vec![vec![Value::Unsigned(*id),Value::Unsigned(*id),Value::Text(word(*id)),Value::Boolean(id%2==0)]]{return Err(Error::Corrupt("cover projection reference mismatch"));}
    }
    let after=db.stats()?;let requests=after.cache_hits.checked_sub(before.cache_hits).and_then(|x|x.checked_add(after.cache_misses.checked_sub(before.cache_misses)?)).ok_or(Error::Corrupt("cache counter delta"))?;
    times.sort_unstable();Ok((times,requests,plan))
}
fn main()->Result<()>{
    let n=std::env::args().nth(1).and_then(|x|x.parse().ok()).unwrap_or(100_000u64);
    if n<100||n>10_000_000{return Err(Error::Invalid("record count 100..10M"));}
    let d=tempfile::tempdir()?;let p=d.path().join("cover.atomdb");let mut pw=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *pw).map_err(|_|Error::Invalid("RNG"))?;
    let mut db=RelDb::create_encrypted(&p,4096,&*pw,None)?;let start=Instant::now();let mut tx=db.transaction()?;
    tx.create_table("t",Schema{columns:vec![Column{name:"n".into(),data_type:Type::Unsigned,nullable:false},Column{name:"word".into(),data_type:Type::Text,nullable:false},Column{name:"active".into(),data_type:Type::Boolean,nullable:false},Column{name:"extra".into(),data_type:Type::Text,nullable:false}]})?;
    tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![Value::Unsigned(id),Value::Text(word(id)),Value::Boolean(id%2==0),Value::Text("uncovered payload".repeat(4))]})))?;tx.commit()?;
    let insertion=start.elapsed().as_secs_f64();let pre=db.stats()?.physical_file_bytes;
    let start=Instant::now();execute_script(&mut db,"CREATE UNIQUE INDEX ix_full ON t(n)",|_|Ok(()))?;let full_s=start.elapsed().as_secs_f64();let full_bytes=db.stats()?.physical_file_bytes;
    let mut seed=0x123ac908aa7ee02u64;let ids=(0..128).map(|_|{seed^=seed<<13;seed^=seed>>7;seed^=seed<<17;seed%n}).collect::<Vec<_>>();
    drop(db);let mut db=RelDb::open_encrypted(&p,&*pw,None)?;let(before,full_reads,full_plan)=sample(&mut db,&ids)?;
    let start=Instant::now();execute_script(&mut db,"CREATE UNIQUE INDEX ix_cover ON t(n) INCLUDE(word,active)",|_|Ok(()))?;let cover_s=start.elapsed().as_secs_f64();let cover_bytes=db.stats()?.physical_file_bytes;
    drop(db);let mut db=RelDb::open_encrypted(&p,&*pw,None)?;let(after,cover_reads,cover_plan)=sample(&mut db,&ids)?;
    let start=Instant::now();if db.check()?.1!=n{return Err(Error::Corrupt("cover integrity count"));}let check=start.elapsed().as_secs_f64();
    let pct=|v:&Vec<u128>,p:usize|v[(v.len()*p).div_ceil(100)-1]as f64/1000.;
    println!("rows={n} exact_queries_each=128 encrypted=true page_size=4096 insert_s={insertion:.6} full_build_s={full_s:.6} cover_build_s={cover_s:.6} check_s={check:.6} pre_bytes={pre} full_bytes={full_bytes} cover_bytes={cover_bytes} full_page_requests={full_reads} cover_page_requests={cover_reads} full_p50_us={:.3} full_p95_us={:.3} cover_p50_us={:.3} cover_p95_us={:.3} full_plan={full_plan} cover_plan={cover_plan}",pct(&before,50),pct(&before,95),pct(&after,50),pct(&after,95));
    Ok(())
}
