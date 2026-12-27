use atomdb::{relational::{RelDb,Row,Schema,Type,Column,Value},sql::{self,Event},Error};
fn query(db:&mut RelDb,s:&str,p:&[Value])->Vec<Vec<Value>>{
    let mut rows=vec![];sql::execute_prepared(db,s,p,|e|{if let Event::Row(r)=e{rows.push(r);}Ok(())}).unwrap();rows
}
fn fixture()->(tempfile::TempDir,RelDb){
    let d=tempfile::tempdir().unwrap();let mut db=RelDb::create_encrypted(d.path().join("sort.atomdb"),4096,b"fixture",None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, word TEXT, n INTEGER, r REAL); INSERT INTO t VALUES(1,'မြန်မာ',-2,0.0),(2,'မြန်မာ',-2,-0.0),(3,'abc',4,2.5),(4,'zzz',NULL,NULL),(5,NULL,5,-2.0),(6,'abc',NULL,2.5); CREATE INDEX ix_word ON t(word);",|_|Ok(())).unwrap();
    (d,db)
}
#[test]
fn exact_distinct_null_signed_zero_sort_deterministic_and_prepared(){
    let(_d,mut db)=fixture();
    assert_eq!(query(&mut db,"SELECT DISTINCT word FROM t ORDER BY word ASC",&[]),vec![vec![Value::Null],vec![Value::Text("abc".into())],vec![Value::Text("zzz".into())],vec![Value::Text("မြန်မာ".into())]]);
    assert_eq!(query(&mut db,"SELECT DISTINCT r FROM t ORDER BY r DESC",&[]),vec![vec![Value::Real(2.5)],vec![Value::Real(0.)],vec![Value::Real(-2.)],vec![Value::Null]]);
    assert_eq!(query(&mut db,"SELECT id,n FROM t ORDER BY n DESC LIMIT ?",&[Value::Unsigned(3)]),vec![vec![Value::Unsigned(5),Value::Integer(5)],vec![Value::Unsigned(3),Value::Integer(4)],vec![Value::Unsigned(1),Value::Integer(-2)]]);
    assert_eq!(query(&mut db,"SELECT DISTINCT word,n FROM t WHERE word=? ORDER BY word",&[Value::Text("မြန်မာ".into())]),vec![vec![Value::Text("မြန်မာ".into()),Value::Integer(-2)]]);
    assert!(query(&mut db,"SELECT DISTINCT word FROM t LIMIT 0",&[]).is_empty());
    assert!(query(&mut db,"SELECT word FROM t WHERE word=? ORDER BY word",&[Value::Text("' OR 1=1;--".into())]).is_empty());
    assert!(matches!(&query(&mut db,"EXPLAIN SELECT DISTINCT word FROM t WHERE word='မြန်မာ' ORDER BY word",&[])[0][0],Value::Text(p)if p.contains("ENCRYPTED SPILL")&&p.contains("TEXT HASH B+ EQUALITY LOOKUP")));
    for bad in ["SELECT word FROM t ORDER BY n","SELECT DISTINCT COUNT(*) FROM t","SELECT DISTINCT word,COUNT(*) FROM t GROUP BY word","SELECT DISTINCT a.id FROM t JOIN t ON t.id=t.id","SELECT DISTINCT missing FROM t"]{
        assert!(sql::execute_script(&mut db,bad,|_|Ok(())).is_err(),"{bad}");
    }
}
#[test]
fn actual_external_spill_sql_exact_reference_and_callback_rollback(){
    let d=tempfile::tempdir().unwrap();let mut db=RelDb::create_encrypted(d.path().join("large.atomdb"),4096,b"fixture",None).unwrap();
    let mut t=db.transaction().unwrap();t.create_table("big",Schema{columns:vec![Column{name:"word".into(),data_type:Type::Text,nullable:false},Column{name:"n".into(),data_type:Type::Unsigned,nullable:false}]}).unwrap();
    let n=25_000u64;
    t.bulk_insert_sorted("big",(0..n).map(|id|Ok(Row{id,values:vec![Value::Text(format!("{:03}{}",id%257,"မြန်မာ".repeat(15))),Value::Unsigned(n-id)]}))).unwrap();t.commit().unwrap();
    // >4 MiB accounted projection state; exact external merge ordering and distinct across runs.
    let mut seen=0u64;
    sql::execute_prepared(&mut db,"SELECT id,n,word FROM big ORDER BY n ASC",&[],|e|{
        if let Event::Row(r)=e{
            let id=n-1-seen;
            assert_eq!(r,vec![Value::Unsigned(id),Value::Unsigned(seen+1),Value::Text(format!("{:03}{}",id%257,"မြန်မာ".repeat(15)))]);seen+=1;
        }Ok(())
    }).unwrap();assert_eq!(seen,n);
    let distinct=query(&mut db,"SELECT DISTINCT word FROM big ORDER BY word DESC",&[]);
    let expected=(0..257).rev().map(|g|vec![Value::Text(format!("{g:03}{}","မြန်မာ".repeat(15)))]).collect::<Vec<_>>();
    assert_eq!(distinct,expected);
    let mut rows=0;
    let result=sql::execute_script(&mut db,"INSERT INTO big VALUES(30000,'transient',0); SELECT id,n,word FROM big ORDER BY n ASC",|e|{
        if matches!(e,Event::Row(_)){rows+=1;return Err(Error::Invalid("cancel fixture"));}Ok(())
    });
    assert!(result.is_err());assert_eq!(rows,1);
    assert!(query(&mut db,"SELECT * FROM big WHERE id=30000",&[]).is_empty());
}
#[test]
fn checked_projected_row_budget_and_duplicate_amplification(){
    let(_d,mut db)=fixture();let mut t=db.transaction().unwrap();
    t.insert("t",Row{id:20,values:vec![Value::Text("x".repeat(600_000)),Value::Integer(1),Value::Real(1.)]}).unwrap();t.commit().unwrap();
    assert!(sql::execute_script(&mut db,"SELECT word,word FROM t ORDER BY word",|_|Ok(())).is_err());
    assert_eq!(query(&mut db,"SELECT COUNT(*) FROM t",&[]),vec![vec![Value::Unsigned(7)]]);
}

