use atomdb::{Result,Error,relational::{RelDb,Value,Schema,Type,Column,Row,Decimal},sql::{self,Event}};
use std::time::Instant;
fn main()->Result<()>{
 let n=std::env::args().nth(1).and_then(|v|v.parse::<u64>().ok()).unwrap_or(100000);
 if !(100..=10_000_000).contains(&n){return Err(Error::Invalid("row count"));}
 let d=tempfile::tempdir()?;let mut pass=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *pass).map_err(|_|Error::Invalid("RNG"))?;
 let mut db=RelDb::create_encrypted(d.path().join("decimal.atomdb"),4096,&*pass,None)?;
 let value=|id:u64|Value::Decimal(Decimal::new(id as i128*100+1,2).unwrap());
 let mut tx=db.transaction()?;tx.create_table("t",Schema{columns:vec![Column{name:"amount".into(),data_type:Type::Decimal,nullable:false}]})?;
 let start=Instant::now();tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![value(id)]})))?;tx.commit()?;let insert=start.elapsed().as_secs_f64();let before=db.stats()?.physical_file_bytes;
 let ids=(0..32).map(|i|i*n/32).collect::<Vec<_>>();
 let timed=|db:&mut RelDb|->Result<f64>{let mut times=vec![];for id in &ids{
  let start=Instant::now();let mut found=vec![];sql::execute_prepared(db,"SELECT id FROM t WHERE amount=?",&[value(*id)],|e|{if let Event::Row(r)=e{found.push(r);}Ok(())})?;
  if found!=vec![vec![Value::Unsigned(*id)]]{return Err(Error::Corrupt("decimal query mismatch"));}
  times.push(start.elapsed().as_secs_f64()*1000.);
 }times.sort_by(|a,b|a.total_cmp(b));Ok(times[30])};
 let scan=timed(&mut db)?;let start=Instant::now();sql::execute_script(&mut db,"CREATE UNIQUE INDEX ix ON t(amount)",|_|Ok(()))?;let build=start.elapsed().as_secs_f64();let indexed=timed(&mut db)?;
 let start=Instant::now();let mut range=vec![];sql::execute_prepared(&mut db,"SELECT COUNT(*) FROM t WHERE amount>=?",&[value(n/2)],|e|{if let Event::Row(v)=e{range.push(v);}Ok(())})?;if range!=vec![vec![Value::Unsigned(n-n/2)]]{return Err(Error::Corrupt("decimal range mismatch"));}let range_s=start.elapsed().as_secs_f64();
 let start=Instant::now();let mut aggregates=vec![];sql::execute_script(&mut db,"SELECT SUM(amount), AVG(amount) FROM t",|e|{if let Event::Row(v)=e{aggregates.push(v);}Ok(())})?;
 let n128=i128::from(n);let sum=Decimal::new(n128*(n128-1)/2*100+n128,2)?;let avg=Decimal::new((n128-1)*50+1,2)?;
 if aggregates!=vec![vec![Value::Decimal(sum),Value::Decimal(avg)]]{return Err(Error::Corrupt("decimal sum/avg mismatch"));}
 let aggregate_s=start.elapsed().as_secs_f64();
 let mut seen=0;db.scan("t",0,u64::MAX,|r|{if r.id!=seen||r.values!=vec![value(seen)]{return Err(Error::Corrupt("decimal row mismatch"));}seen+=1;Ok(true)})?;
 let start=Instant::now();if seen!=n||db.check()? !=(1,n){return Err(Error::Corrupt("decimal integrity"));}let verify=start.elapsed().as_secs_f64();
 println!("rows={n} exact={seen} encrypted=true queries=32 insert_s={insert:.6} index_build_s={build:.6} scan_p95_ms={scan:.6} index_p95_ms={indexed:.6} range_scan_s={range_s:.6} sum_avg_exact_s={aggregate_s:.6} check_s={verify:.6} before_bytes={before} after_bytes={}",db.stats()?.physical_file_bytes);
 Ok(())
}
