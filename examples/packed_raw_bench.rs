use atomdb::{packed_raw::CompactRawDb,Db,Result};
use std::time::Instant;
enum Store { Raw(Db), Packed(CompactRawDb) }
impl Store {
 fn get(&mut self,k:u64)->Result<Option<Vec<u8>>>{match self{Self::Raw(d)=>d.get(k),Self::Packed(d)=>d.get(k)}}
 fn verify(&mut self,n:u64)->Result<u64>{let mut i=0;let v=|k:u64,bytes:&[u8]|{assert_eq!(k,i);assert_eq!(bytes,value(k));i+=1;Ok(())};let count=match self{Self::Raw(d)=>d.verify_each(v)?,Self::Packed(d)=>d.verify_each(v)?};assert_eq!(count,n);Ok(count)}
}
fn value(k:u64)->[u8;64]{let mut b=[0;64];b[..8].copy_from_slice(&k.to_le_bytes());b}
fn main()->Result<()>{
 let mut a=std::env::args().skip(1);let n:u64=a.next().unwrap().parse().unwrap();assert!(n>0);
 let dir=a.next().unwrap();let name=a.next().unwrap();let packed=name.starts_with("packed");let encrypted=name.ends_with("enc");
 let temp=tempfile::tempdir_in(dir)?;let p=temp.path().join("data.atomdb");let pw=b"synthetic benchmark credential";
 let mut d=match(packed,encrypted){
 (false,false)=>Store::Raw(Db::create(&p,4096)?),(false,true)=>Store::Raw(Db::create_encrypted(&p,4096,pw,None)?),
 (true,false)=>Store::Packed(CompactRawDb::create(&p,4096)?),(true,true)=>Store::Packed(CompactRawDb::create_encrypted(&p,4096,pw,None)?)
 };
 let now=Instant::now();let mut tx=match &mut d{Store::Raw(d)=>d.transaction()?,Store::Packed(d)=>d.transaction()?};tx.bulk_load_sorted((0..n).map(|k|Ok((k,value(k)))))?;tx.commit()?;
 let insert=now.elapsed().as_secs_f64();let bytes=std::fs::metadata(&p)?.len();drop(d);
 let mut d=match(packed,encrypted){
 (false,false)=>Store::Raw(Db::open(&p)?),(false,true)=>Store::Raw(Db::open_encrypted(&p,pw,None)?),
 (true,false)=>Store::Packed(CompactRawDb::open(&p)?),(true,true)=>Store::Packed(CompactRawDb::open_encrypted(&p,pw,None)?)
 };
 let mut s=0x9e3779b97f4a7c15u64;let mut ts=Vec::new();
 for _ in 0..10000 {s^=s<<13;s^=s>>7;s^=s<<17;let k=s%n;let now=Instant::now();let v=d.get(k)?;ts.push(now.elapsed().as_nanos());assert_eq!(v.unwrap(),value(k));}
 ts.sort_unstable();let now=Instant::now();let checked=d.verify(n)?;let verify=now.elapsed().as_secs_f64();
 println!("mode={name} records={n} bytes={bytes} insert_s={insert:.6} lookup_p50_us={:.3} lookup_p95_us={:.3} lookup_p99_us={:.3} lookup_max_us={:.3} verify_s={verify:.6} exact_verified={checked}",ts[4999] as f64/1000.,ts[9499] as f64/1000.,ts[9899] as f64/1000.,ts[9999] as f64/1000.);
 Ok(())
}
