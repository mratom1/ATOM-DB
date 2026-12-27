use atomdb::{relational::{RelDb,Row,Value,Column,Type,Schema},sql::{execute_script,Event},packed_reuse::ReusePolicy};
use std::{path::Path,process::Command};
const PW:&[u8]=b"rel reuse fixture";
fn script(d:&mut RelDb,s:&str){execute_script(d,s,|_|Ok(())).unwrap();}
fn rows(d:&mut RelDb,s:&str)->Vec<Vec<Value>>{let mut v=vec![];execute_script(d,s,|e|{if let Event::Row(r)=e{v.push(r)}Ok(())}).unwrap();v}
fn policy()->ReusePolicy{ReusePolicy{bitmap_bytes:8*1024*1024,free_page_limit:32768,refresh_growth_pages:1}}
fn seed(p:&Path)->RelDb{
 let mut d=RelDb::create_encrypted(p,4096,PW,None).unwrap();
 script(&mut d,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, word TEXT, n UNSIGNED, payload TEXT); CREATE TABLE o(id UNSIGNED PRIMARY KEY, u UNSIGNED);");
 let mut tx=d.transaction().unwrap();
 for i in 1..=150{
  tx.insert("t",Row{id:i,values:vec![Value::Text(format!("word{}",i%5)),Value::Unsigned(i%7),Value::Text("large ".repeat(1000))]}).unwrap();
  tx.insert("o",Row{id:i,values:vec![Value::Unsigned(i)]}).unwrap();
 }
 tx.commit().unwrap();script(&mut d,"CREATE INDEX iw ON t(word); CREATE INDEX inum ON t(n); CREATE INDEX ic ON t(word,n); CREATE FULLTEXT INDEX ift ON t(word); CREATE UNIQUE INDEX io ON o(u);");
 for j in 0..3{script(&mut d,&format!("UPDATE t SET word='phase{j}' WHERE id=1; UPDATE t SET n={} WHERE id=2;",j+10));}
 assert_eq!(d.check().unwrap(),(2,300));d
}
#[test]
fn opt_in_reuse_exact_mixed_indexes_savepoint_rollback_and_reopen(){
 let dir=tempfile::tempdir().unwrap();let p=dir.path().join("s.atomdb");let mut d=seed(&p);
 assert!(d.space_report(8*1024*1024).unwrap().unreachable_both_pages>0);
 let old=rows(&mut d,"SELECT * FROM t WHERE id=1");
 d.enable_page_reuse(policy()).unwrap();assert!(d.reuse_stats().available>0);
 {let mut tx=d.transaction().unwrap();
  tx.savepoint("s").unwrap();tx.update("t",Row{id:1,values:vec![Value::Text("rolledback".into()),Value::Unsigned(99),Value::Text("long ".repeat(1000))]}).unwrap();
  tx.rollback_to_savepoint("s").unwrap();tx.commit().unwrap();}
 assert_eq!(rows(&mut d,"SELECT * FROM t WHERE id=1"),old);
 for j in 1..=4{
  script(&mut d,&format!("BEGIN; UPDATE t SET word='changed{j}',n={} WHERE id=1; UPDATE o SET u={} WHERE id=1; DELETE FROM t WHERE id={}; INSERT INTO t VALUES ({},'word1',1,'payload'); COMMIT;",100+j,1000+j,10+j,1000+j));
  assert_eq!(d.check().unwrap(),(2,300));
  assert_eq!(rows(&mut d,&format!("SELECT id FROM t WHERE word='changed{j}'")),vec![vec![Value::Unsigned(1)]]);
  let r=d.space_report(8*1024*1024).unwrap();assert_eq!(r.allocated_pages,r.current_reachable_pages+r.fallback_only_pages+r.unreachable_both_pages);
 }
 assert!(d.reuse_stats().reused_allocations>0);assert_eq!(d.reuse_stats().promoted_after_commit,0);
 let expected=rows(&mut d,"SELECT id,word,n FROM t ORDER BY id");drop(d);
 let mut d=RelDb::open_encrypted(&p,PW,None).unwrap();assert_eq!(rows(&mut d,"SELECT id,word,n FROM t ORDER BY id"),expected);assert_eq!(d.check().unwrap(),(2,300));assert_eq!(d.reuse_stats().reused_allocations,0);
 d.enable_page_reuse(policy()).unwrap();assert!(atomdb::snapshot::SharedRelDb::new(d).is_err());
}
#[test]
#[ignore = "intentional abort child"]
fn reused_relational_child_abort(){
 let Ok(path)=std::env::var("ATOM_REL_REUSE_CRASH_DB")else{return;};
 let p=Path::new(&path);let mut d=RelDb::open_encrypted(p,PW,None).unwrap();d.enable_page_reuse(policy()).unwrap();
 {let mut tx=d.transaction().unwrap();for id in 1..=20{
  tx.update("t",Row{id,values:vec![Value::Text("aborted".into()),Value::Unsigned(42),Value::Text("new ".repeat(1700))]}).unwrap();
 }if std::env::var_os("ATOM_REL_REUSE_FINISH").is_some(){tx.commit().unwrap();}}

 assert!(d.reuse_stats().reused_allocations>0);
 std::fs::write(p.with_extension("reuse-marker"),d.reuse_stats().reused_allocations.to_string()).unwrap();
 std::process::abort();
}
#[test]
fn crash_before_header_with_actual_reuse_keeps_previous_rows(){
 let dir=tempfile::tempdir().unwrap();let p=dir.path().join("s.atomdb");let mut d=seed(&p);
 let old=rows(&mut d,"SELECT id,word,n FROM t ORDER BY id");let g=d.stats().unwrap().generation;drop(d);
 let f=dir.path().join("fallback-before.atomdb");
 atomdb::recovery::relational(&p,&f,g-1,PW,None,b"fallback",None).unwrap();
 let mut fd=RelDb::open_encrypted(&f,b"fallback",None).unwrap();let fallback=rows(&mut fd,"SELECT id,word,n FROM t ORDER BY id");drop(fd);
 let before=std::fs::read(&p).unwrap();
 let status=Command::new(std::env::current_exe().unwrap()).args(["--exact","reused_relational_child_abort","--ignored"]).env("ATOM_REL_REUSE_CRASH_DB",&p).current_dir(dir.path()).status().unwrap();
 assert!(!status.success());assert!(p.with_extension("reuse-marker").exists());
 let after=std::fs::read(&p).unwrap();let data=4096+2*(4096+40);
 assert!(after.len()>=before.len());assert_ne!(&after[data..before.len()],&before[data..]);
 let mut d=RelDb::open_encrypted(&p,PW,None).unwrap();assert_eq!(rows(&mut d,"SELECT id,word,n FROM t ORDER BY id"),old);assert_eq!(d.check().unwrap(),(2,300));d.space_report(8*1024*1024).unwrap();drop(d);
 let f=dir.path().join("fallback-after.atomdb");atomdb::recovery::relational(&p,&f,g-1,PW,None,b"fallback",None).unwrap();
 let mut fd=RelDb::open_encrypted(&f,b"fallback",None).unwrap();assert_eq!(rows(&mut fd,"SELECT id,word,n FROM t ORDER BY id"),fallback);assert_eq!(fd.check().unwrap(),(2,300));
}
#[test]
fn crash_after_durable_header_with_actual_reuse_preserves_new_and_old_generations(){
 let dir=tempfile::tempdir().unwrap();let p=dir.path().join("s.atomdb");let mut d=seed(&p);
 let old=rows(&mut d,"SELECT id,word,n FROM t ORDER BY id");let g=d.stats().unwrap().generation;drop(d);
 let before=std::fs::read(&p).unwrap();
 let status=Command::new(std::env::current_exe().unwrap()).args(["--exact","reused_relational_child_abort","--ignored"]).env("ATOM_REL_REUSE_CRASH_DB",&p).env("ATOM_REL_REUSE_FINISH","1").current_dir(dir.path()).status().unwrap();
 assert!(!status.success());assert!(p.with_extension("reuse-marker").exists());
 let after=std::fs::read(&p).unwrap();let data=4096+2*(4096+40);
 assert!(after.len()>=before.len());assert_ne!(&after[data..before.len()],&before[data..]);
 let mut d=RelDb::open_encrypted(&p,PW,None).unwrap();assert_eq!(d.stats().unwrap().generation,g+1);
 let changed=rows(&mut d,"SELECT id FROM t WHERE word='aborted'");assert_eq!(changed.len(),20);assert_eq!(d.check().unwrap(),(2,300));drop(d);
 let f=dir.path().join("fallback.atomdb");atomdb::recovery::relational(&p,&f,g,PW,None,b"fallback",None).unwrap();
 let mut fd=RelDb::open_encrypted(&f,b"fallback",None).unwrap();assert_eq!(rows(&mut fd,"SELECT id,word,n FROM t ORDER BY id"),old);assert_eq!(fd.check().unwrap(),(2,300));
}
#[test]
fn multi_leaf_posting_tree_fences_survive_root_reuse(){
 let dir=tempfile::tempdir().unwrap();let p=dir.path().join("s.atomdb");let mut d=RelDb::create(&p,4096).unwrap();
 let mut t=d.transaction().unwrap();t.create_table("t",Schema{columns:vec![Column{name:"word".into(),data_type:Type::Text,nullable:false},Column{name:"n".into(),data_type:Type::Unsigned,nullable:false}]}).unwrap();
 t.bulk_insert_sorted("t",(0..(140*129)).map(|i|Ok(Row{id:i,values:vec![Value::Text(format!("word{}",i/129)),Value::Unsigned(i/129)]}))).unwrap();t.commit().unwrap();
 script(&mut d,"CREATE INDEX iw ON t(word); CREATE INDEX inum ON t(n);");
 for i in 0..4{script(&mut d,&format!("UPDATE t SET word='changed{i}',n={} WHERE id=0;",1000+i));}
 d.enable_page_reuse(policy()).unwrap();
 for n in 0..5{script(&mut d,&format!("BEGIN; UPDATE t SET word='changed{n}',n={} WHERE id=0; UPDATE t SET word='word2',n=2 WHERE id=130; COMMIT;",2000+n));assert_eq!(d.check().unwrap(),(1,140*129));}
 assert!(d.reuse_stats().reused_allocations>0);d.space_report(8*1024*1024).unwrap();
}
#[test]
fn journaled_and_rotatable_owning_modes_reject_reuse(){
 let dir=tempfile::tempdir().unwrap();
 #[cfg(unix)]
 {
  let p=dir.path().join("journal.atomdb");let mut d=RelDb::create_encrypted_journaled(&p,4096,PW,None).unwrap();
  script(&mut d,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n UNSIGNED);INSERT INTO t VALUES(1,3);");
  assert!(d.enable_page_reuse(policy()).is_err());assert_eq!(d.check().unwrap(),(1,1));
 }
 let p=dir.path().join("rotate.atomdb");let mut d=RelDb::create_encrypted_rotatable(&p,4096,PW,None).unwrap();
 script(&mut d,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,n UNSIGNED);INSERT INTO t VALUES(1,3);");
 assert!(d.enable_page_reuse(policy()).is_err());assert_eq!(d.check().unwrap(),(1,1));
}
#[test]
fn rel_reuse_preserves_warm_read_cache_and_never_serves_stale_reused_frame(){
 let dir=tempfile::tempdir().unwrap();let p=dir.path().join("warm.atomdb");let mut d=seed(&p);
 d.enable_page_reuse(policy()).unwrap();let mut expected=Vec::new();
 for i in 1..=150{expected.push(d.get("t",i).unwrap().unwrap().values);}
 let before=d.stats().unwrap();
 for _ in 0..3{for i in 1..=150{let mut got=Vec::new();atomdb::sql::execute_prepared(&mut d,"SELECT * FROM t WHERE id=?",&[Value::Unsigned(i)],|e|{if let Event::Row(v)=e{got=v;}Ok(())}).unwrap();assert_eq!(got[0],Value::Unsigned(i));assert_eq!(got[1..],expected[(i-1)as usize]);}}
 let after=d.stats().unwrap();assert!(after.cache_hits>before.cache_hits+100);
 let before_count=d.reuse_stats().reused_allocations;
 for i in 1..=30{script(&mut d,&format!("UPDATE t SET word='new{i}',n={i} WHERE id={i};"));}
 assert!(d.reuse_stats().reused_allocations>before_count);
 for i in 1..=30{assert_eq!(rows(&mut d,&format!("SELECT word,n FROM t WHERE id={i}")),vec![vec![Value::Text(format!("new{i}")),Value::Unsigned(i)]]);}
 assert_eq!(d.check().unwrap(),(2,300));
}
