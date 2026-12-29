use atomdb::{relational::{RelDb,Value,Row},sql,snapshot::SharedRelDb,packed_reuse::ReusePolicy};
use std::{path::Path,process::Command};
const PW:&[u8]=b"shared reuse fixture";
fn policy()->ReusePolicy{ReusePolicy{bitmap_bytes:8*1024*1024,free_page_limit:32768,refresh_growth_pages:1}}
fn seed(path:&Path)->RelDb{
    let mut db=RelDb::create_encrypted(path,4096,PW,None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, word TEXT, n UNSIGNED, payload BLOB);",|_|Ok(())).unwrap();
    let mut tx=db.transaction().unwrap();
    for i in 1..=250{tx.insert("t",Row{id:i,values:vec![Value::Text(format!("word{}",i%13)),Value::Unsigned(i),Value::Blob(vec![i as u8;8000])]}).unwrap();}
    tx.commit().unwrap();sql::execute_script(&mut db,"CREATE INDEX iw ON t(word); CREATE INDEX inum ON t(n);",|_|Ok(())).unwrap();
    for j in 0..4{sql::execute_script(&mut db,&format!("UPDATE t SET n={} WHERE id=1; UPDATE t SET word='past{j}' WHERE id=2",500+j),|_|Ok(())).unwrap();}
    db
}
#[test]
fn shared_pinned_roots_survive_reused_frames_and_reopen(){
    let dir=tempfile::tempdir().unwrap();let path=dir.path().join("shared.atomdb");
    let shared=SharedRelDb::new(seed(&path)).unwrap();
    let old=shared.snapshot().unwrap();let clone=old.clone();
    let old1=old.get("t",1).unwrap().unwrap();let old2=old.get("t",2).unwrap().unwrap();
    shared.enable_snapshot_page_reuse(policy()).unwrap();
    let first=shared.snapshot_reuse_stats().unwrap().0.available;
    assert!(first>0);
    let mut newer=None;
    for i in 0..16{
        shared.local_atomic_batch("UPDATE t SET word=?,payload=? WHERE id=?; UPDATE t SET n=? WHERE id=?",
            &[Value::Text(format!("now{i}")),Value::Blob(vec![i as u8;9500]),Value::Unsigned(1),Value::Unsigned(900+i),Value::Unsigned(2)],|_|Ok(())).unwrap();
        assert_eq!(old.get("t",1).unwrap().unwrap(),old1);
        assert_eq!(old.get("t",2).unwrap().unwrap(),old2);
        if i==4{let s=shared.snapshot().unwrap();let last=s.get("t",1).unwrap().unwrap();newer=Some((s,last));}
        if let Some((s,last))=newer.as_ref(){assert_eq!(s.get("t",1).unwrap().unwrap(),*last);}
        assert_eq!(shared.check().unwrap(),(1,250));
    }
    let mut old_index=Vec::new();old.scan_text_eq("t","word",&old1.values[0],|r|{old_index.push(r.id);Ok(true)}).unwrap();
    assert!(old_index.contains(&1));
    let (stats,pins)=shared.snapshot_reuse_stats().unwrap();assert_eq!(pins,2);
    assert!(stats.reused_allocations>0);assert!(stats.refreshes>1);
    drop(old);assert_eq!(clone.get("t",1).unwrap().unwrap(),old1);
    drop(clone);drop(newer);assert_eq!(shared.snapshot_reuse_stats().unwrap().1,0);
    for i in 0..4{shared.sql(&format!("UPDATE t SET n={} WHERE id=3",2000+i),|_|Ok(())).unwrap();}
    let final1=shared.get("t",1).unwrap().unwrap();drop(shared);
    let mut db=RelDb::open_encrypted(&path,PW,None).unwrap();assert_eq!(db.get("t",1).unwrap().unwrap(),final1);assert_eq!(db.check().unwrap(),(1,250));
}
#[test]
fn journaled_and_rotatable_shared_reuse_rejected(){
    let dir=tempfile::tempdir().unwrap();
    let db=RelDb::create_encrypted_rotatable(dir.path().join("rot"),4096,PW,None).unwrap();
    let shared=SharedRelDb::new(db).unwrap();assert!(shared.enable_snapshot_page_reuse(policy()).is_err());
    #[cfg(unix)]{
        let db=RelDb::create_encrypted_journaled(dir.path().join("journal"),4096,PW,None).unwrap();
        let shared=SharedRelDb::new(db).unwrap();assert!(shared.enable_snapshot_page_reuse(policy()).is_err());
    }
}
#[test]
#[ignore="intentional shared reuse abort child"]
fn shared_reuse_crash_child(){
    let path=std::env::var("ATOM_SHARED_REUSE_CRASH").unwrap();
    let mut db=RelDb::open_encrypted(&path,PW,None).unwrap();db.configure_buffers(4096*8,4096*4).unwrap();
    let shared=SharedRelDb::new(db).unwrap();
    let snap=shared.snapshot().unwrap();shared.enable_snapshot_page_reuse(policy()).unwrap();
    let commit=std::env::var_os("ATOM_SHARED_REUSE_COMMIT").is_some();
    shared.write(|tx|{
        for i in 1..=40{tx.update("t",Row{id:i,values:vec![Value::Text("after".into()),Value::Unsigned(42),Value::Blob(vec![9;16000])]} )?;}
        if !commit{std::process::abort();}
        Ok(())
    }).unwrap();
    assert!(shared.snapshot_reuse_stats().unwrap().0.reused_allocations>0);
    assert_ne!(snap.get("t",1).unwrap().unwrap(),shared.get("t",1).unwrap().unwrap());
    std::process::abort();
}
#[test]
fn process_abort_with_pinned_snapshot_preserves_both_durable_headers(){
    for commit in [false,true]{
        let dir=tempfile::tempdir().unwrap();let p=dir.path().join("shared");
        let mut db=seed(&p);let g=db.stats().unwrap().generation;let prior=db.get("t",1).unwrap().unwrap();drop(db);
        let before=std::fs::read(&p).unwrap();
        let mut cmd=Command::new(std::env::current_exe().unwrap());cmd.args(["--exact","shared_reuse_crash_child","--ignored"]).env("ATOM_SHARED_REUSE_CRASH",&p).current_dir(dir.path());
        if commit{cmd.env("ATOM_SHARED_REUSE_COMMIT","1");}
        let status=cmd.status().unwrap();assert!(!status.success());
        let after=std::fs::read(&p).unwrap();let data=4096+2*(4096+40);
        assert!(after.len()>=before.len());
        assert_ne!(&before[data..],&after[data..before.len()],"expected actual reused frame writes");
        let mut db=RelDb::open_encrypted(&p,PW,None).unwrap();assert_eq!(db.stats().unwrap().generation,g+u64::from(commit));
        assert_eq!(db.check().unwrap(),(1,250));
        if commit{assert_eq!(db.get("t",1).unwrap().unwrap().values[0],Value::Text("after".into()));}
        else{assert_eq!(db.get("t",1).unwrap().unwrap(),prior);}
        drop(db);
        if commit{let out=dir.path().join("fallback");atomdb::recovery::relational(&p,&out,g,PW,None,b"fallback",None).unwrap();
            let mut fb=RelDb::open_encrypted(&out,b"fallback",None).unwrap();assert_eq!(fb.get("t",1).unwrap().unwrap(),prior);assert_eq!(fb.check().unwrap(),(1,250));}
    }
}
