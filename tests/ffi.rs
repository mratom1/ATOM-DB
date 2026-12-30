use atomdb::ffi::*;
use atomdb::relational::Value;
use std::{ffi::c_void, ptr, slice};
fn open(p:&str,flags:u32,pw:&[u8],key:&[u8])->(i32,u64){
 let mut h=0;
 let rc=unsafe{atomdb_open(p.as_ptr(),p.len(),flags,0,pw.as_ptr(),pw.len(),key.as_ptr(),key.len(),&mut h)};
 (rc,h)
}
fn raw_put(h:u64,k:u64,b:&[u8])->i32{unsafe{atomdb_raw_put(h,k,b.as_ptr(),b.len())}}
fn sql(h:u64,s:&str,v:&[AtomValue],cb:SqlCallback,user:*mut c_void)->i32{
 unsafe{atomdb_sql(h,s.as_ptr(),s.len(),v.as_ptr(),v.len(),cb,user)}
}
fn val(tag:u32)->AtomValue{AtomValue{tag,reserved:0,integer:0,unsigned:0,real:0.,bytes:ptr::null(),len:0}}
struct Data{h:u64,seen:Vec<(u64,Vec<u8>)>,reentry:i32,cancel:bool}
unsafe extern "C" fn read(user:*mut c_void,k:u64,p:*const u8,n:usize)->i32{
 let d=unsafe{&mut *(user as *mut Data)};
 d.seen.push((k,unsafe{slice::from_raw_parts(p,n)}.to_vec()));
 d.reentry=raw_put(d.h,99,b"unexpected");i32::from(d.cancel)
}
#[test]
fn raw_encryption_ownership_reentry_and_invalid_handles() {
 let dir=tempfile::tempdir().unwrap();let path=dir.path().join("raw.atomdb");let p=path.to_str().unwrap();
 let key=[7u8;32];let (rc,h)=open(p,CREATE|ENCRYPTED,b"fixture",&key);assert_eq!(rc,OK);assert_ne!(h,0);
 assert_eq!(raw_put(h,0,b""),OK);assert_eq!(raw_put(h,u64::MAX,"မြန်မာ".as_bytes()),OK);
 let mut d=Data{h,seen:vec![],reentry:0,cancel:false};
 let user=&mut d as *mut _ as *mut c_void;
 assert_eq!(unsafe{atomdb_raw_scan(h,0,u64::MAX,Some(read),user)},OK);
 assert_eq!(d.seen,vec![(0,vec![]),(u64::MAX,"မြန်မာ".as_bytes().to_vec())]);assert_eq!(d.reentry,BUSY);
 d.cancel=true;assert_eq!(unsafe{atomdb_raw_scan(h,0,u64::MAX,Some(read),user)},CANCELLED);
 assert_eq!(atomdb_close(h),OK);assert_eq!(atomdb_close(h),INVALID);assert_eq!(raw_put(h,0,b""),INVALID);
 assert_ne!(open(p,ENCRYPTED,b"wrong",&key).0,OK);
 assert_ne!(open(p,ENCRYPTED,b"fixture",&[8u8;32]).0,OK);
 let (rc,h2)=open(p,ENCRYPTED,b"fixture",&key);assert_eq!(rc,OK);assert_ne!(h,h2);
 assert_eq!(atomdb_raw_delete(h2,u64::MAX),OK);assert_eq!(atomdb_raw_delete(h2,u64::MAX),NOT_FOUND);
 assert_eq!(atomdb_close(h2),OK);
}
#[derive(Default)]
struct SqlData { rows:Vec<Vec<(u32,String)>>, commits:usize, cancel:bool }
unsafe extern "C" fn events(user:*mut c_void,e:*const AtomEvent)->i32{
 let d=unsafe{&mut *(user as *mut SqlData)};let e=unsafe{&*e};
 if e.kind==ROW{
  let vs=unsafe{slice::from_raw_parts(e.values,e.count)};
  d.rows.push(vs.iter().map(|v|(v.tag,match v.tag{
   TEXT|BLOB=>String::from_utf8_lossy(unsafe{slice::from_raw_parts(v.bytes,v.len)}).into_owned(),INTEGER=>v.integer.to_string(),UNSIGNED|BOOLEAN=>v.unsigned.to_string(),REAL=>v.real.to_string(),_=>String::new()
  })).collect());
 }
 if e.kind==TRANSACTION{d.commits+=1;return 1;}
 i32::from(d.cancel&&e.kind==AFFECTED)
}
#[test]
fn typed_relational_and_cancelled_mutation_rollback(){
 let dir=tempfile::tempdir().unwrap();let p=dir.path().join("rel.atomdb");let p=p.to_str().unwrap();
 let (rc,h)=open(p,CREATE|RELATIONAL|ENCRYPTED,b"fixture",b"");assert_eq!(rc,OK);
 let mut d=SqlData::default();let user=&mut d as *mut _ as *mut c_void;
 assert_eq!(sql(h,"CREATE TABLE terms (id UNSIGNED PRIMARY KEY, word TEXT, n INTEGER, b BOOLEAN, raw BLOB, r REAL, nil TEXT)",&[],Some(events),user),OK);
 let text="မြန်မာ; DELETE FROM terms".as_bytes();let blob=b"bin\0ary";
 let mut p=[val(UNSIGNED),val(TEXT),val(INTEGER),val(BOOLEAN),val(BLOB),val(REAL),val(NULL)];
 p[0].unsigned=u64::MAX;p[1].bytes=text.as_ptr();p[1].len=text.len();p[2].integer=-4;p[3].unsigned=1;p[4].bytes=blob.as_ptr();p[4].len=blob.len();p[5].real=3.25;
 assert_eq!(sql(h,"INSERT INTO terms VALUES (?, ?, ?, ?, ?, ?, ?)", &p,Some(events),user),OK);
 assert_eq!(sql(h,"SELECT * FROM terms WHERE id = ?", &p[..1],Some(events),user),OK);
 assert_eq!(d.rows,vec![vec![(UNSIGNED,u64::MAX.to_string()),(TEXT,String::from_utf8_lossy(text).into_owned()),(INTEGER,"-4".into()),(BOOLEAN,"1".into()),(BLOB,String::from_utf8_lossy(blob).into_owned()),(REAL,"3.25".into()),(NULL,String::new())]]);
 assert_eq!(d.commits,3);d.cancel=true;
 assert_eq!(sql(h,"DELETE FROM terms WHERE id = ?", &p[..1],Some(events),user),CANCELLED);
 let mut t=0;let mut r=0;assert_eq!(unsafe{atomdb_check(h,&mut t,&mut r)},OK);assert_eq!((t,r),(1,1));
 assert_eq!(raw_put(h,0,b""),INVALID);
 p[1].reserved=1;assert_eq!(sql(h,"INSERT INTO terms VALUES (?, ?, ?, ?, ?, ?, ?)",&p,None,ptr::null_mut()),INVALID);
 let need=unsafe{atomdb_last_error(ptr::null_mut(),0)};assert!(need>1);let mut tiny=[255u8;4];
 assert_eq!(unsafe{atomdb_last_error(tiny.as_mut_ptr(),tiny.len())},need);assert_eq!(tiny[3],0);
 assert_eq!(atomdb_close(h),OK);
}
#[test]
fn bad_buffers_flags_and_lengths_are_rejected(){
 let mut h=55;
 assert_eq!(unsafe{atomdb_open(ptr::null(),1,0,0,ptr::null(),0,ptr::null(),0,&mut h)},INVALID);assert_eq!(h,0);
 assert_eq!(unsafe{atomdb_raw_put(0,0,ptr::null(),100)},INVALID);
 assert_eq!(unsafe{atomdb_sql(0,ptr::null(),0,ptr::null(),usize::MAX,None,ptr::null_mut())},INVALID);
 assert_eq!(unsafe{atomdb_check(0,ptr::null_mut(),ptr::null_mut())},INVALID);
}

