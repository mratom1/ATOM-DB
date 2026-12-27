use atomdb::{relational::{RelDb,Json,Value,Type,Schema,Column,Row},sql::{self,Event},backup,compact};
fn j(s:&str)->Value{Value::Json(Json::parse(s).unwrap())}
fn exec(db:&mut RelDb,s:&str,p:&[Value])->Vec<Vec<Value>>{
 let mut rows=vec![];
 sql::execute_prepared(db,s,p,|e|{if let Event::Row(v)=e{rows.push(v);}Ok(())}).unwrap();rows
}
fn script(db:&mut RelDb,s:&str){sql::execute_script(db,s,|_|Ok(())).unwrap();}
#[test]
fn exact_document_bytes_and_sql_null_are_distinct(){
 let d=tempfile::tempdir().unwrap();let path=d.path().join("json.atomdb");
 let mut db=RelDb::create_encrypted(&path,4096,b"fixture",None).unwrap();
 script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, doc JSON DEFAULT '{}', kind TEXT);");
 let raw=r#"{"မြန်မာ":"စာ","n":123456789012345678901234567890.0,"x":1,"x":2}"#;
 for(id,doc)in [(1,j(raw)),(2,j("null")),(3,Value::Null),(4,j("{}")),(5,j("{ }"))]{
  exec(&mut db,"INSERT INTO t VALUES(?,?,?)",&[Value::Unsigned(id),doc,Value::Text("a".into())]);
 }
 assert_eq!(exec(&mut db,"SELECT doc FROM t WHERE id=1",&[]),vec![vec![j(raw)]]);
 assert_eq!(exec(&mut db,"SELECT id FROM t WHERE doc IS NULL",&[]),vec![vec![Value::Unsigned(3)]]);
 assert_eq!(exec(&mut db,"SELECT id FROM t WHERE doc='null'",&[]),vec![vec![Value::Unsigned(2)]]);
 script(&mut db,"CREATE UNIQUE INDEX ix_doc ON t(doc); CREATE INDEX ix_pair ON t(kind,doc);");
 assert_eq!(exec(&mut db,"EXPLAIN SELECT id FROM t WHERE doc=?",&[j(raw)]),vec![vec![Value::Text("JSON EXACT BYTES HASH B+ EQUALITY LOOKUP ix_doc".into())]]);
 assert_eq!(exec(&mut db,"SELECT id FROM t WHERE doc=? AND kind=?",&[j("{ }"),Value::Text("a".into())]),vec![vec![Value::Unsigned(5)]]);
 for q in ["INSERT INTO t VALUES(6,'{invalid}','a')","INSERT INTO t VALUES(6,'{}','a')","UPDATE t SET doc='[1,]' WHERE id=1","SELECT id FROM t WHERE doc>'{}'","SELECT SUM(doc) FROM t"]{
  let g=db.stats().unwrap().generation;assert!(sql::execute_script(&mut db,q,|_|Ok(())).is_err(),"{q}");assert_eq!(db.stats().unwrap().generation,g);
 }
 assert!(sql::execute_prepared(&mut db,"SELECT id FROM t WHERE doc=?",&[Value::Text("{}".into())],|_|Ok(())).is_err());
 script(&mut db,"ALTER TABLE t ADD COLUMN more JSON DEFAULT '{\"x\":1}'");
 assert_eq!(exec(&mut db,"SELECT more FROM t WHERE id=1",&[]),vec![vec![j(r#"{"x":1}"#)]]);
 assert_eq!(db.check().unwrap(),(1,5));
 drop(db);let mut db=RelDb::open_encrypted(&path,b"fixture",None).unwrap();
 assert_eq!(db.check().unwrap(),(1,5));assert_eq!(exec(&mut db,"SELECT doc FROM t WHERE id=1",&[]),vec![vec![j(raw)]]);
}
#[test]
fn encrypted_sort_backup_compaction_preserve_json_and_reject_invalid_type(){
 let d=tempfile::tempdir().unwrap();
 let mut db=RelDb::create_encrypted(d.path().join("source.atomdb"),4096,b"fixture",None).unwrap();
 let n=30_000u64;
 let value=|id:u64| j(&format!(r#"{{"n":{:05},"text":"{}"}}"#,id+10_000,"မြန်မာ".repeat(2)));
 let mut tx=db.transaction().unwrap();
 tx.create_table("t",Schema{columns:vec![Column{name:"doc".into(),data_type:Type::Json,nullable:false}]}).unwrap();
 tx.bulk_insert_sorted("t",(0..n).map(|id|Ok(Row{id,values:vec![value(id)]}))).unwrap();tx.commit().unwrap();
 let mut seen=0;sql::execute_script(&mut db,"SELECT doc FROM t ORDER BY doc DESC",|e|{if let Event::Row(v)=e{assert_eq!(v,vec![value(n-1-seen)]);seen+=1;}Ok(())}).unwrap();assert_eq!(seen,n);
 let c=d.path().join("compact.atomdb");let a=d.path().join("archive.enc");let r=d.path().join("restore.atomdb");
 compact::encrypted_relational(&mut db,&c,b"pack",None).unwrap();
 backup::relational(&mut db,&a,b"archive",None).unwrap();backup::restore_encrypted(&a,&r,b"archive",None,b"restore",None).unwrap();
 for(path,pw)in [(&c,b"pack".as_slice()),(&r,b"restore".as_slice())]{
  let mut copy=RelDb::open_encrypted(path,pw,None).unwrap();assert_eq!(copy.check().unwrap(),(1,n));
  let mut seen=0;copy.scan("t",0,u64::MAX,|row|{assert_eq!(row.id,seen);assert_eq!(row.values,vec![value(seen)]);seen+=1;Ok(true)}).unwrap();assert_eq!(seen,n);
 }
}

#[test]
fn bounded_json_paths_preserve_fragment_and_decode_unicode(){
 use atomdb::relational::JsonPath;
 let raw=r#" { "a":{"n":1}, "\u0061":{"n":2.00,"list":[true,null,{"မြန်မာ":"စာ \uD83D\uDE00"}]}, "dup":{"x":5},"dup":{} } "#;
 let j=Json::parse(raw).unwrap();
 let p=|s:&str|JsonPath::parse(s).unwrap();
 assert_eq!(j.extract(&p("$.a.n")).unwrap(),Some("2.00"));
 assert_eq!(j.scalar_text(&p("$.a.list[0]")).unwrap().as_deref(),Some("true"));
 assert_eq!(j.extract(&p("$.a.list[1]")).unwrap(),Some("null"));
 assert!(j.scalar_text(&p("$.a.list[1]")).unwrap().is_none());
 assert_eq!(j.scalar_text(&p(r#"$.a.list[2]["မြန်မာ"]"#)).unwrap().as_deref(),Some("စာ 😀"));
 assert_eq!(j.scalar_text(&p(r#"$.a.list[2]["\u1019\u103c\u1014\u103a\u1019\u102c"]"#)).unwrap().as_deref(),Some("စာ 😀"));
 assert!(j.extract(&p("$.dup.x")).unwrap().is_none());
 assert!(j.extract(&p("$.a.n.x")).unwrap().is_none());
 assert_eq!(j.extract(&p("$")).unwrap(),Some(raw.trim()));
 for invalid in ["a","$.","$.*","$..a","$[-1]","$[01]","$[4294967296]","$[]","$[\"\\uD800\"]","$[\"x\" ]","$x"]{assert!(JsonPath::parse(invalid).is_err(),"{invalid:?}");}
 assert!(JsonPath::parse("$").is_ok());
 assert!(JsonPath::parse(&["$",&".x".repeat(65)].concat()).is_err());
 assert!(JsonPath::parse(&["$[\"",&"x".repeat(4096),"\"]"].concat()).is_err());
}
#[test]
fn json_sql_filter_projection_index_residual_and_reopen(){
 let d=tempfile::tempdir().unwrap();let path=d.path().join("json-path.atomdb");let mut db=RelDb::create_encrypted(&path,4096,b"fixture",None).unwrap();
 script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, doc JSON, kind TEXT); CREATE INDEX ix_kind ON t(kind);");
 let a=r#"{"name":"မြန်မာ","n":1.00,"a":[true,null],"q":"\uD83D\uDE00","dup":{"v":"old"},"dup":{}}"#;
 let b=r#"{"name":"other","n":1,"a":[]}"#;
 for (id,doc,kind) in [(1,j(a),"x"),(2,j(b),"x"),(3,Value::Null,"y"),(4,j("null"),"z")]{exec(&mut db,"INSERT INTO t VALUES(?,?,?)",&[Value::Unsigned(id),doc,Value::Text(kind.into())]);}
 assert_eq!(exec(&mut db,"SELECT id, JSON_VALUE(doc,'$.name'),JSON_EXTRACT(doc,'$.n') FROM t WHERE id=1",&[]),vec![vec![Value::Unsigned(1),Value::Text("မြန်မာ".into()),j("1.00")]]);
 assert_eq!(exec(&mut db,"SELECT JSON_VALUE(doc,?) FROM t WHERE id=?",&[Value::Text("$.q".into()),Value::Unsigned(1)]),vec![vec![Value::Text("😀".into())]]);
 assert_eq!(exec(&mut db,"SELECT id FROM t WHERE JSON_VALUE(doc,'$.n')='1.00'",&[]),vec![vec![Value::Unsigned(1)]]);
 assert_eq!(exec(&mut db,"SELECT id FROM t WHERE JSON_EXTRACT(doc,'$.n')='1'",&[]),vec![vec![Value::Unsigned(2)]]);
 assert_eq!(exec(&mut db,"SELECT id FROM t WHERE JSON_VALUE(doc,'$.a[1]') IS NULL ORDER BY id",&[]),vec![vec![Value::Unsigned(1)],vec![Value::Unsigned(2)],vec![Value::Unsigned(3)],vec![Value::Unsigned(4)]]);
 assert_eq!(exec(&mut db,"SELECT id FROM t WHERE JSON_EXTRACT(doc,'$.a[1]') IS NULL ORDER BY id",&[]),vec![vec![Value::Unsigned(2)],vec![Value::Unsigned(3)],vec![Value::Unsigned(4)]]);
 assert_eq!(exec(&mut db,"SELECT id FROM t WHERE kind='x' AND JSON_VALUE(doc,'$.name')=?",&[Value::Text("မြန်မာ".into())]),vec![vec![Value::Unsigned(1)]]);
 assert_eq!(exec(&mut db,"EXPLAIN SELECT JSON_VALUE(doc,'$.name') FROM t WHERE kind='x' AND JSON_VALUE(doc,'$.name')='မြန်မာ'",&[]),vec![vec![Value::Text("TEXT HASH B+ EQUALITY LOOKUP ix_kind".into())]]);
 assert_eq!(exec(&mut db,"SELECT COUNT(*) FROM t WHERE JSON_VALUE(doc,'$.name') IS NULL",&[]),vec![vec![Value::Unsigned(2)]]);
 for q in ["SELECT JSON_VALUE(kind,'$.a') FROM t","SELECT id FROM t WHERE JSON_VALUE(doc,'$[*]')='x'","SELECT id FROM t WHERE JSON_VALUE(doc,'$.a')=7","SELECT id FROM t WHERE JSON_VALUE(doc,'$.a')>'x'","SELECT DISTINCT JSON_EXTRACT(doc,'$.a') FROM t","SELECT JSON_VALUE(doc,'$.a'),COUNT(*) FROM t GROUP BY kind"]{
  let g=db.stats().unwrap().generation;assert!(sql::execute_script(&mut db,q,|_|Ok(())).is_err(),"{q}");assert_eq!(db.stats().unwrap().generation,g);
 }
 assert_eq!(db.check().unwrap(),(1,4));drop(db);
 let mut db=RelDb::open_encrypted(&path,b"fixture",None).unwrap();
 assert_eq!(exec(&mut db,"SELECT JSON_EXTRACT(doc,'$') FROM t WHERE id=1",&[]),vec![vec![j(a)]]);
}

#[test]
fn json_path_projection_bound_and_parser_fuzz(){
 use atomdb::relational::JsonPath;
 let d=tempfile::tempdir().unwrap();let mut db=RelDb::create_encrypted(d.path().join("big.json.atomdb"),4096,b"fixture",None).unwrap();
 script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, doc JSON)");
 let payload=format!("\"{}\"","a".repeat((1024*1024)-2));
 exec(&mut db,"INSERT INTO t VALUES(?,?)",&[Value::Unsigned(1),j(&payload)]);
 let q=format!("SELECT {} FROM t WHERE id=1",vec!["JSON_EXTRACT(doc,'$')";17].join(","));
 let g=db.stats().unwrap().generation;
 let mut row_count=0;
 assert!(sql::execute_script(&mut db,&q,|e|{if matches!(e,Event::Row(_)){row_count+=1;}Ok(())}).is_err());
 assert_eq!(row_count,0);assert_eq!(db.stats().unwrap().generation,g);
 let doc=Json::parse(r#"{"a":[{"b":"\uD83D\uDE00"}],"a":[{"b":"last"}]}"#).unwrap();
 let alphabet=b"$[]\".\\u0123456789abcxyz_- *{}";let mut state=17u64;
 for len in 0..10000{
  let mut candidate=String::new();for _ in 0..len%64{
   state=state.wrapping_mul(6364136223846793005).wrapping_add(1);
   candidate.push(alphabet[(state.rotate_left(11)as usize)%alphabet.len()] as char);
  }
  if let Ok(path)=JsonPath::parse(&candidate){let _=doc.extract(&path).unwrap();}
 }
 let depth=64;let doc=Json::parse(&["[".repeat(depth),"1".into(),"]".repeat(depth)].concat()).unwrap();
 let p=JsonPath::parse(&["$".to_owned(),"[0]".repeat(depth)].concat()).unwrap();
 assert_eq!(doc.extract(&p).unwrap(),Some("1"));
}