#[test]
fn multiple_order_keys_mixed_directions_and_ties(){
    use atomdb::{relational::{RelDb,Value},sql};
    let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("multi.atomdb"),4096).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE items(id UNSIGNED PRIMARY KEY, group_id INTEGER, title TEXT); INSERT INTO items VALUES(1,2,'z'),(2,2,'a'),(3,1,'b'),(4,2,'a'),(5,1,'a')",|_|Ok(())).unwrap();
    let mut rows=Vec::new();
    sql::execute_script(&mut db,"SELECT id,group_id,title FROM items ORDER BY group_id DESC,title ASC,id DESC",|e|{if let Event::Row(v)=e{rows.push(v)}Ok(())}).unwrap();
    assert_eq!(rows.iter().map(|r|r[0].clone()).collect::<Vec<_>>(),vec![Value::Unsigned(4),Value::Unsigned(2),Value::Unsigned(1),Value::Unsigned(5),Value::Unsigned(3)]);
}

#[test]
fn ordered_desc_posting_early_limit_exact_ties_filter_offsets_reopen(){
    let d=tempfile::tempdir().unwrap();let path=d.path().join("ordered.atomdb");
    let mut db=RelDb::create_encrypted(&path,4096,b"fixture",None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE time_rows(id UNSIGNED PRIMARY KEY, created INTEGER NOT NULL, active BOOLEAN NOT NULL, payload TEXT NOT NULL);",|_|Ok(())).unwrap();
    let mut tx=db.transaction().unwrap();
    tx.bulk_insert_sorted("time_rows",(0..5000u64).map(|i|Ok(Row{id:i,values:vec![Value::Integer((i/7)as i64),Value::Boolean(i%3!=0),Value::Text("payload".repeat(40))]}))).unwrap();
    tx.commit().unwrap();
    let q="SELECT id,created FROM time_rows WHERE active=true ORDER BY created DESC,id DESC LIMIT 20 OFFSET 7";
    let expected=query(&mut db,q,&[]);
    sql::execute_script(&mut db,"CREATE INDEX ix_created ON time_rows(created)",|_|Ok(())).unwrap();
    assert_eq!(query(&mut db,q,&[]),expected);
    let explain=query(&mut db,&format!("EXPLAIN {q}"),&[]);
    assert!(matches!(&explain[0][0],Value::Text(p)if p.contains("ORDERED DESCENDING POSTING INDEX ix_created")));
    assert_eq!(query(&mut db,"SELECT id,created FROM time_rows ORDER BY created DESC,id DESC LIMIT 0",&[]),Vec::<Vec<Value>>::new());
    drop(db);let mut db=RelDb::open_encrypted(&path,b"fixture",None).unwrap();
    assert_eq!(query(&mut db,q,&[]),expected);
    assert_eq!(db.check().unwrap(),(1,5000));
}

#[test]
fn singleton_posting_updates_reopen_and_compact(){
    let d=tempfile::tempdir().unwrap();let path=d.path().join("singles.atomdb");let compact=d.path().join("compact.atomdb");
    let mut db=RelDb::create_encrypted(&path,4096,b"fixture",None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE numbers(id UNSIGNED PRIMARY KEY,n UNSIGNED NOT NULL);",|_|Ok(())).unwrap();
    let mut tx=db.transaction().unwrap();
    tx.bulk_insert_sorted("numbers",(0..10000u64).map(|id|Ok(Row{id,values:vec![Value::Unsigned(id)]}))).unwrap();tx.commit().unwrap();
    sql::execute_script(&mut db,"CREATE INDEX ix_n ON numbers(n)",|_|Ok(())).unwrap();
    // Previously 10k singleton posting trees consumed at least 40 MiB.
    assert!(std::fs::metadata(&path).unwrap().len()<4*1024*1024);
    assert_eq!(query(&mut db,"SELECT id FROM numbers WHERE n=5",&[]),vec![vec![Value::Unsigned(5)]]);
    sql::execute_script(&mut db,"INSERT INTO numbers VALUES(10001,5); UPDATE numbers SET n=5 WHERE id=6; DELETE FROM numbers WHERE id=5; DELETE FROM numbers WHERE id=10001",|_|Ok(())).unwrap();
    assert_eq!(query(&mut db,"SELECT id FROM numbers WHERE n=5",&[]),vec![vec![Value::Unsigned(6)]]);
    assert_eq!(db.check().unwrap(),(1,9999));
    drop(db);let mut db=RelDb::open_encrypted(&path,b"fixture",None).unwrap();
    assert_eq!(query(&mut db,"SELECT id,n FROM numbers ORDER BY n DESC,id DESC LIMIT 2",&[]),vec![vec![Value::Unsigned(9999),Value::Unsigned(9999)],vec![Value::Unsigned(9998),Value::Unsigned(9998)]]);
    atomdb::compact::encrypted_relational(&mut db,&compact,b"new",None).unwrap();
    let mut c=RelDb::open_encrypted(&compact,b"new",None).unwrap();assert_eq!(c.check().unwrap(),(1,9999));
    assert_eq!(query(&mut c,"SELECT id FROM numbers WHERE n=5",&[]),vec![vec![Value::Unsigned(6)]]);
}

#[test]
fn relational_medium_inline_size_and_mutation_splits(){
    let d=tempfile::tempdir().unwrap();let path=d.path().join("medium.atomdb");
    let mut db=RelDb::create_encrypted(&path,4096,b"fixture",None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE media_rows(id UNSIGNED PRIMARY KEY, payload TEXT NOT NULL)",|_|Ok(())).unwrap();
    let mut tx=db.transaction().unwrap();
    tx.bulk_insert_sorted("media_rows",(0..10000u64).map(|id|Ok(Row{id,values:vec![Value::Text(format!("{id:08}{}", "x".repeat(780)))]}))).unwrap();tx.commit().unwrap();
    assert!(std::fs::metadata(&path).unwrap().len()<14*1024*1024);
    let mut tx=db.transaction().unwrap();
    for id in (0..10000u64).step_by(41){tx.update("media_rows",Row{id,values:vec![Value::Text(format!("{id:08}{}","y".repeat(1900)))]}).unwrap();}
    for id in (1..10000u64).step_by(43){tx.delete("media_rows",id).unwrap();}
    tx.commit().unwrap();drop(db);
    let mut db=RelDb::open_encrypted(&path,b"fixture",None).unwrap();
    let mut count=0;
    sql::execute_script(&mut db,"SELECT * FROM media_rows ORDER BY id",|e|{
        if let Event::Row(r)=e{
            let Value::Unsigned(id)=r[0] else{panic!()};
            if (id>0&&(id-1)%43==0){panic!("deleted row");}
            let text=if id%41==0{format!("{id:08}{}","y".repeat(1900))}else{format!("{id:08}{}","x".repeat(780))};
            assert_eq!(r[1],Value::Text(text));count+=1;
        }Ok(())
    }).unwrap();
    assert_eq!(db.check().unwrap(),(1,count));
}

#[test]
fn small_numeric_postings_promote_demote_exact_and_reverse_order(){
    let d=tempfile::tempdir().unwrap();let p=d.path().join("small.atomdb");let compact=d.path().join("small-copy.atomdb");
    let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
    sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, k UNSIGNED NOT NULL);",|_|Ok(())).unwrap();
    let mut tx=db.transaction().unwrap();
    tx.bulk_insert_sorted("t",(0..16000u64).map(|id|Ok(Row{id,values:vec![Value::Unsigned(id/4)]}))).unwrap();tx.commit().unwrap();
    sql::execute_script(&mut db,"CREATE INDEX ix ON t(k)",|_|Ok(())).unwrap();
    assert!(std::fs::metadata(&p).unwrap().len()<4*1024*1024);
    sql::execute_script(&mut db,"INSERT INTO t VALUES(16000,0),(16001,0),(16002,0),(16003,0),(18446744073709551615,0)",|_|Ok(())).unwrap();
    assert_eq!(query(&mut db,"SELECT id FROM t WHERE k=0",&[]).len(),9);
    sql::execute_script(&mut db,"DELETE FROM t WHERE id=1; DELETE FROM t WHERE id=16000",|_|Ok(())).unwrap();
    let got=query(&mut db,"SELECT id,k FROM t WHERE k=0 ORDER BY k DESC,id DESC LIMIT 10",&[]);
    let expected=[u64::MAX,16003,16002,16001,3,2,0].iter().map(|id|vec![Value::Unsigned(*id),Value::Unsigned(0)]).collect::<Vec<_>>();
    assert_eq!(got,expected);assert_eq!(db.check().unwrap(),(1,16003));
    atomdb::compact::encrypted_relational(&mut db,&compact,b"new",None).unwrap();drop(db);
    let mut c=RelDb::open_encrypted(&compact,b"new",None).unwrap();
    assert_eq!(query(&mut c,"SELECT id,k FROM t WHERE k=0 ORDER BY k DESC,id DESC LIMIT 10",&[]),expected);
    assert_eq!(c.check().unwrap(),(1,16003));
}