#[test]
fn native_abi_enforces_default_and_check_atomically(){
 let dir=tempfile::tempdir().unwrap();let p=dir.path().join("constraints.atomdb");let (rc,h)=open(p.to_str().unwrap(),CREATE|RELATIONAL,b"",b"");assert_eq!(rc,OK);
 let mut d=SqlData::default();let user=&mut d as *mut _ as *mut c_void;
 assert_eq!(sql(h,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, n INTEGER NOT NULL DEFAULT 7 CHECK(n>=0))",&[],Some(events),user),OK);
 assert_eq!(sql(h,"INSERT INTO t(id) VALUES(1)",&[],Some(events),user),OK);
 assert_eq!(sql(h,"INSERT INTO t(id,n) VALUES(2,1),(3,-1)",&[],Some(events),user),INVALID);
 assert_eq!(sql(h,"UPDATE t SET n=-1 WHERE id=1",&[],Some(events),user),INVALID);
 assert_eq!(sql(h,"SELECT n FROM t WHERE id=1",&[],Some(events),user),OK);
 assert_eq!(d.rows,vec![vec![(INTEGER,"7".into())]]);
 let mut tables=0;let mut count=0;assert_eq!(unsafe{atomdb_check(h,&mut tables,&mut count)},OK);assert_eq!((tables,count),(1,1));assert_eq!(atomdb_close(h),OK);
}

#[test]
fn uuid_extended_abi_exact_bytes_and_legacy_fail_closed(){
 unsafe extern "C" fn capture(user:*mut c_void,event:*const AtomEvent)->i32{
  let e=unsafe{&*event};
  if e.kind==ROW{
   assert_eq!(e.count,1);
   let v=unsafe{&*e.values};assert_eq!(v.tag,UUID);assert_eq!(v.len,16);
   let out=unsafe{&mut *(user as *mut Vec<Vec<u8>>)};
   out.push(unsafe{slice::from_raw_parts(v.bytes,v.len)}.to_vec());
  }
  0
 }
 let dir=tempfile::tempdir().unwrap();let p=dir.path().join("uuid.atomdb");
 let (rc,h)=open(p.to_str().unwrap(),CREATE|RELATIONAL|ENCRYPTED,b"fixture",b"");assert_eq!(rc,OK);
 assert_eq!(sql(h,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,uid UUID)",&[],None,ptr::null_mut()),OK);
 let bytes=[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,255];
 let mut u=val(UUID);u.bytes=bytes.as_ptr();u.len=16;
 let query="INSERT INTO t VALUES(1,?)";
 assert_eq!(sql(h,query,&[u],None,ptr::null_mut()),INVALID);
 assert_eq!(unsafe{atomdb_sql_v2(h,query.as_ptr(),query.len(),&u,1,None,ptr::null_mut())},OK);
 let mut captures:Vec<Vec<u8>>=vec![];let user=&mut captures as *mut _ as *mut c_void;
 let query="SELECT uid FROM t WHERE id=1";
 assert_eq!(sql(h,query,&[],Some(capture),user),INVALID);assert!(captures.is_empty());
 assert_eq!(unsafe{atomdb_sql_v2(h,query.as_ptr(),query.len(),ptr::null(),0,Some(capture),user)},OK);
 assert_eq!(captures,vec![bytes.to_vec()]);
 for size in [0,15,17]{let mut bad=u;bad.len=size;let q="INSERT INTO t VALUES(2,?)";assert_eq!(unsafe{atomdb_sql_v2(h,q.as_ptr(),q.len(),&bad,1,None,ptr::null_mut())},INVALID);}
 let mut bad=u;bad.bytes=ptr::null();let q="INSERT INTO t VALUES(2,?)";assert_eq!(unsafe{atomdb_sql_v2(h,q.as_ptr(),q.len(),&bad,1,None,ptr::null_mut())},INVALID);
 let (mut tables,mut records)=(0,0);assert_eq!(unsafe{atomdb_check(h,&mut tables,&mut records)},OK);assert_eq!((tables,records),(1,1));assert_eq!(atomdb_close(h),OK);
}

#[test]
fn decimal_type_capabilities_and_legacy_abi_stays_fail_closed(){
 use atomdb::relational::Decimal;
 unsafe extern "C" fn capture(user:*mut c_void,event:*const AtomEvent)->i32{
  let e=unsafe{&*event};if e.kind==ROW{
   let v=unsafe{&*e.values};assert_eq!(e.count,1);assert_eq!(v.tag,DECIMAL);assert_eq!(v.len,17);
   let out=unsafe{&mut *(user as *mut Vec<Vec<u8>>)};out.push(unsafe{slice::from_raw_parts(v.bytes,v.len)}.to_vec());
  }0
 }
 let d=tempfile::tempdir().unwrap();let p=d.path().join("decimal.atomdb");
 let(rc,h)=open(p.to_str().unwrap(),CREATE|RELATIONAL,b"",b"");assert_eq!(rc,OK);
 assert_eq!(sql(h,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,d DECIMAL)",&[],None,ptr::null_mut()),OK);
 let value=Decimal::parse("12345678901234567890.123456789").unwrap();let mut param=val(DECIMAL);param.bytes=value.as_bytes().as_ptr();param.len=17;
 let q="INSERT INTO t VALUES(1,?)";
 assert_eq!(unsafe{atomdb_sql_v2(h,q.as_ptr(),q.len(),&param,1,None,ptr::null_mut())},INVALID);
 assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),&param,1,SUPPORTED_TYPES,None,ptr::null_mut())},OK);
 let mut out:Vec<Vec<u8>>=vec![];let user=&mut out as *mut _ as *mut c_void;let q="SELECT d FROM t";
 assert_eq!(unsafe{atomdb_sql_v2(h,q.as_ptr(),q.len(),ptr::null(),0,Some(capture),user)},INVALID);assert!(out.is_empty());
 assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),ptr::null(),0,SUPPORTED_TYPES,Some(capture),user)},OK);assert_eq!(out,vec![value.as_bytes().to_vec()]);
 let q="INSERT INTO t VALUES(2,?)";let mut malformed=[0u8;17];malformed[16]=1;
 for len in [16,17,18]{let mut bad=param;bad.bytes=malformed.as_ptr();bad.len=len;assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),&bad,1,SUPPORTED_TYPES,None,ptr::null_mut())},INVALID);}
 assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),&param,1,1<<63,None,ptr::null_mut())},INVALID);
 let(mut tables,mut records)=(0,0);assert_eq!(unsafe{atomdb_check(h,&mut tables,&mut records)},OK);assert_eq!((tables,records),(1,1));assert_eq!(atomdb_close(h),OK);
}

