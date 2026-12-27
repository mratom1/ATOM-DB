//! Exact indexed update comparison on three new copies of one public database.
//! Single durable transaction per run; no source file changes.
use atomdb::{Error,Result,relational::{RelDb,Value,Row,Type},sql::{self,Event}};
use std::{path::{Path,PathBuf},time::Instant,fs::{self,OpenOptions},io};
fn copy_new(source:&Path,dest:&Path)->Result<()>{
    let mut src=fs::File::open(source)?;let mut dst=OpenOptions::new().write(true).create_new(true).open(dest)?;
    io::copy(&mut src,&mut dst)?;dst.sync_all()?;Ok(())
}
fn main()->Result<()>{
    let a=std::env::args().skip(1).collect::<Vec<_>>();
    if a.len()!=7{return Err(Error::Invalid("usage: indexed_update_run_bench SOURCE PASSWORD_FILE TABLE COLUMN VALUE IDS_FILE NEW_DEST_PREFIX"));}
    let source=PathBuf::from(&a[0]);let pw=zeroize::Zeroizing::new(fs::read(&a[1])?);
    let table=&a[2];let column=&a[3];let value=&a[4];
    for name in [table,column]{if name.is_empty()||!name.bytes().all(|x|x.is_ascii_lowercase()||x.is_ascii_digit()||x==b'_'){return Err(Error::Invalid("identifier bound"));}}
    if value.is_empty()||!value.bytes().all(|x|x.is_ascii_alphanumeric()||x==b'_'){return Err(Error::Invalid("benchmark value must be simple ASCII"));}
    let ids=fs::read_to_string(&a[5])?.lines().map(|x|x.parse::<u64>().map_err(|_|Error::Invalid("bad row ID"))).collect::<Result<Vec<_>>>()?;
    if ids.is_empty()||ids.len()>1000||ids.iter().copied().collect::<std::collections::BTreeSet<_>>().len()!=ids.len(){return Err(Error::Invalid("expected 1..1000 unique IDs"));}
    let mut original=RelDb::open_encrypted(&source,&pw,None)?;
    let info=original.table(table)?;if info.indexes.is_empty(){return Err(Error::Invalid("indexed table required"));}
    let col=info.schema.column_index(column)?;
    let (value,literal)=match info.schema.columns[col].data_type{
        Type::Unsigned=>(Value::Unsigned(value.parse().map_err(|_|Error::Invalid("unsigned value"))?),value.to_owned()),
        Type::Integer=>(Value::Integer(value.parse().map_err(|_|Error::Invalid("integer value"))?),value.to_owned()),
        Type::Text=>(Value::Text(value.to_owned()),format!("'{value}'")),
        _=>return Err(Error::Invalid("benchmark supports unsigned, integer, text")),
    };
    let total=original.check()?;
    let mut target=Vec::<Row>::with_capacity(ids.len());
    for id in &ids{let mut r=original.get(table,*id)?.ok_or(Error::NotFound)?;r.values[col]=value.clone();target.push(r);}
    drop(original);
    for mode in ["per_row","native_run","sql_run"]{
        let p=PathBuf::from(format!("{}-{mode}.atomdb",a[6]));copy_new(&source,&p)?;
        let mut db=RelDb::open_encrypted(&p,&pw,None)?;
        let before=db.stats()?.physical_file_bytes;
        let sql=if mode=="sql_run"{ids.iter().map(|id|format!("UPDATE {table} SET {column}={literal} WHERE id={id};")).collect::<String>()}else{String::new()};
        let t=Instant::now();
        if mode=="sql_run"{
            let mut affected=0;sql::execute_script(&mut db,&sql,|e|{if matches!(e,Event::Affected(1)){affected+=1;}Ok(())})?;
            if affected!=ids.len(){return Err(Error::Corrupt("affected count mismatch"));}
        }else{
            let mut tx=db.transaction()?;
            if mode=="per_row"{for r in &target{tx.update(table,r.clone())?;}}
            else if tx.update_many(table,target.iter().cloned().map(Ok))?!=ids.len()as u64{return Err(Error::Corrupt("batch count mismatch"));}
            tx.commit()?;
        }
        let seconds=t.elapsed().as_secs_f64();let after=db.stats()?.physical_file_bytes;
        drop(db);let mut db=RelDb::open_encrypted(&p,&pw,None)?;
        for (id,want) in ids.iter().zip(&target){if db.get(table,*id)?.as_ref()!=Some(want){return Err(Error::Corrupt("updated row mismatch"));}}
        if db.check()?!=total{return Err(Error::Corrupt("database integrity count mismatch"));}
        println!("table={table} mode={mode} exact={} tables={} rows={} mutation_s={seconds:.6} before_bytes={before} after_bytes={after} growth_bytes={}",ids.len(),total.0,total.1,after-before);
    }
    Ok(())
}
