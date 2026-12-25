//! Actual encrypted external ORDER BY/DISTINCT, streamed comparison to exact reference.
use atomdb::{Error,Result,relational::{RelDb,Row,Schema,Type,Column,Value},sql::{execute_script,Event}};
use std::time::Instant;
fn word(id:u64)->String{format!("{:04} မြန်မာ စကားလုံး",id%1024)}
fn main()->Result<()>{
    let n=std::env::args().nth(1).and_then(|x|x.parse().ok()).unwrap_or(100_000u64);
    if n<1024||n>10_000_000{return Err(Error::Invalid("record count 1024..10M"));}
    let d=tempfile::tempdir()?;let path=d.path().join("sort.atomdb");let mut pw=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *pw).map_err(|_|Error::Invalid("RNG"))?;
    let mut db=RelDb::create_encrypted(&path,4096,&*pw,None)?;
    let start=Instant::now();let mut tx=db.transaction()?;
    tx.create_table("t",Schema{columns:vec![Column{name:"v".into(),data_type:Type::Unsigned,nullable:false},Column{name:"word".into(),data_type:Type::Text,nullable:false}]})?;
    tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![Value::Unsigned(n-id),Value::Text(word(id))]})))?;tx.commit()?;
    let insertion=start.elapsed().as_secs_f64();let physical=db.stats()?.physical_file_bytes;
    drop(db);let mut db=RelDb::open_encrypted(&path,&*pw,None)?;
    let start=Instant::now();let mut verified=0u64;
    execute_script(&mut db,"SELECT id,v,word FROM t ORDER BY v DESC",|e|{
        if let Event::Row(r)=e{
            if verified>=n||r!=vec![Value::Unsigned(verified),Value::Unsigned(n-verified),Value::Text(word(verified))]{return Err(Error::Corrupt("sort reference mismatch"));}
            verified+=1;
        }Ok(())
    })?;
    let sort_s=start.elapsed().as_secs_f64();if verified!=n{return Err(Error::Corrupt("sort count mismatch"));}
    let start=Instant::now();let mut distinct=0u64;
    execute_script(&mut db,"SELECT DISTINCT word FROM t ORDER BY word DESC",|e|{
        if let Event::Row(r)=e{
            if distinct>=1024||r!=vec![Value::Text(word(1023-distinct))]{return Err(Error::Corrupt("distinct reference mismatch"));}
            distinct+=1;
        }Ok(())
    })?;
    let distinct_s=start.elapsed().as_secs_f64();if distinct!=1024{return Err(Error::Corrupt("distinct count mismatch"));}
    let mut plan=String::new();execute_script(&mut db,"EXPLAIN SELECT DISTINCT word FROM t ORDER BY word DESC",|e|{if let Event::Row(r)=e{if let Some(Value::Text(s))=r.first(){plan=s.clone();}}Ok(())})?;
    println!("records={n} verified_sorted={verified} verified_distinct={distinct} encrypted=true page_size=4096 insert_s={insertion:.6} order_by_s={sort_s:.6} distinct_s={distinct_s:.6} physical_bytes={physical} plan={plan}");
    Ok(())
}