#[test]
fn temporal_capabilities_negative_epoch_and_bounds(){
 unsafe extern "C" fn capture(user:*mut c_void,event:*const AtomEvent)->i32{
  let e=unsafe{&*event};if e.kind==ROW{
   let vs=unsafe{slice::from_raw_parts(e.values,e.count)};
   assert_eq!(vs.len(),3);assert_eq!(vs[0].tag,DATE);assert_eq!(vs[1].tag,TIME);assert_eq!(vs[2].tag,TIMESTAMP);
   let out=unsafe{&mut *(user as *mut Vec<(i64,u64,i64)>)};out.push((vs[0].integer,vs[1].unsigned,vs[2].integer));
  }0
 }
 let d=tempfile::tempdir().unwrap();let p=d.path().join("temporal.atomdb");
 let(rc,h)=open(p.to_str().unwrap(),CREATE|RELATIONAL,b"",b"");assert_eq!(rc,OK);
 assert_eq!(sql(h,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,d DATE,t TIME,s TIMESTAMP)",&[],None,ptr::null_mut()),OK);
 let mut params=[val(DATE),val(TIME),val(TIMESTAMP)];params[0].integer=-1;params[1].unsigned=86_399_999_999;params[2].integer=-1;let q="INSERT INTO t VALUES(1,?,?,?)";
 assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),params.as_ptr(),3,DECIMAL_TYPES,None,ptr::null_mut())},INVALID);
 assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),params.as_ptr(),3,SUPPORTED_TYPES,None,ptr::null_mut())},OK);
 let mut seen:Vec<(i64,u64,i64)>=vec![];let user=&mut seen as *mut _ as *mut c_void;let q="SELECT d,t,s FROM t";
 assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),ptr::null(),0,DECIMAL_TYPES,Some(capture),user)},INVALID);
 assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),ptr::null(),0,SUPPORTED_TYPES,Some(capture),user)},OK);
 assert_eq!(seen,vec![(-1,86_399_999_999,-1)]);
 let q="INSERT INTO t VALUES(2,?,?,?)";params[0].integer=i64::MAX;
 assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),params.as_ptr(),3,SUPPORTED_TYPES,None,ptr::null_mut())},INVALID);params[0].integer=-1;params[1].unsigned=86_400_000_000;
 assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),params.as_ptr(),3,SUPPORTED_TYPES,None,ptr::null_mut())},INVALID);params[1].unsigned=0;params[2].integer=i64::MAX;
 assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),params.as_ptr(),3,SUPPORTED_TYPES,None,ptr::null_mut())},INVALID);
 let(mut t,mut r)=(0,0);assert_eq!(unsafe{atomdb_check(h,&mut t,&mut r)},OK);assert_eq!((t,r),(1,1));assert_eq!(atomdb_close(h),OK);
}

