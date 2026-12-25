//! Paired encrypted bulk insert and integrity scan, with/without CHECK metadata.
use atomdb::{Error,Result,relational::{RelDb,Schema,Column,Type,Row,Value,CheckOp,TableConstraints}};
use std::time::Instant;
fn run(n:u64,checked:bool)->Result<(f64,f64,u64)>{
    let d=tempfile::tempdir()?;let p=d.path().join("data.atomdb");let mut pw=zeroize::Zeroizing::new([0u8;32]);getrandom::getrandom(&mut *pw).map_err(|_|Error::Invalid("RNG"))?;
    let schema=Schema{columns:vec![Column{name:"n".into(),data_type:Type::Unsigned,nullable:false},Column{name:"word".into(),data_type:Type::Text,nullable:false},Column{name:"flag".into(),data_type:Type::Boolean,nullable:false}]};
    let mut db=RelDb::create_encrypted(&p,4096,&*pw,None)?;let mut tx=db.transaction()?;
    let constraints=if checked{TableConstraints::new(&schema,vec![(2,Value::Boolean(true))],vec![(0,CheckOp::Ge,Value::Unsigned(0)),(0,CheckOp::Lt,Value::Unsigned(n)),(2,CheckOp::Eq,Value::Boolean(true))])?}else{TableConstraints::default()};
    tx.create_table_with_constraints("t",schema,constraints)?;tx.commit()?;
    let start=Instant::now();let mut tx=db.transaction()?;let values=|i|vec![Value::Unsigned(i),Value::Text(format!("မြန်မာ {i}")),Value::Boolean(true)];
    tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:values(id)})))?;tx.commit()?;let insert=start.elapsed().as_secs_f64();let bytes=db.stats()?.physical_file_bytes;
    drop(db);let mut db=RelDb::open_encrypted(&p,&*pw,None)?;let start=Instant::now();if db.check()?.1!=n{return Err(Error::Corrupt("constraints integrity count"));}
    let mut count=0;db.scan("t",0,u64::MAX,|r|{if r.id!=count||r.values!=values(count){return Err(Error::Corrupt("reference mismatch"));}count+=1;Ok(true)})?;if count!=n{return Err(Error::Corrupt("reference count"));}
    Ok((insert,start.elapsed().as_secs_f64(),bytes))
}
fn main()->Result<()>{
    let n=std::env::args().nth(1).and_then(|s|s.parse().ok()).unwrap_or(100_000u64);if !(100..=10_000_000).contains(&n){return Err(Error::Invalid("100..10M"));}
    let(a,b,c)=run(n,false)?;let(d,e,f)=run(n,true)?;
    println!("rows={n} checked_exact_each={n} encrypted=true page_size=4096 plain_insert_s={a:.6} plain_check_scan_s={b:.6} plain_bytes={c} constraints_insert_s={d:.6} constraints_check_scan_s={e:.6} constraints_bytes={f}");
    Ok(())
}
