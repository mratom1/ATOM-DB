use atomdb::{Result,Error,relational::{RelDb,Value,Schema,Type,Column,Row},sql::{self,Event}};
use std::time::Instant;
fn main()->Result<()>{
 let n=std::env::args().nth(1).and_then(|v|v.parse::<u64>().ok()).unwrap_or(100000);
 if !(100..=10_000_000).contains(&n){return Err(Error::Invalid("row count"));}
 let d=tempfile::tempdir()?;let mut pass=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *pass).map_err(|_|Error::Invalid("RNG"))?;
 let mut db=RelDb::create_encrypted(d.path().join("uuid.atomdb"),4096,&*pass,None)?;
 // bijective u128 transform, deterministic synthetic unique keys, not random UUID generation.
 let uid=|id:u64|Value::Uuid((id as u128).wrapping_mul(0x9e3779b97f4a7c15u128).to_be_bytes());
 let mut tx=db.transaction()?;tx.create_table("t",Schema{columns:vec![Column{name:"uid".into(),data_type:Type::Uuid,nullable:false}]})?;
 let start=Instant::now();tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![uid(id)]})))?;tx.commit()?;let insert=start.elapsed().as_secs_f64();let before=db.stats()?.physical_file_bytes;
 let samples=(0..32).map(|i|i*n/32).collect::<Vec<_>>();
 let timed=|db:&mut RelDb|->Result<f64>{let mut times=vec![];for id in &samples{
  let start=Instant::now();let mut found=vec![];sql::execute_prepared(db,"SELECT id FROM t WHERE uid=?",&[uid(*id)],|e|{if let Event::Row(r)=e{found.push(r);}Ok(())})?;
  if found!=vec![vec![Value::Unsigned(*id)]]{return Err(Error::Corrupt("UUID query mismatch"));}
  times.push(start.elapsed().as_secs_f64()*1000.);
 }times.sort_by(|a,b|a.total_cmp(b));Ok(times[30])};
 let scan=timed(&mut db)?;let start=Instant::now();sql::execute_script(&mut db,"CREATE UNIQUE INDEX ix ON t(uid)",|_|Ok(()))?;let build=start.elapsed().as_secs_f64();let indexed=timed(&mut db)?;
 let mut seen=0;db.scan("t",0,u64::MAX,|r|{if r.id!=seen||r.values!=vec![uid(seen)]{return Err(Error::Corrupt("UUID row mismatch"));}seen+=1;Ok(true)})?;
 let start=Instant::now();if seen!=n||db.check()? !=(1,n){return Err(Error::Corrupt("UUID integrity"));}let verify=start.elapsed().as_secs_f64();
 println!("rows={n} exact={seen} encrypted=true queries=32 insert_s={insert:.6} index_build_s={build:.6} scan_p95_ms={scan:.6} index_p95_ms={indexed:.6} check_s={verify:.6} before_bytes={before} after_bytes={}",db.stats()?.physical_file_bytes);
 Ok(())
}