#[test]
fn json_type_mask_exact_utf8_and_malformed_binding(){
 unsafe extern "C" fn capture(user:*mut c_void,event:*const AtomEvent)->i32{
  let e=unsafe{&*event};if e.kind==ROW{
   let v=unsafe{&*e.values};assert_eq!(e.count,1);assert_eq!(v.tag,JSON);
   unsafe{&mut *(user as *mut Vec<Vec<u8>>)}.push(unsafe{slice::from_raw_parts(v.bytes,v.len)}.to_vec());
  }0
 }
 let d=tempfile::tempdir().unwrap();let p=d.path().join("json.atomdb");
 let(rc,h)=open(p.to_str().unwrap(),CREATE|RELATIONAL,b"",b"");assert_eq!(rc,OK);
 assert_eq!(sql(h,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,doc JSON)",&[],None,ptr::null_mut()),OK);
 let raw=r#"{"မြန်မာ":"စာ","n":123456789012345678901234567890.0,"n":2}"#.as_bytes();let mut v=val(JSON);v.bytes=raw.as_ptr();v.len=raw.len();
 let q="INSERT INTO t VALUES(1,?)";
 assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),&v,1,TEMPORAL_TYPES,None,ptr::null_mut())},INVALID);
 assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),&v,1,SUPPORTED_TYPES,None,ptr::null_mut())},OK);
 let mut out:Vec<Vec<u8>>=vec![];let user=&mut out as *mut _ as *mut c_void;let q="SELECT doc FROM t";
 assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),ptr::null(),0,TEMPORAL_TYPES,Some(capture),user)},INVALID);assert!(out.is_empty());
 assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),ptr::null(),0,SUPPORTED_TYPES,Some(capture),user)},OK);assert_eq!(out,vec![raw.to_vec()]);
 let q="INSERT INTO t VALUES(2,?)";
 for raw in [b"[1,]".as_slice(),b"\xff",b"01"]{v.bytes=raw.as_ptr();v.len=raw.len();assert_eq!(unsafe{atomdb_sql_with_types(h,q.as_ptr(),q.len(),&v,1,SUPPORTED_TYPES,None,ptr::null_mut())},INVALID);}
 let(mut tables,mut rows)=(0,0);assert_eq!(unsafe{atomdb_check(h,&mut tables,&mut rows)},OK);assert_eq!((tables,rows),(1,1));assert_eq!(atomdb_close(h),OK);
}

