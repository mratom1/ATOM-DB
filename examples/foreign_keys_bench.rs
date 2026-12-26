use atomdb::{Result,Error,relational::{RelDb,Schema,Column,Type,Value,Row,TableConstraints},sql};
use std::time::Instant;
fn main()->Result<()>{
 let n=std::env::args().nth(1).and_then(|s|s.parse().ok()).unwrap_or(100_000u64);if !(100..=10_000_000).contains(&n){return Err(Error::Invalid("100..10M"));}
 let d=tempfile::tempdir()?;let mut p=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *p).map_err(|_|Error::Invalid("RNG"))?;
 let mut db=RelDb::create_encrypted(d.path().join("f.atomdb"),4096,&*p,None)?;
 let mut tx=db.transaction()?;let schema=Schema{columns:vec![Column{name:"pid".into(),data_type:Type::Unsigned,nullable:false}]};tx.create_table("p",schema.clone())?;
 tx.bulk_insert_sorted("p",(0..1025).map(|id|Ok(Row{id,values:vec![Value::Unsigned(id)]})))?;tx.create_table_with_foreign_keys("c",schema,TableConstraints::default(),vec![(0,"p".into())])?;let start=Instant::now();tx.bulk_insert_sorted("c",(0..n).map(|id|Ok(Row{id,values:vec![Value::Unsigned(id%1024)]})))?;tx.commit()?;let insert=start.elapsed().as_secs_f64();
 let sample=|db:&mut RelDb|->Result<f64>{let start=Instant::now();let mut tx=db.transaction()?;if !tx.delete("p",1024)?{return Err(Error::Corrupt("missing sample row"));}drop(tx);Ok(start.elapsed().as_secs_f64())};
 let scan=sample(&mut db)?;let start=Instant::now();sql::execute_script(&mut db,"CREATE INDEX ix ON c(pid)",|_|Ok(()))?;let build=start.elapsed().as_secs_f64();let indexed=sample(&mut db)?;
 let start=Instant::now();if db.check()? != (2,n+1025){return Err(Error::Corrupt("count"));}let check=start.elapsed().as_secs_f64();let mut seen=0;db.scan("c",0,u64::MAX,|r|{if r.id!=seen||r.values!=vec![Value::Unsigned(seen%1024)]{return Err(Error::Corrupt("reference mismatch"));}seen+=1;Ok(true)})?;
 if seen!=n{return Err(Error::Corrupt("row count"));}println!("rows={n} parent_rows=1025 exact_child_rows={seen} encrypted=true insert_s={insert:.6} build_s={build:.6} reverse_scan_s={scan:.6} reverse_indexed_s={indexed:.6} full_check_s={check:.6} physical_bytes={}",db.stats()?.physical_file_bytes);Ok(())
}
