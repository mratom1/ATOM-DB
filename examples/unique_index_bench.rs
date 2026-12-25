//! Same independent relational engine, same rows, durable numeric unique index vs forced scan.
use atomdb::{Error,Result,relational::{RelDb,Schema,Column,Type,Row,Value},sql::{execute_script,Event}};
use std::time::Instant;
fn main()->Result<()>{
    let n=std::env::args().nth(1).and_then(|s|s.parse::<u64>().ok()).unwrap_or(100_000);
    if n<100||n>i64::MAX as u64{return Err(Error::Invalid("record count 100..i64::MAX required"));}
    let dir=tempfile::tempdir()?;let path=dir.path().join("index.atomdb");
    let mut db=RelDb::create(&path,4096)?;
    let mut tx=db.transaction()?;
    tx.create_table("t",Schema{columns:vec![Column{name:"number".into(),data_type:Type::Unsigned,nullable:false},Column{name:"payload".into(),data_type:Type::Blob,nullable:false}]})?;
    let start=Instant::now();
    tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![Value::Unsigned(n-id),Value::Blob(vec![17;48])]})))?;
    tx.commit()?;
    let insert=start.elapsed().as_secs_f64();
    let source=db.stats()?.file_bytes;
    let start=Instant::now();
    let mut tx=db.transaction()?;
    tx.create_unique_index("ix_number","t","number")?;tx.commit()?;
    let build=start.elapsed().as_secs_f64();
    let indexed_bytes=db.stats()?.file_bytes;
    drop(db);
    let mut db=RelDb::open(&path)?;
    let start=Instant::now();let checked=db.check()?.1;let verify=start.elapsed().as_secs_f64();
    if checked!=n{return Err(Error::Corrupt("index benchmark row count mismatch"));}
    let mut plan=String::new();
    execute_script(&mut db,"EXPLAIN SELECT id FROM t WHERE number=42",|ev|{
        if let Event::Row(r)=ev{if let Some(Value::Text(s))=r.first(){plan=s.clone();}}Ok(())
    })?;
    let mut scans=Vec::new();let mut indexed=Vec::new();let mut state=0x9e3779b97f4a7c15u64;
    for _ in 0..64{
        state^=state<<13;state^=state>>7;state^=state<<17;
        let id=state%n;let value=n-id;
        let start=Instant::now();let mut found=None;
        db.scan("t",0,u64::MAX,|r|{
            if r.values[0]==Value::Unsigned(value){found=Some(r);return Ok(false);}Ok(true)
        })?;
        scans.push(start.elapsed().as_nanos());
        let start=Instant::now();
        let got=db.lookup_unique("t","number",&Value::Unsigned(value))?;
        indexed.push(start.elapsed().as_nanos());
        if got!=found||got.as_ref().is_none_or(|r|r.id!=id){return Err(Error::Corrupt("index benchmark lookup mismatch"));}
    }
    scans.sort_unstable();indexed.sort_unstable();
    let pct=|v:&Vec<u128>,p|v[(v.len()*p as usize).div_ceil(100)-1] as f64/1000.;
    println!("records={n} queries=64 page_size=4096 payload_bytes=48 sorted_insert_s={insert:.6} index_build_s={build:.6} full_index_check_s={verify:.6} pre_index_bytes={source} indexed_bytes={indexed_bytes} scan_p50_us={:.3} scan_p95_us={:.3} scan_p99_us={:.3} index_p50_us={:.3} index_p95_us={:.3} index_p99_us={:.3} checked={checked} exact_queries=64 plan={plan}",pct(&scans,50),pct(&scans,95),pct(&scans,99),pct(&indexed,50),pct(&indexed,95),pct(&indexed,99));
    Ok(())
}
