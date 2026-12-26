use atomdb::{Result,Error,relational::{RelDb,Value,Schema,Type,Column,Row,Date,Time,Timestamp},sql::{self,Event}};
use std::time::Instant;
fn main()->Result<()>{
 let n=std::env::args().nth(1).and_then(|v|v.parse::<u64>().ok()).unwrap_or(100000);
 if !(100..=10_000_000).contains(&n){return Err(Error::Invalid("row count"));}
 let d=tempfile::tempdir()?;let mut pass=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *pass).map_err(|_|Error::Invalid("RNG"))?;
 let mut db=RelDb::create_encrypted(d.path().join("temporal.atomdb"),4096,&*pass,None)?;
 let stamp=|id:u64|Value::Timestamp(Timestamp::new((id as i64-n as i64/2)*1_000_000).unwrap());
 let value=|id:u64|vec![Value::Date(Date::new((id%366)as i32-183).unwrap()),Value::Time(Time::new(id*1000).unwrap()),stamp(id)];
 let mut tx=db.transaction()?;tx.create_table("t",Schema{columns:vec![Column{name:"day".into(),data_type:Type::Date,nullable:false},Column{name:"clock".into(),data_type:Type::Time,nullable:false},Column{name:"stamp".into(),data_type:Type::Timestamp,nullable:false}]})?;
 let start=Instant::now();tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:value(id)})))?;tx.commit()?;let insert=start.elapsed().as_secs_f64();let before=db.stats()?.physical_file_bytes;
 let ids=(0..32).map(|i|i*n/32).collect::<Vec<_>>();
 let timed=|db:&mut RelDb|->Result<f64>{let mut times=vec![];for id in &ids{
  let start=Instant::now();let mut found=vec![];sql::execute_prepared(db,"SELECT id FROM t WHERE stamp=?",&[stamp(*id)],|e|{if let Event::Row(r)=e{found.push(r);}Ok(())})?;
  if found!=vec![vec![Value::Unsigned(*id)]]{return Err(Error::Corrupt("timestamp query mismatch"));}times.push(start.elapsed().as_secs_f64()*1000.);
 }times.sort_by(|a,b|a.total_cmp(b));Ok(times[30])};
 let range=|db:&mut RelDb|->Result<f64>{let start=Instant::now();let mut seen=0u64;sql::execute_prepared(db,"SELECT id FROM t WHERE stamp>=? AND stamp<?",&[stamp(n/2),stamp(n/2+100)],|e|{if let Event::Row(r)=e{if r!=vec![Value::Unsigned(n/2+seen)]{return Err(Error::Corrupt("range row mismatch"));}seen+=1;}Ok(())})?;if seen!=100{return Err(Error::Corrupt("range count"));}Ok(start.elapsed().as_secs_f64())};
 let scan=timed(&mut db)?;let range_scan=range(&mut db)?;
 let start=Instant::now();sql::execute_script(&mut db,"CREATE UNIQUE INDEX ix_stamp ON t(stamp)",|_|Ok(()))?;let build=start.elapsed().as_secs_f64();let indexed=timed(&mut db)?;let range_index=range(&mut db)?;
 let mut seen=0;db.scan("t",0,u64::MAX,|r|{if r.id!=seen||r.values!=value(seen){return Err(Error::Corrupt("temporal row mismatch"));}seen+=1;Ok(true)})?;
 let start=Instant::now();if seen!=n||db.check()? !=(1,n){return Err(Error::Corrupt("temporal integrity"));}let check=start.elapsed().as_secs_f64();
 println!("rows={n} exact={seen} encrypted=true queries=32 insert_s={insert:.6} index_build_s={build:.6} scan_p95_ms={scan:.6} index_p95_ms={indexed:.6} range_scan_s={range_scan:.6} range_index_s={range_index:.6} check_s={check:.6} before_bytes={before} after_bytes={}",db.stats()?.physical_file_bytes);
 Ok(())
}
