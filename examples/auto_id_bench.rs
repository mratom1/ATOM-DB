use atomdb::{Result,Error,relational::{RelDb,Value},sql::{self,Event}};
use std::time::Instant;
fn main()->Result<()>{
 let n=std::env::args().nth(1).and_then(|v|v.parse::<u64>().ok()).unwrap_or(100000);
 if !(100..=10_000_000).contains(&n){return Err(Error::Invalid("row count"));}
 let d=tempfile::tempdir()?;let mut pass=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *pass).map_err(|_|Error::Invalid("RNG"))?;
 for mode in ["native-sorted","sql-batches"]{
  let path=d.path().join(format!("{mode}.atomdb"));let mut db=RelDb::create_encrypted(&path,4096,&*pass,None)?;
  sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY AUTOINCREMENT,v UNSIGNED NOT NULL)",|_|Ok(()))?;
  let start=Instant::now();
  if mode=="native-sorted"{
   let mut tx=db.transaction()?;let count=tx.bulk_insert_auto_sorted("t",(0..n).map(|i|Ok(vec![Value::Unsigned(i)])))?;if count!=n{return Err(Error::Corrupt("generated bulk count"));}tx.commit()?;
  }else{
   const BATCH:u64=1000;
   let mut done=0;
   while done<n{
    let count=(n-done).min(BATCH);
    let params=(done..done+count).map(Value::Unsigned).collect::<Vec<_>>();
    let query=format!("INSERT INTO t(v) VALUES {}",vec!["(?)";count as usize].join(","));
    let mut affected=0;sql::execute_prepared(&mut db,&query,&params,|e|{if let Event::Affected(v)=e{affected+=v;}Ok(())})?;
    if affected!=count{return Err(Error::Corrupt("generated SQL count"));}done+=count;
   }
  }
  let insert=start.elapsed().as_secs_f64();let mut seen=0;
  let check=Instant::now();db.scan("t",0,u64::MAX,|row|{if row.id!=seen+1||row.values!=vec![Value::Unsigned(seen)]{return Err(Error::Corrupt("generated ID/row mismatch"));}seen+=1;Ok(true)})?;
  if seen!=n||db.check()?!=(1,n)||db.table("t")?.auto_high_water!=Some(n){return Err(Error::Corrupt("generated ID integrity mismatch"));}
  let check=check.elapsed().as_secs_f64();
  let bytes=db.stats()?.physical_file_bytes;
  drop(db);let mut db=RelDb::open_encrypted(&path,&*pass,None)?;
  sql::execute_script(&mut db,&format!("DELETE FROM t WHERE id={n}; INSERT INTO t(v) VALUES(999)"),|_|Ok(()))?;
  if db.get("t",n+1)?.map(|r|r.values)!=Some(vec![Value::Unsigned(999)])||db.table("t")?.auto_high_water!=Some(n+1){return Err(Error::Corrupt("reopen sequence"));}db.check()?;
  println!("mode={mode} exact_rows={seen} encrypted=true insert_s={insert:.6} check_s={check:.6} bytes={bytes} through_id={n} reopen_next_id={}",n+1);
 }
 Ok(())
}
