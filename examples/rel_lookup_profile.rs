//! Read-only cache and SQL-dispatch profiling on an existing verified database.
//! For public fixtures only. Supply an exact ID file, one decimal u64 per line.
use atomdb::{Error,Result,relational::{RelDb,Value},sql::{self,Event}};
use std::{time::Instant,fs,path::PathBuf};
fn ns_p95(v:&mut[u128])->f64{v.sort_unstable();v[(v.len()*95).div_ceil(100)-1]as f64/1e6}
fn main()->Result<()> {
    let a=std::env::args().skip(1).collect::<Vec<_>>();
    if a.len()!=4&&a.len()!=5{return Err(Error::Invalid("usage: rel_lookup_profile DATABASE PASSWORD_FILE TABLE IDS_FILE [reuse]"));}
    let reuse=a.get(4).is_some_and(|s|s=="reuse");if a.len()==5&&!reuse{return Err(Error::Invalid("expected reuse"));}
    let path=PathBuf::from(&a[0]);let pw=zeroize::Zeroizing::new(fs::read(&a[1])?);
    let table=&a[2];if table.is_empty()||!table.bytes().all(|c|c.is_ascii_lowercase()||c.is_ascii_digit()||c==b'_'){return Err(Error::Invalid("table identifier"));}
    let ids=fs::read_to_string(&a[3])?.lines().map(|x|x.parse::<u64>().map_err(|_|Error::Invalid("bad ID"))).collect::<Result<Vec<_>>>()?;
    if ids.is_empty()||ids.len()>5000{return Err(Error::Invalid("expected 1..5000 IDs"));}
    let mut reference=RelDb::open_encrypted(&path,&pw,None)?;
    let mut expected=Vec::with_capacity(ids.len());
    for id in &ids{let row=reference.get(table,*id)?.ok_or(Error::NotFound)?;let mut v=vec![Value::Unsigned(row.id)];v.extend(row.values);expected.push(v);}
    drop(reference);
    let q=format!("SELECT * FROM {table} WHERE id=?");
    let budgets:&[usize]=if reuse{&[8,32]}else{&[0,8,32,64]};
    for &mib in budgets {
        for query in [false,true] {
            let mut db=RelDb::open_encrypted(&path,&pw,None)?;
            if reuse{db.enable_page_reuse(atomdb::packed_reuse::ReusePolicy::default())?;}
            db.configure_buffers(mib*1024*1024,8*1024*1024)?;
            for pass in 0..2{
                let pre=db.stats()?;let mut times=Vec::with_capacity(ids.len());
                for (id,expected) in ids.iter().zip(&expected){
                    let start=Instant::now();
                    let actual=if query{
                        let mut row=None;sql::execute_prepared(&mut db,&q,&[Value::Unsigned(*id)],|e|{if let Event::Row(v)=e{if row.replace(v).is_some(){return Err(Error::Corrupt("duplicate point result"));}}Ok(())})?;
                        row.ok_or(Error::Corrupt("missing point result"))?
                    }else{let row=db.get(table,*id)?.ok_or(Error::NotFound)?;let mut v=vec![Value::Unsigned(row.id)];v.extend(row.values);v};
                    times.push(start.elapsed().as_nanos());
                    if &actual!=expected{return Err(Error::Corrupt("point row mismatch"));}
                }
                let post=db.stats()?;let p95=ns_p95(&mut times);let p50=times[times.len()/2]as f64/1e6;
                println!("table={table} reuse={reuse} cache_mib={mib} api={} pass={pass} exact={} p50_ms={p50:.6} p95_ms={p95:.6} cache_hits={} cache_misses={} cache_pages={}",if query{"sql"}else{"direct"},ids.len(),post.cache_hits-pre.cache_hits,post.cache_misses-pre.cache_misses,post.cached_pages);
            }
        }
    }
    Ok(())
}
