use atomdb::{Result,Error,relational::{RelDb,Schema,Column,Type,Value,Row},sql,compact};
use std::time::Instant;
fn main()->Result<()>{
 let n=std::env::args().nth(1).and_then(|v|v.parse::<u64>().ok()).unwrap_or(100000);
 if !(100..=10_000_000).contains(&n){return Err(Error::Invalid("record count 100..10M"));}
 let d=tempfile::tempdir()?;let mut pass=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *pass).map_err(|_|Error::Invalid("RNG"))?;
 let mut db=RelDb::create_encrypted(d.path().join("drop.atomdb"),4096,&*pass,None)?;
 let mut tx=db.transaction()?;let schema=Schema{columns:vec![Column{name:"data".into(),data_type:Type::Unsigned,nullable:false}]};
 tx.create_table("keep",schema.clone())?;tx.insert("keep",Row{id:1,values:vec![Value::Unsigned(19)]})?;
 let old_id=tx.create_table("discard",schema.clone())?;tx.bulk_insert_sorted("discard",(0..n).map(|id|Ok(Row{id,values:vec![Value::Unsigned(id%1024)]})))?;
 tx.create_index("ix","discard","data")?;tx.commit()?;
 if db.check()? != (2,n+1){return Err(Error::Corrupt("initial rows"));}
 let before=db.stats()?.physical_file_bytes;
 let start=Instant::now();sql::execute_script(&mut db,"DROP TABLE discard RESTRICT",|_|Ok(()))?;let elapsed=start.elapsed().as_secs_f64();let after=db.stats()?.physical_file_bytes;
 if db.check()? != (1,1)||db.stats()?.record_count!=1||db.get("keep",1)?.ok_or(Error::Corrupt("missing kept row"))?.values!=vec![Value::Unsigned(19)]{return Err(Error::Corrupt("drop integrity"));}
 let path=d.path().join("packed.atomdb");let start=Instant::now();compact::encrypted_relational(&mut db,&path,&*pass,None)?;let pack=start.elapsed().as_secs_f64();let mut out=RelDb::open_encrypted(&path,&*pass,None)?;let packed=out.stats()?.physical_file_bytes;
 if out.check()? != (1,1)||out.get("keep",1)?.ok_or(Error::Corrupt("missing kept row"))?.values!=vec![Value::Unsigned(19)]{return Err(Error::Corrupt("packed data"));}
 let mut tx=out.transaction()?;if tx.create_table("next_table",schema)?<=old_id{return Err(Error::Corrupt("table ID reused"));}tx.rollback();
 println!("dropped_rows={n} kept_rows=1 exact=true encrypted=true drop_commit_s={elapsed:.6} compact_s={pack:.6} before_bytes={before} after_bytes={after} packed_bytes={packed}");
 Ok(())
}
