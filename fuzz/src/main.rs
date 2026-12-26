//! Bounded deterministic edge-guided fuzzing of real public entry points.
//! The database crate alone is instrumented; mutator/driver/hooks are not.
use atomdb::{Db,relational::RelDb,sql::{self,Event},record_stream,remote_sql};
use std::{fs,path::Path,panic::{self,AssertUnwindSafe},time::Instant};
unsafe extern "C"{
 fn atomdb_fuzz_begin();fn atomdb_fuzz_end()->u32;fn atomdb_fuzz_edges()->u32;
 fn atomdb_fuzz_guards()->u32;fn atomdb_fuzz_overflow()->u32;
}
const MAX_INPUT:usize=512*1024;
const MAX_CORPUS:usize=256;
const MAX_CORPUS_BYTES:usize=64*1024*1024;
struct Rng(u64);
impl Rng{fn next(&mut self)->u64{let mut x=self.0;x^=x<<13;x^=x>>7;x^=x<<17;self.0=x;x}fn n(&mut self,n:usize)->usize{(self.next()%n as u64)as usize}}
fn crc(b:&[u8])->u32{let mut c=!0u32;for x in b{c^=u32::from(*x);for _ in 0..8{c=(c>>1)^(0x82f63b78&0u32.wrapping_sub(c&1));}}!c}
fn repair(b:&mut[u8]){ // only seeds at 4KiB; repairs CRC, never length/pointer constraints
 for (i,p) in b.chunks_exact_mut(4096).enumerate(){if i<2{let c=crc(&p[..4092]);p[4092..].copy_from_slice(&c.to_le_bytes());}else{let c=crc(&p[4..]);p[..4].copy_from_slice(&c.to_le_bytes());}}
}
fn seed(dir:&Path)->(Vec<Vec<u8>>,Vec<u8>){
 let raw=dir.join("raw.seed");let mut db=Db::create(&raw,4096).unwrap();db.put(1,b"one").unwrap();db.put(7,&vec![42;7000]).unwrap();db.put(u64::MAX,b"last").unwrap();
 let mut stream=vec![];record_stream::export(&mut db,&mut stream).unwrap();drop(db);
 let bytes=fs::read(&raw).unwrap();
 let rel=dir.join("rel.seed");let mut db=RelDb::create(&rel,4096).unwrap();
 sql::execute_script(&mut db,"CREATE TABLE p(id UNSIGNED PRIMARY KEY, n INTEGER DEFAULT 3 CHECK(n>=0)); CREATE TABLE c(id UNSIGNED PRIMARY KEY, pid UNSIGNED REFERENCES p(id), s TEXT); INSERT INTO p(id) VALUES(1); INSERT INTO c VALUES(1,1,'မြန်မာ'),(2,NULL,'two'); CREATE INDEX ix ON c(pid); CREATE FULLTEXT INDEX ft ON c(s);",|_|Ok(())).unwrap();drop(db);
 let rel=fs::read(&rel).unwrap();let mut out=vec![];
 for (mode,b) in [(0,&bytes),(1,&bytes),(2,&rel),(3,&rel),(4,&stream)]{let mut v=vec![mode];v.extend_from_slice(b);assert!(v.len()<=MAX_INPUT);out.push(v);}
 for s in ["SELECT * FROM c","SELECT id FROM c WHERE s MATCH 'မြန်မာ'","INSERT INTO c VALUES(3,1,'x')","BEGIN; DELETE FROM p WHERE id=1; COMMIT","ALTER TABLE c ADD COLUMN x INTEGER DEFAULT 4","SELECT COUNT(*) FROM c","SELECT DISTINCT s FROM c ORDER BY s"]{let mut v=vec![5];v.extend_from_slice(s.as_bytes());out.push(v);}
 // Valid remote ROW event with one unsigned value.
 let mut event=vec![6,remote_sql::ROW];event.extend_from_slice(&0u64.to_le_bytes());event.extend_from_slice(&1u16.to_le_bytes());event.push(2);event.extend_from_slice(&7u64.to_le_bytes());out.push(event);
 (out,rel)
}
fn mutate(r:&mut Rng,mut v:Vec<u8>)->Vec<u8>{
 let edits=1+r.n(8);for _ in 0..edits{
  if v.len()==1{v.push(r.next()as u8);continue;}
  let i=1+r.n(v.len()-1);
  match r.n(8){
   0=>v[i]^=1<<r.n(8),1=>v[i]=r.next()as u8,2=>v[i]=0,3=>v[i]=255,
   4 if v.len()<MAX_INPUT=>v.insert(i,r.next()as u8),5=>{v.remove(i);},
   6=>{v.truncate(i.max(1));},
   _=>{let width=(v.len()-i).min(8);let n=[0u64,1,4096,u64::MAX,r.next()][r.n(5)].to_le_bytes();v[i..i+width].copy_from_slice(&n[..width]);}
  }
 }v
}
fn target(input:&[u8],dir:&Path,rel_seed:&[u8]){
 if input.is_empty()||input.len()>MAX_INPUT{return;}
 let mode=input[0]%7;let b=&input[1..];let p=dir.join("candidate");
 if p.exists(){fs::remove_file(&p).unwrap();}
 match mode{
  0..=3=>{
   let mut bytes=b.to_vec();if mode%2==1{repair(&mut bytes);}
   fs::write(&p,&bytes).unwrap();
   if mode<2{
    if let Ok(mut db)=Db::open(&p){if let Ok(n)=db.check(){
     let mut seen=0u64;let mut last=None;
     db.scan(0,u64::MAX,|key,_|{assert!(last.is_none_or(|l|l<key));last=Some(key);seen+=1;Ok(true)}).unwrap();
     assert_eq!(seen,n);
    }}
   }else if let Ok(mut db)=RelDb::open(&p){if let Ok((tables,rows))=db.check(){
    let mut names=vec![];db.list_tables(|t|{names.push(t.name.clone());Ok(true)}).unwrap();assert_eq!(names.len()as u64,tables);
    let mut count=0;for name in names{let mut last=None;db.scan(&name,0,u64::MAX,|row|{assert!(last.is_none_or(|l|l<row.id));last=Some(row.id);count+=1;Ok(true)}).unwrap();}assert_eq!(rows,count);
   }}
   assert_eq!(fs::read(&p).unwrap(),bytes,"hostile-file open/check changed source");
  },
  4=>{
   let mut db=Db::create(&p,4096).unwrap();let g=db.stats().unwrap().generation;
   match record_stream::import(&mut db,b){Ok(n)=>assert_eq!(db.check().unwrap(),n),Err(_)=>{assert_eq!(db.check().unwrap(),0);assert_eq!(db.stats().unwrap().generation,g);}}
  },
  5=>{
   if let Ok(s)=std::str::from_utf8(b){fs::write(&p,rel_seed).unwrap();let mut db=RelDb::open(&p).unwrap();let g=db.stats().unwrap().generation;let mut rows=0;
    let result=sql::execute_script(&mut db,s,|e|{if let Event::Row(_)=e{rows+=1;if rows>4096{return Err(atomdb::Error::Invalid("fuzz row budget"));}}Ok(())});
    if result.is_err(){assert_eq!(db.stats().unwrap().generation,g);}db.check().unwrap();
    let _=sql::PreparedStatement::prepare(s);
   }
  },
  _=>{if let Ok(e)=remote_sql::decode_event(b){assert!(e.values.len()<=257);let _=e.affected;}},
 }
 if p.exists(){fs::remove_file(p).unwrap();}
}
fn main(){
 let args=std::env::args().collect::<Vec<_>>();
 if args.get(1).is_some_and(|x|x=="--replay"){let path=args.get(2).expect("reproducer path");let input=fs::read(path).unwrap();assert!(!input.is_empty()&&input.len()<=MAX_INPUT);let dir=tempfile::tempdir().unwrap();let (_,rel)=seed(dir.path());target(&input,dir.path(),&rel);println!("replay completed");return;}
 let iterations=args.get(1).and_then(|x|x.parse::<usize>().ok()).unwrap_or(10_000).clamp(1,1_000_000);
 let seed_value=args.get(2).and_then(|x|u64::from_str_radix(x,16).ok()).unwrap_or(0xaddb519f72460153);assert_ne!(seed_value,0);
 let dir=tempfile::tempdir().unwrap();let (mut corpus,rel)=seed(dir.path());let mut rng=Rng(seed_value);
 let mut corpus_bytes=corpus.iter().map(Vec::len).sum::<usize>();let mut mode_hits=[0u64;7];let start=Instant::now();
 assert!(unsafe{atomdb_fuzz_guards()}>0,"LLVM coverage instrumentation absent");
 for i in 0..iterations{
  let input=if i<13{corpus[i].clone()}else{
   // Round-robin targets; retain feedback independently across each mode
   // so rich SQL coverage does not starve hostile-file and record inputs.
   let mode=(i%7) as u8;let candidates=corpus.iter().enumerate().filter_map(|(j,v)|(v[0]%7==mode).then_some(j)).collect::<Vec<_>>();
   let j=candidates[rng.n(candidates.len())];mutate(&mut rng,corpus[j].clone())
  };
  mode_hits[input[0]as usize%7]+=1;
  // Save current input before invocation, so timeout/signal reproducer survives.
  fs::write("artifacts/current.bin",&input).unwrap();
  unsafe{atomdb_fuzz_begin();}
  let result=panic::catch_unwind(AssertUnwindSafe(||target(&input,dir.path(),&rel)));
  let novelty=unsafe{atomdb_fuzz_end()};
  if result.is_err(){fs::write("artifacts/crash.bin",&input).unwrap();panic!("fuzz failure iteration={i} mode={} saved artifacts/crash.bin",input[0]);}
  if novelty>0&&corpus.len()<MAX_CORPUS&&corpus_bytes+input.len()<=MAX_CORPUS_BYTES&&!corpus.contains(&input){
    corpus_bytes+=input.len();corpus.push(input);
  }
 }
 assert_eq!(unsafe{atomdb_fuzz_overflow()},0,"guard capacity exceeded");
 let edges=unsafe{atomdb_fuzz_edges()};assert!(edges>0);
 fs::remove_file("artifacts/current.bin").unwrap();
 println!("seed={seed_value:016x} iterations={iterations} guards={} novel_edges={edges} retained_corpus={} retained_bytes={corpus_bytes} modes={mode_hits:?} elapsed_s={:.3} crashes=0",unsafe{atomdb_fuzz_guards()},corpus.len(),start.elapsed().as_secs_f64());
}
