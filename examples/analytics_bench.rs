//! Actual encrypted analytics versus independent exact reference over synthetic rows.
use atomdb::{Error,Result,relational::{RelDb,Row,Schema,Type,Column,Value},sql::{execute_script,Event}};
use std::time::Instant;
fn main()->Result<()>{
    let n=std::env::args().nth(1).and_then(|x|x.parse::<u64>().ok()).unwrap_or(100_000);
    if n<64||n>100_000_000{return Err(Error::Invalid("record count 64..100M"));}
    let d=tempfile::tempdir()?;let path=d.path().join("analytics.atomdb");
    let mut pw=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *pw).map_err(|_|Error::Invalid("RNG"))?;
    let mut db=RelDb::create_encrypted(&path,4096,&*pw,None)?;
    let mut tx=db.transaction()?;tx.create_table("t",Schema{columns:vec![Column{name:"grp".into(),data_type:Type::Unsigned,nullable:false},Column{name:"n".into(),data_type:Type::Integer,nullable:false}]})?;
    let mut counts=[0u64;64];let mut sums=[0i64;64];let mut min=[i64::MAX;64];let mut max=[i64::MIN;64];
    let start=Instant::now();tx.bulk_insert_sorted("t",(0..n).map(|i|{let g=(i%64)as usize;let v=(i%1001)as i64-500;counts[g]+=1;sums[g]+=v;min[g]=min[g].min(v);max[g]=max[g].max(v);Ok(Row{id:i,values:vec![Value::Unsigned(g as u64),Value::Integer(v)]})}))?;tx.commit()?;
    let insertion=start.elapsed().as_secs_f64();let physical=db.stats()?.physical_file_bytes;
    drop(db);let mut db=RelDb::open_encrypted(&path,&*pw,None)?;
    let start=Instant::now();let mut total=0;let mut result=Vec::new();
    execute_script(&mut db,"SELECT grp,COUNT(*),SUM(n),AVG(n),MIN(n),MAX(n) FROM t GROUP BY grp ORDER BY grp",|e|{if let Event::Row(r)=e{result.push(r);}Ok(())})?;
    let group_s=start.elapsed().as_secs_f64();
    if result.len()!=64{return Err(Error::Corrupt("group count mismatch"));}
    for (g,r) in result.iter().enumerate(){if r!=&vec![Value::Unsigned(g as u64),Value::Unsigned(counts[g]),Value::Integer(sums[g]),Value::Real(sums[g] as f64/counts[g] as f64),Value::Integer(min[g]),Value::Integer(max[g])]{return Err(Error::Corrupt("exact aggregate mismatch"));}total+=counts[g];}
    if total!=n{return Err(Error::Corrupt("aggregate reference count mismatch"));}
    let start=Instant::now();let mut aggregate=vec![];
    execute_script(&mut db,"SELECT COUNT(n),SUM(n),MIN(n),MAX(n) FROM t",|e|{if let Event::Row(r)=e{aggregate=r;}Ok(())})?;
    let stream_s=start.elapsed().as_secs_f64();
    if aggregate!=vec![Value::Unsigned(n),Value::Integer(sums.iter().sum()),Value::Integer(*min.iter().min().unwrap()),Value::Integer(*max.iter().max().unwrap())]{return Err(Error::Corrupt("stream aggregate mismatch"));}
    println!("records={n} verified={total} groups=64 encrypted=true page_size=4096 sorted_insert_s={insertion:.6} group_aggregate_s={group_s:.6} stream_aggregate_s={stream_s:.6} physical_bytes={physical}");
    Ok(())
}
