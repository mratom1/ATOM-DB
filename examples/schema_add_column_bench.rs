use atomdb::{Result,Error,relational::{RelDb,Schema,Column,Type,Value,Row},sql};
use std::time::Instant;
fn main()->Result<()>{
 let n=std::env::args().nth(1).and_then(|v|v.parse::<u64>().ok()).unwrap_or(100000);
 if !(100..=10_000_000).contains(&n){return Err(Error::Invalid("record count 100..10M"));}
 let d=tempfile::tempdir()?;let mut pass=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *pass).map_err(|_|Error::Invalid("RNG"))?;
 let mut db=RelDb::create_encrypted(d.path().join("add.atomdb"),4096,&*pass,None)?;
 let mut tx=db.transaction()?;tx.create_table("t",Schema{columns:vec![Column{name:"data".into(),data_type:Type::Unsigned,nullable:false}]})?;
 tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![Value::Unsigned(id%1024)]})))?;
 tx.create_index("ix","t","data")?;tx.commit()?;
 let old=db.table("t")?;let before=db.stats()?.physical_file_bytes;let start=Instant::now();
 sql::execute_script(&mut db,"ALTER TABLE t ADD COLUMN extra UNSIGNED NOT NULL DEFAULT 77 CHECK(extra>=1)",|_|Ok(()))?;
 let elapsed=start.elapsed().as_secs_f64();let after=db.stats()?.physical_file_bytes;let new=db.table("t")?;
 if new.id!=old.id||new.indexes!=old.indexes||new.rows!=n{return Err(Error::Corrupt("metadata mismatch"));}
 let mut seen=0;db.scan("t",0,u64::MAX,|r|{if r.id!=seen||r.values!=vec![Value::Unsigned(seen%1024),Value::Unsigned(77)]{return Err(Error::Corrupt("migration row mismatch"));}seen+=1;Ok(true)})?;
 if seen!=n||db.check()? != (1,n){return Err(Error::Corrupt("migration integrity mismatch"));}
 println!("rows={n} exact={seen} encrypted=true id_preserved=true indexes_preserved=true add_commit_s={elapsed:.6} before_bytes={before} after_bytes={after} delta_bytes={}",after.checked_sub(before).ok_or(Error::Corrupt("file size decreased"))?);
 Ok(())
}