#[test]
fn studio_native_backup_restore_new_destination_and_exact_rows(){
 let d=tempfile::tempdir().unwrap();let source=d.path().join("source.atomdb");let archive=d.path().join("archive.atomenc");let dest=d.path().join("restore.atomdb");
 let (rc,h)=open(source.to_str().unwrap(),CREATE|RELATIONAL|ENCRYPTED,b"source",b"");assert_eq!(rc,OK);
 assert_eq!(sql(h,"CREATE TABLE t(id UNSIGNED PRIMARY KEY AUTOINCREMENT,v TEXT); INSERT INTO t(v) VALUES('one'),('two'); DELETE FROM t WHERE id=2",&[],None,ptr::null_mut()),OK);
 let a=archive.to_str().unwrap();let b=dest.to_str().unwrap();
 assert_eq!(unsafe{atomdb_rel_backup(h,a.as_ptr(),a.len(),b"archive".as_ptr(),7,ptr::null(),0)},OK);
 assert_ne!(unsafe{atomdb_rel_backup(h,a.as_ptr(),a.len(),b"archive".as_ptr(),7,ptr::null(),0)},OK);
 assert_ne!(unsafe{atomdb_restore_encrypted(a.as_ptr(),a.len(),b.as_ptr(),b.len(),b"wrong".as_ptr(),5,ptr::null(),0,b"restored".as_ptr(),8,ptr::null(),0)},OK);assert!(!dest.exists());
 assert_eq!(unsafe{atomdb_restore_encrypted(a.as_ptr(),a.len(),b.as_ptr(),b.len(),b"archive".as_ptr(),7,ptr::null(),0,b"restored".as_ptr(),8,ptr::null(),0)},OK);
 assert_ne!(unsafe{atomdb_restore_encrypted(a.as_ptr(),a.len(),b.as_ptr(),b.len(),b"archive".as_ptr(),7,ptr::null(),0,b"restored".as_ptr(),8,ptr::null(),0)},OK);
 assert_eq!(atomdb_close(h),OK);let mut restored=atomdb::relational::RelDb::open_encrypted(dest,b"restored",None).unwrap();
 assert_eq!(restored.check().unwrap(),(1,1));assert_eq!(restored.table("t").unwrap().auto_high_water,Some(2));
 let mut tx=restored.transaction().unwrap();assert_eq!(tx.insert_auto("t",vec![Some(Value::Text("three".into()))]).unwrap(),3);tx.commit().unwrap();
}

