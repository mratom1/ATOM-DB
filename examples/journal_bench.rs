use atomdb::{Db,journal::{JournalDb,sidecar_path}};
use std::time::Instant;
fn payload(k:u64)->[u8;64]{let mut v=[0;64];v[..8].copy_from_slice(&k.to_le_bytes());v}
fn main(){
    let n:u64=std::env::args().nth(1).expect("records").parse().unwrap();
    let batch:u64=std::env::args().nth(2).unwrap_or("1000".into()).parse().unwrap();
    assert!(n>0&&batch>0);
    let d=tempfile::tempdir().unwrap();let a=d.path().join("cow.atomdb");let b=d.path().join("journal.atomdb");
    let pw=b"fixture only";
    let mut ordinary=Db::create_encrypted(&a,4096,pw,None).unwrap();
    let mut journal=JournalDb::create(&b,4096,pw,None).unwrap();
    let t=Instant::now();
    let mut key=0;
    while key<n{
        let end=key.saturating_add(batch).min(n);
        let mut tx=ordinary.transaction().unwrap();
        for k in key..end{tx.put(k,&payload(k)).unwrap();}
        tx.commit().unwrap();key=end;
    }
    let normal_s=t.elapsed().as_secs_f64();
    let t=Instant::now();key=0;
    while key<n{
        let end=key.saturating_add(batch).min(n);
        journal.write(|tx|{for k in key..end{tx.put(k,&payload(k))?;}Ok(())}).unwrap();
        key=end;
    }
    let journal_s=t.elapsed().as_secs_f64();
    let m1=ordinary.stats().unwrap();let m2=journal.stats().unwrap();drop(ordinary);drop(journal);
    assert!(!sidecar_path(&b).unwrap().exists());
    let mut p=Db::open_encrypted(&a,pw,None).unwrap();let mut q=Db::open_encrypted(&b,pw,None).unwrap();
    let t=Instant::now();let mut count=0;
    let mut x=p.cursor().unwrap();let mut y=q.cursor().unwrap();
    loop{
        match(x.next(),y.next()){
            (None,None)=>break,
            (Some(a),Some(b))=>{let (k,v)=a.unwrap();let (kk,vv)=b.unwrap();assert_eq!(k,count);assert_eq!(k,kk);assert_eq!(v,payload(k));assert_eq!(v,vv);count+=1;},
            _=>panic!("different record counts"),
        }
    }
    let verify_s=t.elapsed().as_secs_f64();assert_eq!(count,n);
    println!("records={n} batch={batch} commits={} cow_insert_s={normal_s:.6} journal_insert_s={journal_s:.6} exact_rows={count} compare_s={verify_s:.6} cow_physical={} journal_physical={} pending_intent=false",m1.generation,m1.physical_file_bytes,m2.physical_file_bytes);
}
