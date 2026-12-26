//! Public-entry hostile file regression. Unlike parser-only fuzz, exercises
//! real storage open/check/stream against valid-CRC malformed headers/pages.
use atomdb::{Db,relational::RelDb,record_stream,sql};
use std::{fs,io::Cursor};
fn crc(b:&[u8])->u32{let mut c=!0u32;for x in b{c^=u32::from(*x);for _ in 0..8{c=(c>>1)^(0x82f63b78&0u32.wrapping_sub(c&1));}}!c}
fn header_crc(b:&mut[u8]){let c=crc(&b[..4092]);b[4092..4096].copy_from_slice(&c.to_le_bytes());}
#[test]
fn valid_crc_impossible_native_extent_and_root_fail_without_mutating_source(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("fixture");let mut db=Db::create(&p,4096).unwrap();db.put(7,b"real").unwrap();drop(db);
 let original=fs::read(&p).unwrap();
 // Forge both CRCs: root outside committed pages, invalid page size,
 // overflowed extent, and generation slot mismatch.
 for change in 0..4{
  let mut bytes=original.clone();
  for (slot,h) in bytes[..8192].chunks_exact_mut(4096).enumerate(){
   match change{0=>h[24..32].copy_from_slice(&u64::MAX.to_le_bytes()),1=>h[12..16].copy_from_slice(&3u32.to_le_bytes()),2=>h[32..40].copy_from_slice(&u64::MAX.to_le_bytes()),_=>h[16..24].copy_from_slice(&(2-slot as u64+1).to_le_bytes())}
   header_crc(h);
  }
  fs::write(&p,&bytes).unwrap();assert!(Db::open(&p).is_err());assert_eq!(fs::read(&p).unwrap(),bytes);
 }
}
#[test]
fn page_corruption_with_valid_crc_is_not_silently_read(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("fixture");let mut db=RelDb::create(&p,4096).unwrap();sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n INTEGER); INSERT INTO t VALUES(1,7)",|_|Ok(())).unwrap();drop(db);
 let mut bytes=fs::read(&p).unwrap();
 // Find highest generation header and corrupt its authentic root shape
 // (unknown page type), repairing page CRC only; no header fallback.
 let generation=|h:&[u8]|u64::from_le_bytes(h[16..24].try_into().unwrap());let h=if generation(&bytes[..4096])>generation(&bytes[4096..8192]){&bytes[..4096]}else{&bytes[4096..8192]};
 let root=u64::from_le_bytes(h[24..32].try_into().unwrap())as usize;let off=8192+(root-1)*4096;
 bytes[off+4]=0xff;let c=crc(&bytes[off+4..off+4096]);bytes[off..off+4].copy_from_slice(&c.to_le_bytes());
 fs::write(&p,&bytes).unwrap();assert!(RelDb::open(&p).is_err());assert_eq!(fs::read(&p).unwrap(),bytes);
}
#[test]
fn record_stream_valid_crc_lies_truncation_and_trailing_reject_atomically(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("source");let mut source=Db::create(&p,4096).unwrap();source.put(1,b"abc").unwrap();let mut seed=vec![];record_stream::export(&mut source,&mut seed).unwrap();
 let mut cases=vec![seed[..19].to_vec(),seed[..seed.len()-1].to_vec()];
 let mut tail=seed.clone();tail.push(0);cases.push(tail);
 let mut count=seed.clone();count[8..16].copy_from_slice(&u64::MAX.to_le_bytes());let c=crc(&count[..16]);count[16..20].copy_from_slice(&c.to_le_bytes());cases.push(count);
 for (i,b) in cases.into_iter().enumerate(){let mut db=Db::create(d.path().join(format!("dst{i}")),4096).unwrap();let g=db.stats().unwrap().generation;assert!(record_stream::import(&mut db,Cursor::new(b)).is_err());assert_eq!(db.check().unwrap(),0);assert_eq!(db.stats().unwrap().generation,g);}
}

fn empty_leaf()->Vec<u8>{let mut p=vec![0;4096];p[4]=1;let c=crc(&p[4..]);p[..4].copy_from_slice(&c.to_le_bytes());p}
fn inner(left:u64,key:u64,right:u64)->Vec<u8>{
 let mut p=vec![0;4096];p[4]=2;p[8..12].copy_from_slice(&1u32.to_le_bytes());p[16..24].copy_from_slice(&left.to_le_bytes());p[24..32].copy_from_slice(&key.to_le_bytes());p[32..40].copy_from_slice(&right.to_le_bytes());let c=crc(&p[4..]);p[..4].copy_from_slice(&c.to_le_bytes());p
}
fn forged_tree(p:&std::path::Path,pages:Vec<Vec<u8>>)->Vec<u8>{
 drop(Db::create(p,4096).unwrap());let mut bytes=fs::read(p).unwrap();let n=pages.len()as u64;
 // Valid generation1 in slot1; empty tree count, exact committed extent.
 let h=&mut bytes[4096..8192];h[16..24].copy_from_slice(&1u64.to_le_bytes());h[24..32].copy_from_slice(&n.to_le_bytes());h[32..40].copy_from_slice(&n.to_le_bytes());h[40..48].copy_from_slice(&0u64.to_le_bytes());header_crc(h);
 for page in pages{bytes.extend(page);}
 fs::write(p,&bytes).unwrap();bytes
}
#[test]
fn duplicate_child_ids_and_shared_empty_dag_are_bounded(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("duplicate");
 let bytes=forged_tree(&p,vec![empty_leaf(),inner(1,7,1)]);
 assert!(Db::open(&p).is_err(),"same inner child ID accepted");assert_eq!(fs::read(&p).unwrap(),bytes);
 let p=d.path().join("shared");
 // Individually unique children, valid fences, decreasing pointers. Shared
 // empty leaves make naive recursive traversal visit 7 nodes from 5 pages.
 let bytes=forged_tree(&p,vec![empty_leaf(),empty_leaf(),inner(1,10,2),inner(1,30,2),inner(3,20,4)]);
 let mut db=Db::open(&p).unwrap();assert!(db.check().is_err());assert!(db.scan(0,u64::MAX,|_,_|Ok(true)).is_err());
 assert!(db.cursor().unwrap().next().unwrap().is_err());drop(db);assert_eq!(fs::read(&p).unwrap(),bytes);
}
#[test]
fn real_deleted_empty_leaves_remain_valid(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("actual");let mut db=Db::create(&p,4096).unwrap();
 let mut tx=db.transaction().unwrap();for id in 0..1000{tx.put(id,&[7;64]).unwrap();}tx.commit().unwrap();
 let mut tx=db.transaction().unwrap();for id in 0..1000{assert!(tx.delete(id).unwrap());}tx.commit().unwrap();
 assert_eq!(db.check().unwrap(),0);assert!(db.cursor().unwrap().next().is_none());db.scan(0,u64::MAX,|_,_|panic!("unexpected record")).unwrap();drop(db);let mut db=Db::open(&p).unwrap();assert_eq!(db.check().unwrap(),0);
}
