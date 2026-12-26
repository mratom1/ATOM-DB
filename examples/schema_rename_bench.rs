use atomdb::{Result,Error,relational::{RelDb,Schema,Column,Type,Value,Row},sql};
use std::time::Instant;
fn main()->Result<()>{
 let n=std::env::args().nth(1).and_then(|v|v.parse::<u64>().ok()).unwrap_or(100000);
 if !(100..=10_000_000).contains(&n){return Err(Error::Invalid("record count 100..10M"));}
 let d=tempfile::tempdir()?;let mut pass=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *pass).map_err(|_|Error::Invalid("RNG"))?;
 let mut db=RelDb::create_encrypted(d.path().join("rename.atomdb"),4096,&*pass,None)?;
 let mut tx=db.transaction()?;tx.create_table("old",Schema{columns:vec![Column{name:"data".into(),data_type:Type::Unsigned,nullable:false}]})?;
 tx.bulk_insert_sorted("old",(0..n).map(|id|Ok(Row{id,values:vec![Value::Unsigned(id%1024)]})))?;
 tx.create_index("ix","old","data")?;tx.commit()?;
 let prior=db.table("old")?;let before=db.stats()?.physical_file_bytes;let start=Instant::now();
 sql::execute_script(&mut db,"ALTER TABLE old RENAME TO new_table; ALTER TABLE new_table RENAME COLUMN data TO payload",|_|Ok(()))?;
 let elapsed=start.elapsed().as_secs_f64();let after=db.stats()?.physical_file_bytes;let renamed=db.table("new_table")?;
 if renamed.id!=prior.id||renamed.indexes!=prior.indexes||renamed.rows!=n||renamed.retired_names!=vec!["old"]{return Err(Error::Corrupt("metadata mismatch"));}
 let mut seen=0;db.scan("new_table",0,u64::MAX,|r|{if r.id!=seen||r.values!=vec![Value::Unsigned(seen%1024)]{return Err(Error::Corrupt("rename row mismatch"));}seen+=1;Ok(true)})?;
 if seen!=n||db.check()? != (1,n){return Err(Error::Corrupt("rename integrity mismatch"));}
 println!("rows={n} exact={seen} encrypted=true id_preserved=true indexes_preserved=true rename_commit_s={elapsed:.6} before_bytes={before} after_bytes={after} delta_bytes={}",after.checked_sub(before).ok_or(Error::Corrupt("file size decreased"))?);
 Ok(())
}
