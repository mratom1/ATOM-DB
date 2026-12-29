use atomdb::Db;
#[test]
fn private_page_moves_preserve_split_noop_rollback_and_reopen(){
 let dir=tempfile::tempdir().unwrap();
 for encrypted in [false,true] {
  for ps in [4096,8192,65536] {
   let path=dir.path().join(format!("{encrypted}-{ps}"));
   let open=||if encrypted {Db::open_encrypted(&path,b"fixture",None).unwrap()} else {Db::open(&path).unwrap()};
   let mut db=if encrypted {Db::create_encrypted(&path,ps,b"fixture",None).unwrap()} else {Db::create(&path,ps).unwrap()};
   db.configure_buffers(ps as usize*8,ps as usize*8).unwrap();
   let mut tx=db.transaction().unwrap();
   for id in 0..500u64 {tx.put(id*2,&vec![id as u8;250]).unwrap();}
   for id in 0..500u64 {assert!(!tx.delete(id*2+1).unwrap());tx.put(id*2,&vec![(id+1) as u8;300]).unwrap();}
   tx.commit().unwrap();
   let mut tx=db.transaction().unwrap();
   for id in 0..500u64 {assert_eq!(tx.get(id*2).unwrap().unwrap(),vec![(id+1) as u8;300]); if id%2==0{assert!(tx.delete(id*2).unwrap());}}
   tx.rollback();
   drop(db);let mut db=open();assert_eq!(db.check().unwrap(),500);
   for id in 0..500u64 {assert_eq!(db.get(id*2).unwrap().unwrap(),vec![(id+1) as u8;300]);}
  }
 }
}
