use atomdb::{relational::{RelDb,Value,Row},sql::{execute_script,execute_prepared,Event},backup,compact,recovery};
fn script(db:&mut RelDb,s:&str){execute_script(db,s,|_|Ok(())).unwrap();}
fn rows(db:&mut RelDb,s:&str)->Vec<Vec<Value>>{let mut out=Vec::new();execute_script(db,s,|e|{if let Event::Row(r)=e{out.push(r);}Ok(())}).unwrap();out}
fn plan(db:&mut RelDb,s:&str)->String{match &rows(db,s)[0][0]{Value::Text(x)=>x.clone(),_=>panic!("expected plan")}}
#[test]
fn exact_utf8_unique_nonunique_null_prefix_and_prepared(){
    let dir=tempfile::tempdir().unwrap();let path=dir.path().join("words.atomdb");let mut db=RelDb::create(&path,4096).unwrap();
    script(&mut db,"CREATE TABLE words (id INTEGER PRIMARY KEY, word TEXT, gloss TEXT, n UNSIGNED); INSERT INTO words VALUES (1,'မြန်မာ','အနက်',7),(2,'မြန်မာ','အခြား',8),(3,'ကောင်း','အနက်',9),(4,NULL,NULL,NULL),(5,'é','unicode',10),(6,'é','unicode',11); CREATE UNIQUE INDEX ix_n ON words(n); CREATE INDEX ix_word ON words(word); CREATE INDEX ix_gloss ON words(gloss);");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM words WHERE word='မြန်မာ'"),"TEXT HASH B+ EQUALITY LOOKUP ix_word");
    assert_eq!(rows(&mut db,"SELECT id FROM words WHERE word='မြန်မာ'"),vec![vec![Value::Unsigned(1)],vec![Value::Unsigned(2)]]);
    assert_eq!(rows(&mut db,"SELECT id FROM words WHERE word='é'"),vec![vec![Value::Unsigned(5)]]);
    assert_eq!(rows(&mut db,"SELECT id FROM words WHERE word='é'"),vec![vec![Value::Unsigned(6)]]);
    assert_eq!(rows(&mut db,"SELECT id FROM words WHERE word IS NULL"),vec![vec![Value::Unsigned(4)]]);
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM words WHERE word LIKE 'မြန်%'"),"TABLE SCAN");
    assert!(execute_script(&mut db,"SELECT id FROM words WHERE word>'a'",|_|Ok(())).is_err());
    let mut p=Vec::new();execute_prepared(&mut db,"SELECT id FROM words WHERE word=?",&[Value::Text("မြန်မာ".into())],|e|{if let Event::Row(r)=e{p.push(r);}Ok(())}).unwrap();
    assert_eq!(p,vec![vec![Value::Unsigned(1)],vec![Value::Unsigned(2)]]);
    script(&mut db,"UPDATE words SET word='ကောင်း' WHERE id=2; DELETE FROM words WHERE id=1; REINDEX ix_word;");
    assert!(rows(&mut db,"SELECT id FROM words WHERE word='မြန်မာ'").is_empty());
    assert_eq!(rows(&mut db,"SELECT id FROM words WHERE word='ကောင်း'"),vec![vec![Value::Unsigned(2)],vec![Value::Unsigned(3)]]);
    assert_eq!(db.check().unwrap(),(1,5));
    drop(db);
    let mut db=RelDb::open(&path).unwrap();assert_eq!(db.check().unwrap(),(1,5));
    script(&mut db,"DROP INDEX ix_word; DROP INDEX ix_gloss;");
    assert_eq!(plan(&mut db,"EXPLAIN SELECT id FROM words WHERE n=8"),"UNIQUE B+ TREE LOOKUP ix_n");
}
#[test]
fn text_unique_creation_dml_rollback_and_singleton_promotion_demotion(){
    let dir=tempfile::tempdir().unwrap();let path=dir.path().join("words.atomdb");let mut db=RelDb::create(&path,4096).unwrap();
    script(&mut db,"CREATE TABLE t (id INTEGER PRIMARY KEY, word TEXT); INSERT INTO t VALUES(1,'same'),(2,'same');");
    assert!(execute_script(&mut db,"CREATE UNIQUE INDEX ix ON t(word)",|_|Ok(())).is_err());
    assert!(db.table("t").unwrap().indexes.is_empty());
    script(&mut db,"UPDATE t SET word='different' WHERE id=2; CREATE UNIQUE INDEX ix ON t(word); INSERT INTO t VALUES(3,NULL),(4,NULL);");
    assert_eq!(db.lookup_unique("t","word",&Value::Text("same".into())).unwrap().unwrap().id,1);
    let g=db.stats().unwrap().generation;
    assert!(execute_script(&mut db,"BEGIN; INSERT INTO t VALUES(5,'new'); UPDATE t SET word='same' WHERE id=2; COMMIT;",|_|Ok(())).is_err());
    assert_eq!(db.stats().unwrap().generation,g);assert!(db.get("t",5).unwrap().is_none());
    let mut tx=db.transaction().unwrap();
    assert!(tx.insert("t",Row{id:9,values:vec![Value::Text("same".into())]}).is_err());assert!(tx.commit().is_err());
    script(&mut db,"DROP INDEX ix; CREATE INDEX ix ON t(word); INSERT INTO t VALUES(5,'same'),(6,'same');");
    assert_eq!(rows(&mut db,"SELECT id FROM t WHERE word='same'"),vec![vec![Value::Unsigned(1)],vec![Value::Unsigned(5)],vec![Value::Unsigned(6)]]);
    script(&mut db,"DELETE FROM t WHERE id=5; DELETE FROM t WHERE id=6;");
    assert_eq!(rows(&mut db,"SELECT id FROM t WHERE word='same'"),vec![vec![Value::Unsigned(1)]]);
    script(&mut db,"DELETE FROM t WHERE id=1; INSERT INTO t VALUES(7,'same');");
    assert_eq!(rows(&mut db,"SELECT id FROM t WHERE word='same'"),vec![vec![Value::Unsigned(7)]]);
    assert_eq!(db.check().unwrap(),(1,4));
}
#[test]
fn encrypted_text_hash_lifecycle_exact_values_and_index_constraints(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("protected.atomdb");let c=dir.path().join("compact.atomdb");let a=dir.path().join("archive.atomenc");let r=dir.path().join("restore.atomdb");let old=dir.path().join("recover.atomdb");
    let mut db=RelDb::create_encrypted(&p,8192,b"source",None).unwrap();
    script(&mut db,"CREATE TABLE t (id INTEGER PRIMARY KEY, word TEXT, gloss TEXT); INSERT INTO t VALUES(1,'မြန်မာ','note'),(2,'ကောင်း','note'),(3,'အေး','later'); CREATE UNIQUE INDEX iw ON t(word); CREATE INDEX ig ON t(gloss);");
    let generation=db.stats().unwrap().generation;
    script(&mut db,"UPDATE t SET gloss='note' WHERE id=3; INSERT INTO t VALUES(4,'စကား','note');");
    compact::encrypted_relational(&mut db,&c,b"packed",None).unwrap();
    backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restored",None).unwrap();
    let mut c=RelDb::open_encrypted(&c,b"packed",None).unwrap();let mut r=RelDb::open_encrypted(&r,b"restored",None).unwrap();
    for d in [&mut c,&mut r]{
        assert_eq!(d.check().unwrap(),(1,4));
        assert_eq!(rows(d,"SELECT id FROM t WHERE gloss='note'"),vec![vec![Value::Unsigned(1)],vec![Value::Unsigned(2)],vec![Value::Unsigned(3)],vec![Value::Unsigned(4)]]);
        assert_eq!(d.lookup_unique("t","word",&Value::Text("မြန်မာ".into())).unwrap().unwrap().id,1);
        assert!(execute_script(d,"INSERT INTO t VALUES(5,'မြန်မာ','dup')",|_|Ok(())).is_err());
    }
    drop(db);
    recovery::relational(&p,&old,generation,b"source",None,b"recovered",None).unwrap();
    let mut old=RelDb::open_encrypted(&old,b"recovered",None).unwrap();
    assert_eq!(old.check().unwrap(),(1,3));
    assert_eq!(rows(&mut old,"SELECT id FROM t WHERE gloss='note'"),vec![vec![Value::Unsigned(1)],vec![Value::Unsigned(2)]]);
}
#[test]
fn small_hash_buckets_promote_demote_composite_and_fulltext_reopen(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("hash.atomdb");let c=dir.path().join("compact.atomdb");
    let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
    script(&mut db,"CREATE TABLE t (id UNSIGNED PRIMARY KEY, word TEXT, kind UNSIGNED); CREATE INDEX ix_word ON t(word); CREATE INDEX ix_tuple ON t(word,kind); CREATE FULLTEXT INDEX ix_body ON t(word);");
    let ids=[0,1,2,3,4,5,6,7,u64::MAX];
    for (n,id) in ids.iter().enumerate(){
        let mut tx=db.transaction().unwrap();tx.insert("t",Row{id:*id,values:vec![Value::Text("မြန်မာ word".into()),Value::Unsigned(7)]}).unwrap();tx.commit().unwrap();
        assert_eq!(db.check().unwrap(),(1,(n+1)as u64));
    }
    let assert_ids=|db:&mut RelDb,expect:&[u64]|{
        let mut found=vec![];db.scan_text_eq("t","word",&Value::Text("မြန်မာ word".into()),|r|{found.push(r.id);Ok(true)}).unwrap();assert_eq!(found,expect);
        let mut found=vec![];db.scan_composite_eq("t","ix_tuple",&[Value::Text("မြန်မာ word".into()),Value::Unsigned(7)],|r|{found.push(r.id);Ok(true)}).unwrap();assert_eq!(found,expect);
        let mut found=vec![];db.scan_fulltext_match("t","word","word",|r|{found.push(r.id);Ok(true)}).unwrap();assert_eq!(found,expect);
    };
    assert_ids(&mut db,&ids);
    {let mut tx=db.transaction().unwrap();tx.delete("t",u64::MAX).unwrap();tx.commit().unwrap();}
    assert_ids(&mut db,&ids[..8]);
    {let mut tx=db.transaction().unwrap();tx.delete("t",0).unwrap();tx.rollback();}
    assert_ids(&mut db,&ids[..8]);
    compact::encrypted_relational(&mut db,&c,b"new",None).unwrap();
    drop(db);let mut db=RelDb::open_encrypted(&c,b"new",None).unwrap();assert_eq!(db.check().unwrap(),(1,8));assert_ids(&mut db,&ids[..8]);
    for id in 0..7{let mut tx=db.transaction().unwrap();tx.delete("t",id).unwrap();tx.commit().unwrap();}
    assert_ids(&mut db,&[7]);assert_eq!(db.check().unwrap(),(1,1));
}
#[test]
fn delta_hash_posting_tree_promotion_sparse_fallback_and_compaction(){
    let dir=tempfile::tempdir().unwrap();let p=dir.path().join("delta.atomdb");let c=dir.path().join("compact.atomdb");
    let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
    script(&mut db,"CREATE TABLE t (id UNSIGNED PRIMARY KEY, word TEXT, kind UNSIGNED);");
    let mut ids=(0..128).collect::<Vec<u64>>();ids.push(u64::MAX);
    let sparse=(0..100).map(|x|x*(u64::MAX/100)+1000).collect::<Vec<u64>>();
    let mut tx=db.transaction().unwrap();
    for id in &ids{tx.insert("t",Row{id:*id,values:vec![Value::Text("common".into()),Value::Unsigned(7)]}).unwrap();}
    for id in &sparse{tx.insert("t",Row{id:*id,values:vec![Value::Text("sparse".into()),Value::Unsigned(8)]}).unwrap();}
    tx.commit().unwrap();
    script(&mut db,"CREATE INDEX ix_word ON t(word); CREATE INDEX ix_tuple ON t(word,kind); CREATE FULLTEXT INDEX ix_body ON t(word);");
    let assert_ids=|db:&mut RelDb,word:&str,kind:u64,expect:&[u64]|{
        let mut found=vec![];db.scan_text_eq("t","word",&Value::Text(word.into()),|r|{found.push(r.id);Ok(true)}).unwrap();assert_eq!(found,expect);
        let mut found=vec![];db.scan_composite_eq("t","ix_tuple",&[Value::Text(word.into()),Value::Unsigned(kind)],|r|{found.push(r.id);Ok(true)}).unwrap();assert_eq!(found,expect);
        let mut found=vec![];db.scan_fulltext_match("t","word",word,|r|{found.push(r.id);Ok(true)}).unwrap();assert_eq!(found,expect);
    };
    assert_ids(&mut db,"common",7,&ids);assert_ids(&mut db,"sparse",8,&sparse);assert_eq!(db.check().unwrap(),(1,229));
    let mut tx=db.transaction().unwrap();tx.delete("t",u64::MAX).unwrap();tx.commit().unwrap();
    assert_ids(&mut db,"common",7,&ids[..128]);
    let mut tx=db.transaction().unwrap();tx.insert("t",Row{id:u64::MAX,values:vec![Value::Text("common".into()),Value::Unsigned(7)]}).unwrap();tx.rollback();
    assert_ids(&mut db,"common",7,&ids[..128]);
    compact::encrypted_relational(&mut db,&c,b"new",None).unwrap();drop(db);
    let mut db=RelDb::open_encrypted(&c,b"new",None).unwrap();assert_ids(&mut db,"common",7,&ids[..128]);assert_ids(&mut db,"sparse",8,&sparse);
    assert_eq!(db.check().unwrap(),(1,228));
    let mut tx=db.transaction().unwrap();for id in 8..128{tx.delete("t",id).unwrap();}tx.commit().unwrap();
    assert_ids(&mut db,"common",7,&ids[..8]);assert_eq!(db.check().unwrap(),(1,108));
}
