//! Actual encrypted bounded indexed join, all results checked against independent reference.
use atomdb::{Error,Result,relational::{RelDb,Row,Schema,Type,Column,Value},sql::{execute_script,Event}};
use std::time::Instant;
fn expected_key(i:u64)->Option<u64>{if i%19==0||i%23==0{None}else{Some(i%1024)}}
fn main()->Result<()>{
    let n=std::env::args().nth(1).and_then(|x|x.parse::<u64>().ok()).unwrap_or(100_000);
    if n==0||n>100_000_000{return Err(Error::Invalid("record count 1..100M"));}
    let d=tempfile::tempdir()?;let path=d.path().join("join.atomdb");let mut pw=zeroize::Zeroizing::new([0u8;32]);
    getrandom::getrandom(&mut *pw).map_err(|_|Error::Invalid("RNG"))?;
    let mut db=RelDb::create_encrypted(&path,4096,&*pw,None)?;
    let start=Instant::now();let mut tx=db.transaction()?;
    tx.create_table("r",Schema{columns:vec![Column{name:"label".into(),data_type:Type::Text,nullable:false}]})?;
    tx.bulk_insert_sorted("r",(0..1024).map(|id|Ok(Row{id,values:vec![Value::Text(format!("မြန်မာ {id}"))]})))?;
    tx.create_table("l",Schema{columns:vec![Column{name:"refid".into(),data_type:Type::Unsigned,nullable:true}]})?;
    tx.bulk_insert_sorted("l",(0..n).map(|id|Ok(Row{id,values:vec![if id%19==0{Value::Null}else if id%23==0{Value::Unsigned(2048)}else{Value::Unsigned(id%1024)}]})))?;
    tx.commit()?;let insertion=start.elapsed().as_secs_f64();let physical=db.stats()?.physical_file_bytes;
    drop(db);let mut db=RelDb::open_encrypted(&path,&*pw,None)?;
    let mut cursor=0u64;let mut verified=0u64;let start=Instant::now();
    execute_script(&mut db,"SELECT l.id,r.id,r.label FROM l JOIN r ON l.refid=r.id ORDER BY l.id ASC",|e|{
        if let Event::Row(row)=e{
            while cursor<n&&expected_key(cursor).is_none(){cursor+=1;}
            if cursor>=n{return Err(Error::Corrupt("extra JOIN row"));}
            let k=expected_key(cursor).unwrap();
            if row!=vec![Value::Unsigned(cursor),Value::Unsigned(k),Value::Text(format!("မြန်မာ {k}"))]{return Err(Error::Corrupt("JOIN row mismatch"));}
            cursor+=1;verified+=1;
        }Ok(())
    })?;
    let seconds=start.elapsed().as_secs_f64();while cursor<n&&expected_key(cursor).is_none(){cursor+=1;}
    if cursor!=n{return Err(Error::Corrupt("missing JOIN row"));}
    let mut plan=String::new();execute_script(&mut db,"EXPLAIN SELECT l.id,r.id FROM l JOIN r ON l.refid=r.id",|e|{if let Event::Row(v)=e{if let Some(Value::Text(s))=v.first(){plan=s.clone();}}Ok(())})?;
    println!("left_records={n} right_records=1024 verified_matches={verified} encrypted=true page_size=4096 insert_s={insertion:.6} join_verify_s={seconds:.6} physical_bytes={physical} plan={plan}");
    Ok(())
}
