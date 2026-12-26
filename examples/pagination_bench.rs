use atomdb::{Result,Error,relational::{RelDb,Value,Schema,Type,Column,Row},sql::{self,Event}};
use std::time::Instant;
fn main()->Result<()>{
 let n=std::env::args().nth(1).and_then(|v|v.parse::<u64>().ok()).unwrap_or(100000);
 if !(1000..=10_000_000).contains(&n){return Err(Error::Invalid("row count"));}
 let d=tempfile::tempdir()?;let mut pass=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *pass).map_err(|_|Error::Invalid("RNG"))?;
 let mut db=RelDb::create_encrypted(d.path().join("paging.atomdb"),4096,&*pass,None)?;
 let mut tx=db.transaction()?;tx.create_table("t",Schema{columns:vec![Column{name:"v".into(),data_type:Type::Unsigned,nullable:false}]})?;
 tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![Value::Unsigned(id*3)]})))?;tx.commit()?;
 let expected=|id:u64|vec![Value::Unsigned(id),Value::Unsigned(id*3)];
 let start=n-1000;
 let measure=|db:&mut RelDb,q:&str,p:&[Value]|->Result<f64>{
    let mut times=vec![];
    let prepared=sql::PreparedStatement::prepare(q)?;
    for _ in 0..32{let t=Instant::now();let mut seen=0;
       prepared.execute(db,p,|e|{if let Event::Row(v)=e{if v!=expected(start+seen){return Err(Error::Corrupt("page output mismatch"));}seen+=1;}Ok(())})?;
       if seen!=100{return Err(Error::Corrupt("page count mismatch"));}times.push(t.elapsed().as_secs_f64()*1000.);
    }
    times.sort_by(|a,b|a.total_cmp(b));Ok(times[30])
 };
 let offset=measure(&mut db,"SELECT id,v FROM t ORDER BY id LIMIT 100 OFFSET ?",&[Value::Unsigned(start)])?;
 let keyset=measure(&mut db,"SELECT id,v FROM t WHERE id>=? ORDER BY id LIMIT 100",&[Value::Unsigned(start)])?;
 let mut seen=0;db.scan("t",0,u64::MAX,|r|{if r.id!=seen||r.values!=vec![Value::Unsigned(seen*3)]{return Err(Error::Corrupt("row integrity"));}seen+=1;Ok(true)})?;
 if seen!=n||db.check()? !=(1,n){return Err(Error::Corrupt("table integrity"));}
 println!("rows={n} exact={seen} page_start={start} page_rows=100 samples=32 offset_p95_ms={offset:.6} keyset_p95_ms={keyset:.6} file_bytes={}",db.stats()?.physical_file_bytes);
 Ok(())
}
