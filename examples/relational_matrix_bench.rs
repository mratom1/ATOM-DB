//! Same 64-byte logical record workload: native relational bulk, typed and SQL access.
use atomdb::{Result,Error,relational::{RelDb,Row,Schema,Column,Type,Value},sql::{PreparedStatement,Event}};
use std::time::Instant;
fn value(k:u64,entropy:bool)->Vec<u8>{let mut b=[0;64];b[..8].copy_from_slice(&k.to_le_bytes());if entropy{let mut x=k^0x9e3779b97f4a7c15;for chunk in b[8..].chunks_exact_mut(8){x^=x<<13;x^=x>>7;x^=x<<17;chunk.copy_from_slice(&x.to_le_bytes());}}b.to_vec()}
fn main()->Result<()>{
 let mut a=std::env::args().skip(1);let n:u64=a.next().unwrap().parse().unwrap();let dir=a.next().unwrap();let encrypted=a.next().is_some_and(|s|s=="enc");let entropy=a.next().is_some_and(|x|x=="1");assert!(n>0);
 let tmp=tempfile::tempdir_in(dir)?;let p=tmp.path().join("rel.atomdb");let pw=b"synthetic benchmark only";
 let mut db=if encrypted{RelDb::create_encrypted(&p,4096,pw,None)?}else{RelDb::create(&p,4096)?};
 let t=Instant::now();let mut tx=db.transaction()?;
 tx.create_table("kv",Schema{columns:vec![Column{name:"v".into(),data_type:Type::Blob,nullable:false}]})?;
 tx.bulk_insert_sorted("kv",(0..n).map(|id|Ok(Row{id,values:vec![Value::Blob(value(id,entropy))]})))?;tx.commit()?;
 let load=t.elapsed().as_secs_f64();let bytes=db.stats()?.physical_file_bytes;drop(db);
 let open=||if encrypted{RelDb::open_encrypted(&p,pw,None)}else{RelDb::open(&p)};
 let mut d=open()?;let mut t=Vec::with_capacity(10000);let mut seed=0x9e3779b97f4a7c15u64;
 for _ in 0..10000{seed^=seed<<13;seed^=seed>>7;seed^=seed<<17;let k=seed%n;let now=Instant::now();let r=d.get("kv",k)?.ok_or(Error::Corrupt("lookup missing"))?;t.push(now.elapsed().as_nanos());assert_eq!(r.values,vec![Value::Blob(value(k,entropy))]);}
 t.sort_unstable();let typed=t[9499]as f64/1000.;drop(d);
 let mut d=open()?;let statement=PreparedStatement::prepare("SELECT v FROM kv WHERE id=?")?;let mut t=Vec::new();let mut seed=0x9e3779b97f4a7c15u64;
 for _ in 0..10000{seed^=seed<<13;seed^=seed>>7;seed^=seed<<17;let k=seed%n;let now=Instant::now();let mut out=None;statement.execute(&mut d,&[Value::Unsigned(k)],|e|{if let Event::Row(v)=e{out=Some(v)}Ok(())})?;t.push(now.elapsed().as_nanos());assert_eq!(out,Some(vec![Value::Blob(value(k,entropy))]));}
 t.sort_unstable();let mut k=0u64;let now=Instant::now();d.scan("kv",0,u64::MAX,|r|{assert_eq!(r.id,k);assert_eq!(r.values,vec![Value::Blob(value(k,entropy))]);k+=1;Ok(true)})?;assert_eq!(k,n);let verify=now.elapsed().as_secs_f64();assert_eq!(d.check()?,(1,n));
 println!("relational records={n} encrypted={encrypted} entropy={entropy} bytes={bytes} insert_s={load:.6} typed_p95_us={typed:.3} sql_p50_us={:.3} sql_p95_us={:.3} sql_p99_us={:.3} verify_s={verify:.6} exact_verified={k}",t[4999]as f64/1000.,t[9499]as f64/1000.,t[9899]as f64/1000.);
 Ok(())
}