#[test]
fn native_read_only_gate_rejects_writes_scripts_and_owner_plaintext_bypass(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("plain.atomdb");
 let(rc,h)=open(p.to_str().unwrap(),CREATE|RELATIONAL,b"",b"");assert_eq!(rc,OK);
 assert_eq!(sql(h,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO t VALUES(1,'first')",&[],None,ptr::null_mut()),OK);
 let ro=|q:&str|unsafe{atomdb_sql_read_only(h,q.as_ptr(),q.len(),ptr::null(),0,SUPPORTED_TYPES,None,ptr::null_mut())};
 for q in ["SHOW TABLES","DESCRIBE t","SELECT v FROM t","EXPLAIN ANALYZE SELECT id FROM t"]{assert_eq!(ro(q),OK,"{q}");}
 for q in ["INSERT INTO t VALUES(2,'no')","UPDATE t SET v='no' WHERE id=1","DELETE FROM t WHERE id=1","DROP TABLE t","ALTER TABLE t ADD COLUMN n INTEGER","SELECT id FROM t; DELETE FROM t WHERE id=1"]{assert_eq!(ro(q),INVALID,"{q}");}
 let(mut tables,mut records)=(0,0);assert_eq!(unsafe{atomdb_check(h,&mut tables,&mut records)},OK);assert_eq!((tables,records),(1,1));assert_eq!(atomdb_close(h),OK);
}

#[cfg(unix)]
#[test]
fn encrypted_relational_journal_opt_in_abi_and_reopen(){
 let dir=tempfile::tempdir().unwrap();let path=dir.path().join("rel-journal.atomdb");let p=path.to_str().unwrap();
 assert_eq!(open(p,CREATE|RELATIONAL|JOURNALED,b"",b"").0,INVALID);assert!(!path.exists());
 let (rc,h)=open(p,CREATE|RELATIONAL|ENCRYPTED|JOURNALED,b"fixture",b"");assert_eq!(rc,OK);
 assert_eq!(sql(h,"CREATE TABLE t (id UNSIGNED PRIMARY KEY, v TEXT); INSERT INTO t VALUES(1,'မြန်မာ');", &[], None, ptr::null_mut()),OK);
 assert!(!atomdb::journal::sidecar_path(&path).unwrap().exists());
 assert_eq!(atomdb_close(h),OK);
 let (rc,h)=open(p,RELATIONAL|ENCRYPTED|JOURNALED,b"fixture",b"");assert_eq!(rc,OK);
 let mut tables=0u64;let mut records=0u64;
 assert_eq!(unsafe{atomdb_check(h,&mut tables,&mut records)},OK);assert_eq!((tables,records),(1,1));assert_eq!(atomdb_close(h),OK);
}

#[test]
fn remote_abi_capability_and_invalid_inputs_fail_closed(){
 let expected=if cfg!(feature="server-pq"){2}else if cfg!(feature="server"){1}else{0};
 assert_eq!(atomdb_remote_capability(),expected);
 let mut h=42u64;
 let rc=unsafe{atomdb_remote_open(ptr::null(),0,ptr::null(),0,ptr::null(),0,ptr::null(),0,ptr::null(),0,ptr::null(),0,ptr::null(),0,1000,&mut h)};
 assert_eq!(rc,INVALID);assert_eq!(h,0);
 assert_ne!(unsafe{atomdb_remote_query(u64::MAX,b"SELECT id FROM t".as_ptr(),16,ptr::null(),0,BASE_TYPES,1,1024,None,ptr::null_mut())},OK);
}
#[test]
fn local_buffer_budgets_bounded_and_do_not_change_durable_rows(){
 let d=tempfile::tempdir().unwrap();
 for (name,flags) in [("raw",CREATE|ENCRYPTED),("rel",CREATE|RELATIONAL|ENCRYPTED)]{
  let path=d.path().join(name);let (rc,h)=open(path.to_str().unwrap(),flags,b"fixture",b"");assert_eq!(rc,OK);
  assert_eq!(atomdb_configure_buffers(h,0,4096),OK);
  assert_eq!(atomdb_configure_buffers(h,32<<20,8<<20),OK);
  assert_eq!(atomdb_configure_buffers(h,65<<20,8<<20),INVALID);
  assert_eq!(atomdb_configure_buffers(h,8<<20,0),INVALID);
  assert_eq!(atomdb_configure_buffers(h,8<<20,65<<20),INVALID);
  if flags&RELATIONAL!=0{assert_eq!(sql(h,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO t VALUES (1,'မြန်မာ')",&[],None,ptr::null_mut()),OK);}
  else{assert_eq!(raw_put(h,1,b"hello"),OK);}
  let (mut tables,mut records)=(0,0);assert_eq!(unsafe{atomdb_check(h,&mut tables,&mut records)},OK);assert_eq!(records,1);
  assert_eq!(atomdb_configure_buffers(h,0,8<<20),OK);assert_eq!(unsafe{atomdb_check(h,&mut tables,&mut records)},OK);assert_eq!(records,1);
  assert_eq!(atomdb_close(h),OK);assert_eq!(atomdb_configure_buffers(h,8<<20,8<<20),INVALID);
  let (rc,h)=open(path.to_str().unwrap(),flags&!CREATE,b"fixture",b"");assert_eq!(rc,OK);assert_eq!(unsafe{atomdb_check(h,&mut tables,&mut records)},OK);assert_eq!(records,1);assert_eq!(atomdb_close(h),OK);
 }
}
#[test]
fn relational_reuse_abi_opt_in_bounds_and_mode_fences(){
 let d=tempfile::tempdir().unwrap();let p=d.path().join("r.atomdb");let (rc,h)=open(p.to_str().unwrap(),CREATE|RELATIONAL|ENCRYPTED,b"fixture",b"");assert_eq!(rc,OK);
 assert_eq!(atomdb_enable_relational_reuse(h,1,32768,1),INVALID);
 assert_eq!(sql(h,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO t VALUES(1,'a'),(2,'b'); UPDATE t SET v='changed' WHERE id=1; UPDATE t SET v='again' WHERE id=2;",&[],None,ptr::null_mut()),OK);
 assert_eq!(atomdb_enable_relational_reuse(h,8*1024*1024,32768,1),OK);
 let mut r=AtomReuseStats{available:0,reused_allocations:0,refreshes:0,promoted_after_commit:0,bitmap_limited:0,reserved:0};
 assert_eq!(unsafe{atomdb_relational_reuse_stats(h,&mut r)},OK);assert_eq!(r.refreshes,1);assert!(r.available>0);
 assert_eq!(sql(h,"UPDATE t SET v='later' WHERE id=1;",&[],None,ptr::null_mut()),OK);
 assert_eq!(unsafe{atomdb_relational_reuse_stats(h,&mut r)},OK);assert!(r.reused_allocations>0);assert_eq!(r.promoted_after_commit,0);
 assert_eq!(unsafe{atomdb_relational_reuse_stats(h,ptr::null_mut())},INVALID);assert_eq!(atomdb_close(h),OK);assert_eq!(atomdb_enable_relational_reuse(h,8*1024*1024,32768,1),INVALID);
 let (rc,h)=open(d.path().join("raw").to_str().unwrap(),CREATE,b"",b"");assert_eq!(rc,OK);assert_eq!(atomdb_enable_relational_reuse(h,8*1024*1024,32768,1),INVALID);assert_eq!(atomdb_close(h),OK);
}


#[test]
fn direct_relational_point_get_exact_types_missing_cancel_and_no_mutation(){
 let dir=tempfile::tempdir().unwrap();let path=dir.path().join("point.atomdb");let p=path.to_str().unwrap();
 let (rc,h)=open(p,CREATE|RELATIONAL|ENCRYPTED,b"fixture",b"");assert_eq!(rc,OK);
 assert_eq!(sql(h,"CREATE TABLE t(id UNSIGNED PRIMARY KEY, n TEXT, b BLOB, u UNSIGNED); INSERT INTO t VALUES(18446744073709551615,'မြန်မာ',X'00ff',42)",&[],None,ptr::null_mut()),OK);
 let mut d=SqlData::default();let user=(&mut d as *mut SqlData).cast::<c_void>();
 let get=|table:&str,id,mask,cb|unsafe{atomdb_relational_get(h,table.as_ptr(),table.len(),id,mask,cb,user)};
 assert_eq!(get("t",u64::MAX,BASE_TYPES,Some(events)),OK);assert_eq!(d.rows.len(),1);assert_eq!(d.rows[0][0],(UNSIGNED,u64::MAX.to_string()));assert_eq!(d.rows[0][1],(TEXT,"မြန်မာ".into()));assert_eq!(d.commits,0);
 assert_eq!(get("t",0,BASE_TYPES,Some(events)),NOT_FOUND);assert_eq!(get("missing",0,BASE_TYPES,Some(events)),INVALID);assert_eq!(get("t",u64::MAX,0,Some(events)),INVALID);assert_eq!(get("t",u64::MAX,BASE_TYPES,None),INVALID);
 unsafe extern "C" fn cancel_row(_: *mut c_void,e:*const AtomEvent)->i32{assert_eq!(unsafe{&*e}.kind,ROW);1}
 assert_eq!(get("t",u64::MAX,BASE_TYPES,Some(cancel_row)),CANCELLED);
 struct Reentry{handle:u64,status:i32}
 unsafe extern "C" fn try_mutation(user:*mut c_void,_:*const AtomEvent)->i32{
  let r=unsafe{&mut *(user as *mut Reentry)};
  r.status=sql(r.handle,"DELETE FROM t",&[],None,ptr::null_mut());0
 }
 let mut reentry=Reentry{handle:h,status:-1};
 assert_eq!(unsafe{atomdb_relational_get(h,b"t".as_ptr(),1,u64::MAX,BASE_TYPES,Some(try_mutation),(&mut reentry as *mut Reentry).cast())},OK);
 assert_eq!(reentry.status,BUSY);
 let(mut tables,mut rows)=(0,0);assert_eq!(unsafe{atomdb_check(h,&mut tables,&mut rows)},OK);assert_eq!((tables,rows),(1,1));
 assert_eq!(atomdb_close(h),OK);assert_eq!(get("t",u64::MAX,BASE_TYPES,Some(events)),INVALID);
 let (rc,raw)=open(dir.path().join("raw.atomdb").to_str().unwrap(),CREATE,b"",b"");assert_eq!(rc,OK);
 assert_eq!(unsafe{atomdb_relational_get(raw,b"t".as_ptr(),1,0,BASE_TYPES,Some(events),user)},INVALID);assert_eq!(atomdb_close(raw),OK);
}

#[test]
fn full_width_projection_and_wide_abi_keep_order_types_and_duplicate_columns() {
 let d=tempfile::tempdir().unwrap();let p=d.path().join("wide.atomdb");
 let(rc,h)=open(p.to_str().unwrap(),CREATE|RELATIONAL,b"",b"");assert_eq!(rc,OK);
 let schema=(0..40).map(|i|format!("c{i} TEXT")).collect::<Vec<_>>().join(",");
 assert_eq!(sql(h,&format!("CREATE TABLE wide(id INTEGER PRIMARY KEY,{schema})"),&[],None,ptr::null_mut()),OK);
 let fields=(0..40).map(|i|format!("'row-{i}-မြန်မာ'")).collect::<Vec<_>>().join(",");
 assert_eq!(sql(h,&format!("INSERT INTO wide VALUES(1,{fields})"),&[],None,ptr::null_mut()),OK);
 let mut out=SqlData::default();let user=&mut out as *mut _ as *mut c_void;
 assert_eq!(sql(h,"SELECT * FROM wide",&[],Some(events),user),OK);
 assert_eq!(out.rows[0].len(),41);assert_eq!(out.rows[0][0],(UNSIGNED,"1".into()));
 for i in 0..40{assert_eq!(out.rows[0][i+1],(TEXT,format!("row-{i}-မြန်မာ")));}
 out.rows.clear();
 assert_eq!(sql(h,"SELECT c39,c0,c39,id FROM wide",&[],Some(events),user),OK);
 assert_eq!(out.rows[0],vec![(TEXT,"row-39-မြန်မာ".into()),(TEXT,"row-0-မြန်မာ".into()),(TEXT,"row-39-မြန်မာ".into()),(UNSIGNED,"1".into())]);
 assert_eq!(atomdb_close(h),OK);
}
