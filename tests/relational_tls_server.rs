#![cfg(all(feature="server",unix))]
use atomdb::{relational::{RelDb,Value},remote_sql,server::{self,Options,RelClient,Role,Server,Users},snapshot::SharedRelDb,sql};
use std::{fs,path::{Path,PathBuf},process::Command,net::SocketAddr,sync::{Arc,Barrier,atomic::{AtomicBool,Ordering}},thread,time::Duration};
const READ:&[u8]=b"fixture reader password";
const WRITE:&[u8]=b"fixture writer password";
const ADMIN:&[u8]=b"fixture admin password";
const OTHER:&[u8]=b"fixture private reader";
const TIMEOUT:Duration=Duration::from_secs(10);

fn openssl(args:&[&str]){
    let o=Command::new("openssl").args(args).output().unwrap();
    assert!(o.status.success(),"cert generation failed: {}",String::from_utf8_lossy(&o.stderr));
}
fn certs(d:&Path)->(PathBuf,PathBuf,PathBuf){
    let ca=d.join("ca.pem");let ca_key=d.join("ca.key");let crt=d.join("server.pem");let key=d.join("server.key");let csr=d.join("server.csr");let ext=d.join("extensions");
    let s=|p:&Path|p.to_str().unwrap().to_owned();
    openssl(&["req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=ATOM DB Rel QA CA","-addext","basicConstraints=critical,CA:TRUE","-keyout",&s(&ca_key),"-out",&s(&ca)]);
    openssl(&["req","-newkey","rsa:2048","-nodes","-subj","/CN=localhost","-keyout",&s(&key),"-out",&s(&csr)]);
    fs::write(&ext,"subjectAltName=DNS:localhost\nbasicConstraints=critical,CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n").unwrap();
    openssl(&["x509","-req","-in",&s(&csr),"-CA",&s(&ca),"-CAkey",&s(&ca_key),"-CAcreateserial","-days","1","-extfile",&s(&ext),"-out",&s(&crt)]);
    (ca,crt,key)
}
struct Fixture{_dir:tempfile::TempDir,ca:PathBuf,audit:PathBuf,db:SharedRelDb,addr:SocketAddr,stop:Arc<AtomicBool>,worker:Option<thread::JoinHandle<atomdb::Result<()>>>}
impl Fixture{
    fn new()->Self{Self::setup(false)}
    fn setup(fk:bool)->Self{Self::setup_with_auto(fk,false)}
    fn setup_with_auto(fk:bool,auto:bool)->Self{Self::setup_with_work(fk,auto,None)}
    fn setup_with_work(fk:bool,auto:bool,work:Option<u64>)->Self{
        let d=tempfile::tempdir().unwrap();let (ca,crt,key)=certs(d.path());
        let mut local=RelDb::create_encrypted(d.path().join("data.atomdb"),4096,b"fixture storage",None).unwrap();
        sql::execute_script(&mut local,"CREATE TABLE public_data (id UNSIGNED PRIMARY KEY, word TEXT, n INTEGER DEFAULT 0 CHECK(n>=-100), raw BLOB); CREATE TABLE private_data (id UNSIGNED PRIMARY KEY, word TEXT); INSERT INTO public_data VALUES(0,'မြန်မာ',-4,x'00ff'),(18446744073709551615,'😀',7,x'01'); INSERT INTO private_data VALUES(1,'private fixture'); CREATE INDEX ix_word ON public_data(word); CREATE INDEX ix_n_one ON public_data(n) WHERE n=1;",|_|Ok(())).unwrap();
        if fk{sql::execute_script(&mut local,"CREATE TABLE fk_p(id UNSIGNED PRIMARY KEY,n TEXT); CREATE TABLE fk_c(id UNSIGNED PRIMARY KEY,pid UNSIGNED DEFAULT 1 REFERENCES fk_p(id)); INSERT INTO fk_p VALUES(1,'hidden'),(2,'other');",|_|Ok(())).unwrap();}
        if auto{sql::execute_script(&mut local,"CREATE TABLE ids_source(id UNSIGNED PRIMARY KEY AUTOINCREMENT,v TEXT NOT NULL); INSERT INTO ids_source(v) VALUES('first');",|_|Ok(())).unwrap();}
        let db=SharedRelDb::new(local).unwrap();
        // bounded result tests: 12 small rows and one larger than frame budget
        for i in 1..=12{db.prepared("INSERT INTO public_data VALUES (?, ?, ?, ?)",&[Value::Unsigned(i),Value::Text(format!("row{i}")),Value::Integer(i as i64),Value::Blob(vec![0,1])],|_|Ok(())).unwrap();}
        db.prepared("INSERT INTO public_data VALUES (?, ?, ?, ?)",&[Value::Unsigned(100),Value::Text("large".into()),Value::Integer(100),Value::Blob(vec![0x42;8192])],|_|Ok(())).unwrap();
        let mut users=Users::new().unwrap();
        let mut public=vec!["PUBLIC_DATA".into()];if auto{public.push("ids_source".into());}
        users.add_relational("reader",Role::ReadOnly,READ,&public).unwrap();
        users.add_relational("writer",Role::Writer,WRITE,&public).unwrap();
        users.add_relational("admin",Role::Admin,ADMIN,&[]).unwrap();
        users.add_relational("other",Role::ReadOnly,OTHER,&["private_data".into()]).unwrap();
        users.add("legacy",Role::ReadOnly,b"legacy fixture password").unwrap(); // no ACL = deny relational reads
        if fk{
            users.add_relational("child_only",Role::Writer,WRITE,&["fk_c".into()]).unwrap();
            users.add_relational("parent_only",Role::Writer,WRITE,&["fk_p".into()]).unwrap();
            users.add_relational("both",Role::Writer,WRITE,&["fk_p".into(),"fk_c".into()]).unwrap();
        }
        let store=d.path().join("users");users.save_new(&store).unwrap();
        let text=fs::read_to_string(&store).unwrap();assert!(text.starts_with("ATOMDB-AUTH2"));assert!(text.contains(if auto{"\tids_source,public_data\n"}else{"\tpublic_data\n"}));
        assert!(!text.contains(std::str::from_utf8(READ).unwrap()));
        let audit=d.path().join("audit");let mut opts=Options::default();
        opts.attempts_per_window=100;opts.max_connections=8;opts.max_value_bytes=4096;opts.max_query_rows=100;opts.max_query_bytes=8192;if let Some(n)=work{opts.max_query_work=n;}
        let mut invalid=Users::new().unwrap();invalid.add_relational("missing",Role::ReadOnly,READ,&["absent".into()]).unwrap();
        assert!(Server::bind_relational("127.0.0.1:0".parse().unwrap(),db.clone(),invalid,server::tls_config_relational(&crt,&key).unwrap(),d.path().join("bad-audit"),opts.clone()).is_err());
        let s=Server::bind_relational("127.0.0.1:0".parse().unwrap(),db.clone(),Users::load(&store).unwrap(),server::tls_config_relational(&crt,&key).unwrap(),&audit,opts).unwrap();
        let addr=s.local_addr().unwrap();let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();let worker=thread::spawn(move||s.serve(flag));
        Self{_dir:d,ca,audit,db,addr,stop,worker:Some(worker)}
    }
    fn client(&self,user:&str,pw:&[u8])->RelClient{
        let mut c=RelClient::connect(self.addr,"localhost",&self.ca,TIMEOUT).unwrap();
        assert_eq!(c.authenticate(user,pw).unwrap().status,server::OK);c
    }
    fn shutdown(&mut self){self.stop.store(true,Ordering::Release);self.worker.take().unwrap().join().unwrap().unwrap();}
}
impl Drop for Fixture{fn drop(&mut self){self.stop.store(true,Ordering::Release);if let Some(t)=self.worker.take(){let _=t.join();}}}
fn execute(c:&mut RelClient,s:&str,params:&[Value])->(u8,Vec<remote_sql::RemoteEvent>){
    let mut events=vec![];
    let status=c.execute(s,params,100,8192,|e|{events.push(e);Ok(true)}).unwrap();
    (status,events)
}
fn denied(c:&mut RelClient,sql:&str,params:&[Value]){
    let (status,events)=execute(c,sql,params);assert_eq!(status,server::DENIED,"{sql}");assert!(events.is_empty());
}
fn invalid(c:&mut RelClient,sql:&str,params:&[Value]){
    let (status,events)=execute(c,sql,params);
    assert!(matches!(status,server::INVALID|server::DENIED),"{sql} status={status}");
    assert!(events.is_empty());
}
#[test]
fn actual_relational_tls_ast_table_acl_and_typed_injection_no_bypass(){
    let mut f=Fixture::new();
    assert!(server::Client::connect(f.addr,"localhost",&f.ca,TIMEOUT).is_err()); // raw ALPN mismatch
    assert!(RelClient::connect(f.addr,"wrong.example",&f.ca,TIMEOUT).is_err());
    let mut reader=f.client("reader",READ);
    let (st,events)=execute(&mut reader,"SELECT * FROM PUBLIC_DATA WHERE id=?",&[Value::Unsigned(u64::MAX)]);
    assert_eq!(st,server::OK);
    let row=events.iter().find(|e|e.kind==remote_sql::ROW).unwrap();
    assert_eq!(row.values,vec![Value::Unsigned(u64::MAX),Value::Text("😀".into()),Value::Integer(7),Value::Blob(vec![1])]);
    assert_eq!(execute(&mut reader,"SELECT word FROM public_data WHERE n=1",&[]).1.iter().find(|e|e.kind==remote_sql::ROW).unwrap().values,vec![Value::Text("row1".into())]);
    assert_eq!(execute(&mut reader,"SELECT word FROM public_data WHERE n=2",&[]).1.iter().find(|e|e.kind==remote_sql::ROW).unwrap().values,vec![Value::Text("row2".into())]);
    denied(&mut reader,"SELECT SUM(n) FROM public_data",&[]);
    denied(&mut reader,"SELECT word FROM public_data WHERE word MATCH 'row1'",&[]);
    denied(&mut reader,"EXPLAIN SELECT word FROM public_data WHERE word MATCH 'row1'",&[]);
    denied(&mut reader,"CREATE FULLTEXT INDEX ix_remote ON public_data(word)",&[]);
    denied(&mut reader,"SELECT word FROM public_data WHERE n=1 AND word='row1'",&[]);
    denied(&mut reader,"EXPLAIN SELECT word FROM public_data WHERE n=1 AND word='row1'",&[]);
    denied(&mut reader,"SELECT DISTINCT word FROM public_data",&[]);
    denied(&mut reader,"SELECT word FROM public_data ORDER BY word",&[]);
    denied(&mut reader,"EXPLAIN SELECT DISTINCT word FROM public_data",&[]);
    denied(&mut reader,"SELECT public_data.word,private_data.word FROM public_data JOIN private_data ON public_data.id=private_data.id",&[]);
    denied(&mut reader,"EXPLAIN SELECT public_data.word FROM public_data JOIN private_data ON public_data.id=private_data.id",&[]);
    denied(&mut reader,"SELECT word,COUNT(*) FROM public_data GROUP BY word",&[]);
    denied(&mut reader,"SELECT * FROM private_data",&[]);
    denied(&mut reader,"EXPLAIN SELECT * FROM private_data",&[]);
    denied(&mut reader,"SELECT * FROM missing_table",&[]);
    denied(&mut reader,"INSERT INTO public_data VALUES (999,'no',1,x'00')",&[]);
    denied(&mut reader,"DELETE FROM public_data WHERE id=0",&[]);
    denied(&mut reader,"UPDATE public_data SET word='no' WHERE id=0",&[]);
    invalid(&mut reader,"SELECT * FROM 'public_data'",&[]);
    invalid(&mut reader,"SELECT * FROM ?",&[Value::Text("public_data".into())]);
    invalid(&mut reader,"SELECT * FROM public_data; SELECT * FROM private_data",&[]);
    invalid(&mut reader,"SELECT * FROM public_data JOIN private_data",&[]);
    invalid(&mut reader,"BEGIN; SELECT * FROM public_data; COMMIT",&[]);
    assert_eq!(reader.quit().unwrap().status,server::OK);drop(reader);
    let mut legacy=f.client("legacy",b"legacy fixture password");denied(&mut legacy,"SELECT * FROM public_data",&[]);legacy.quit().unwrap();drop(legacy);
    let mut other=f.client("other",OTHER);denied(&mut other,"SELECT * FROM public_data",&[]);assert_eq!(execute(&mut other,"SELECT word FROM private_data",&[]).0,server::OK);other.quit().unwrap();drop(other);
    let mut writer=f.client("writer",WRITE);
    denied(&mut writer,"INSERT INTO private_data(id,word) VALUES(80,'no')",&[]);
    invalid(&mut writer,"INSERT INTO public_data(id,n) VALUES(81,-101)",&[]);
    assert_eq!(execute(&mut writer,"INSERT INTO public_data(id,word) VALUES(81,'default')",&[]).0,server::OK);
    let (st,events)=execute(&mut writer,"SELECT n FROM public_data WHERE id=81",&[]);
    assert_eq!(st,server::OK);assert_eq!(events.iter().find(|e|e.kind==remote_sql::ROW).unwrap().values,vec![Value::Integer(0)]);
    invalid(&mut writer,"UPDATE public_data SET n=-101 WHERE id=81",&[]);
    assert_eq!(execute(&mut writer,"DELETE FROM public_data WHERE id=81",&[]).0,server::OK);
    let injection="'; DELETE FROM private_data; -- မြန်မာ😀";
    assert_eq!(execute(&mut writer,"INSERT INTO public_data VALUES (?, ?, ?, ?)",&[Value::Unsigned(80),Value::Text(injection.into()),Value::Integer(-99),Value::Blob(vec![0,255])]).0,server::OK);
    let (st,rows)=execute(&mut writer,"SELECT word,n,raw FROM public_data WHERE id=?",&[Value::Unsigned(80)]);
    assert_eq!(st,server::OK);assert_eq!(rows.iter().find(|e|e.kind==remote_sql::ROW).unwrap().values,vec![Value::Text(injection.into()),Value::Integer(-99),Value::Blob(vec![0,255])]);
    denied(&mut writer,"UPDATE private_data SET word=? WHERE id=?",&[Value::Text("no".into()),Value::Unsigned(1)]);
    denied(&mut writer,"DELETE FROM private_data WHERE id=1",&[]);
    denied(&mut writer,"INSERT INTO private_data VALUES(2,'no')",&[]);
    assert_eq!(execute(&mut writer,"UPDATE public_data SET n=? WHERE id=?",&[Value::Integer(55),Value::Unsigned(80)]).0,server::OK);
    assert_eq!(execute(&mut writer,"DELETE FROM public_data WHERE id=?",&[Value::Unsigned(80)]).0,server::OK);
    writer.quit().unwrap();drop(writer);
    let mut admin=f.client("admin",ADMIN);
    assert_eq!(execute(&mut admin,"SELECT * FROM private_data",&[]).0,server::OK);
    denied(&mut admin,"CREATE TABLE forbidden(id UNSIGNED PRIMARY KEY, word TEXT)",&[]);
    denied(&mut admin,"DROP INDEX ix_word",&[]);
    admin.quit().unwrap();drop(admin);
    assert_eq!(f.db.check().unwrap(),(2,16));
    assert_eq!(f.db.get("private_data",1).unwrap().unwrap().values[0],Value::Text("private fixture".into()));
    assert!(f.db.get("public_data",80).unwrap().is_none());
    f.shutdown();let audit=fs::read_to_string(&f.audit).unwrap();
    assert!(audit.contains("sql\tdenied")&&audit.contains("sql_write\tintent"));
    assert!(!audit.contains(injection)&&!audit.contains("private fixture")&&!audit.contains(std::str::from_utf8(WRITE).unwrap()));
}
#[test]
fn actual_remote_result_budget_cancellation_and_mutation_rollback(){
    let mut f=Fixture::new();let mut reader=f.client("reader",READ);
    let mut count=0;
    let st=reader.execute("SELECT id,word FROM public_data",&[],2,8192,|e|{if e.kind==remote_sql::ROW{count+=1;}Ok(true)}).unwrap();
    assert_eq!(st,remote_sql::LIMIT_REPLY);assert_eq!(count,2);
    // Byte budget before complete rows and oversized actual single result.
    assert_eq!(reader.execute("SELECT raw FROM public_data WHERE id=100",&[],10,8192,|_|Ok(true)).unwrap(),remote_sql::LIMIT_REPLY);
    assert_eq!(reader.execute("SELECT id FROM public_data",&[],10,1,|_|Ok(true)).unwrap(),remote_sql::LIMIT_REPLY);
    // Reconnect not required after server-cooperative budget cancellation.
    assert_eq!(execute(&mut reader,"SELECT word FROM public_data WHERE id=0",&[]).0,server::OK);
    let status=reader.execute("SELECT id,word FROM public_data",&[],100,8192,|e|Ok(e.kind!=remote_sql::ROW)).unwrap();
    assert_eq!(status,remote_sql::CLIENT_CANCELLED);assert!(reader.quit().is_err());drop(reader);
    let mut writer=f.client("writer",WRITE);
    let st=writer.execute("INSERT INTO public_data VALUES(90,'rollback',1,x'00')",&[],10,1,|_|Ok(true)).unwrap();
    assert_eq!(st,remote_sql::LIMIT_REPLY);assert!(f.db.get("public_data",90).unwrap().is_none());
    let mut huge=f.client("writer",WRITE);
    assert!(huge.execute("INSERT INTO public_data VALUES(91,'huge',1,?)",&[Value::Blob(vec![0;8192])],100,8192,|_|Ok(true)).is_err());drop(huge);
    assert!(f.db.get("public_data",91).unwrap().is_none());
    assert_eq!(execute(&mut writer,"SELECT word FROM public_data WHERE id=0",&[]).0,server::OK);
    writer.quit().unwrap();drop(writer);
    assert_eq!(f.db.check().unwrap(),(2,16));f.shutdown();
}
#[test]
fn concurrent_relational_clients_serialized_dml_and_exact_acl(){
    let mut f=Fixture::new();
    let mut clients=vec![f.client("writer",WRITE),f.client("writer",WRITE),f.client("reader",READ),f.client("other",OTHER)];
    let start=Arc::new(Barrier::new(5));let mut threads=Vec::new();
    for (i,mut client) in clients.drain(..).enumerate(){
        let b=start.clone();
        threads.push(thread::spawn(move||{
            b.wait();
            if i<2{
                for j in 0..5{
                    let id=200+i as u64*10+j;
                    assert_eq!(execute(&mut client,"INSERT INTO public_data VALUES (?, ?, ?, ?)",&[Value::Unsigned(id),Value::Text("concurrent".into()),Value::Integer(j as i64),Value::Null]).0,server::OK);
                }
            }else if i==2{
                for _ in 0..5{
                    denied(&mut client,"SELECT * FROM private_data",&[]);
                    assert_eq!(execute(&mut client,"SELECT word FROM public_data WHERE id=0",&[]).0,server::OK);
                }
            }else{
                denied(&mut client,"SELECT * FROM public_data",&[]);
                assert_eq!(execute(&mut client,"SELECT word FROM private_data",&[]).0,server::OK);
            }
            client.quit().unwrap();
        }));
    }
    start.wait();for t in threads{t.join().unwrap();}
    assert_eq!(f.db.check().unwrap(),(2,26));
    let snap=f.db.snapshot().unwrap();
    let mut count=0;
    snap.scan_text_eq("public_data","word",&Value::Text("concurrent".into()),|_|{count+=1;Ok(true)}).unwrap();assert_eq!(count,10);
    f.shutdown();
}


#[test]
fn covering_index_only_remote_same_table_acl_and_ddl_denial(){
    let d=tempfile::tempdir().unwrap();let(ca,crt,key)=certs(d.path());
    let mut local=RelDb::create_encrypted(d.path().join("data.atomdb"),4096,b"fixture db",None).unwrap();
    sql::execute_script(&mut local,"CREATE TABLE pubt(id UNSIGNED PRIMARY KEY,n UNSIGNED,word TEXT); INSERT INTO pubt VALUES(1,7,'မြန်မာ'); CREATE UNIQUE INDEX ic ON pubt(n) INCLUDE(word); CREATE TABLE privt(id UNSIGNED PRIMARY KEY,n UNSIGNED,word TEXT); INSERT INTO privt VALUES(1,7,'private'); CREATE UNIQUE INDEX icp ON privt(n) INCLUDE(word);",|_|Ok(())).unwrap();
    let db=SharedRelDb::new(local).unwrap();let mut users=Users::new().unwrap();users.add_relational("reader",Role::ReadOnly,READ,&["pubt".into()]).unwrap();
    let s=Server::bind_relational("127.0.0.1:0".parse().unwrap(),db,users,server::tls_config_relational(&crt,&key).unwrap(),d.path().join("audit"),Options::default()).unwrap();
    let addr=s.local_addr().unwrap();let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();let thread=thread::spawn(move||s.serve(flag));
    let mut c=RelClient::connect(addr,"localhost",&ca,TIMEOUT).unwrap();assert_eq!(c.authenticate("reader",READ).unwrap().status,server::OK);
    let (status,events)=execute(&mut c,"SELECT id,word FROM pubt WHERE n=?",&[Value::Unsigned(7)]);assert_eq!(status,server::OK);
    assert_eq!(events.iter().find(|e|e.kind==remote_sql::ROW).unwrap().values,vec![Value::Unsigned(1),Value::Text("မြန်မာ".into())]);
    denied(&mut c,"SELECT word FROM privt WHERE n=7",&[]);denied(&mut c,"EXPLAIN SELECT word FROM privt WHERE n=7",&[]);
    denied(&mut c,"CREATE UNIQUE INDEX newcover ON pubt(n) INCLUDE(word)",&[]);
    c.quit().unwrap();drop(c);stop.store(true,Ordering::Release);thread.join().unwrap().unwrap();
}

#[test]
fn foreign_key_remote_acl_blocks_existence_oracles(){
 let mut f=Fixture::setup(true);
 let mut child=f.client("child_only",WRITE);
 denied(&mut child,"INSERT INTO fk_c(id) VALUES(1)",&[]);
 denied(&mut child,"INSERT INTO fk_c VALUES(1,?)",&[Value::Unsigned(99)]);
 denied(&mut child,"INSERT INTO fk_c VALUES(1,?)",&[Value::Unsigned(1)]);
 child.quit().unwrap();drop(child);
 let mut parent=f.client("parent_only",WRITE);
 denied(&mut parent,"DELETE FROM fk_p WHERE id=1",&[]);
 denied(&mut parent,"DELETE FROM fk_p WHERE id=99",&[]);
 parent.quit().unwrap();drop(parent);
 let mut both=f.client("both",WRITE);
 assert_eq!(execute(&mut both,"INSERT INTO fk_c(id) VALUES(1)",&[]).0,server::OK);
 invalid(&mut both,"INSERT INTO fk_c VALUES(2,99)",&[]);
 invalid(&mut both,"DELETE FROM fk_p WHERE id=1",&[]);
 assert_eq!(execute(&mut both,"DELETE FROM fk_c WHERE id=1",&[]).0,server::OK);
 assert_eq!(execute(&mut both,"DELETE FROM fk_p WHERE id=1",&[]).0,server::OK);
 both.quit().unwrap();drop(both);f.shutdown();
}

#[test]
fn local_schema_rename_preserves_live_acl_and_blocks_retired_name_rebinding(){
 let mut f=Fixture::new();
 let mut admin=f.client("admin",ADMIN);let mut writer=f.client("writer",WRITE);
 denied(&mut admin,"ALTER TABLE public_data RENAME TO moved",&[]);
 denied(&mut writer,"ALTER TABLE public_data RENAME COLUMN word TO label",&[]);
 denied(&mut admin,"ALTER TABLE public_data ADD COLUMN forbidden TEXT",&[]);
 denied(&mut writer,"ALTER TABLE public_data ADD COLUMN forbidden TEXT",&[]);
 let id=f.db.snapshot().unwrap().table("public_data").unwrap().id;
 f.db.sql("ALTER TABLE public_data RENAME TO moved; ALTER TABLE moved RENAME COLUMN word TO label;",|_|Ok(())).unwrap();
 assert_eq!(f.db.snapshot().unwrap().table("moved").unwrap().id,id);
 let mut reader=f.client("reader",READ);
 assert_eq!(execute(&mut reader,"SELECT label FROM moved WHERE id=0",&[]).0,server::OK);
 denied(&mut reader,"SELECT word FROM private_data",&[]);
 assert!(f.db.sql("CREATE TABLE public_data(id UNSIGNED PRIMARY KEY,secret TEXT)",|_|Ok(())).is_err());
 assert!(f.db.sql("ALTER TABLE private_data RENAME TO public_data",|_|Ok(())).is_err());
 drop(reader);drop(admin);drop(writer);f.shutdown();
 // A persisted name-based legacy configuration must not silently bind a new table.
 let restart=tempfile::tempdir().unwrap();let (_ca,crt,key)=certs(restart.path());
 let mut users=Users::new().unwrap();users.add_relational("reader",Role::ReadOnly,READ,&["public_data".into()]).unwrap();
 assert!(Server::bind_relational("127.0.0.1:0".parse().unwrap(),f.db.clone(),users,server::tls_config_relational(&crt,&key).unwrap(),f._dir.path().join("rename-restart-audit"),Options::default()).is_err());
}

#[test]
fn local_drop_cannot_rebind_live_or_restarted_acl(){
 let mut f=Fixture::new();let mut admin=f.client("admin",ADMIN);let mut writer=f.client("writer",WRITE);let mut reader=f.client("reader",READ);
 denied(&mut admin,"DROP TABLE public_data",&[]);denied(&mut writer,"DROP TABLE public_data",&[]);
 let before=f.db.snapshot().unwrap();let old_id=before.table("public_data").unwrap().id;
 f.db.sql("DROP TABLE public_data RESTRICT; CREATE TABLE replacement(id UNSIGNED PRIMARY KEY, secret TEXT); INSERT INTO replacement VALUES(1,'new private data');",|_|Ok(())).unwrap();
 let snap=f.db.snapshot().unwrap();assert!(snap.table("replacement").unwrap().id>old_id);assert_eq!(before.table_count(),2);assert_eq!(snap.table_count(),2);
 assert_eq!(execute(&mut admin,"SELECT secret FROM replacement WHERE id=1",&[]).0,server::OK);
 denied(&mut writer,"SELECT secret FROM replacement",&[]);denied(&mut reader,"SELECT secret FROM replacement",&[]);
 assert!(f.db.sql("CREATE TABLE public_data(id UNSIGNED PRIMARY KEY,secret TEXT)",|_|Ok(())).is_err());
 drop(admin);drop(writer);drop(reader);f.shutdown();
 let restart=tempfile::tempdir().unwrap();let (_ca,crt,key)=certs(restart.path());
 let mut users=Users::new().unwrap();users.add_relational("reader",Role::ReadOnly,READ,&["public_data".into()]).unwrap();
 assert!(Server::bind_relational("127.0.0.1:0".parse().unwrap(),f.db.clone(),users,server::tls_config_relational(&crt,&key).unwrap(),restart.path().join("drop-restart-audit"),Options::default()).is_err());
}

#[test]
fn actual_tls_uuid_typed_bind_roundtrip_and_acl(){
 let mut f=Fixture::new();
 f.db.sql("ALTER TABLE public_data ADD COLUMN uid UUID; CREATE INDEX ix_uuid ON public_data(uid);",|_|Ok(())).unwrap();
 let mut writer=f.client("writer",WRITE);let mut reader=f.client("reader",READ);
 let val=Value::Uuid([0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,255]);
 assert_eq!(execute(&mut writer,"UPDATE public_data SET uid=? WHERE id=0",&[val.clone()]).0,server::OK);
 let (status,ev)=execute(&mut reader,"SELECT uid FROM public_data WHERE id=0",&[]);
 assert_eq!(status,server::OK);
 assert_eq!(ev.iter().find(|x|x.kind==remote_sql::ROW).unwrap().values,vec![val.clone()]);
 invalid(&mut writer,"UPDATE public_data SET uid=? WHERE id=0",&[Value::Blob(vec![0;16])]);
 denied(&mut reader,"SELECT uid FROM private_data",&[]);
 assert_eq!(execute(&mut reader,"SELECT id FROM public_data WHERE uid=?",&[val]).0,server::OK);
 drop(reader);drop(writer);f.shutdown();
}

#[test]
fn actual_tls_decimal_exact_value_and_hash_route(){
 use atomdb::relational::Decimal;
 let mut f=Fixture::new();
 f.db.sql("ALTER TABLE public_data ADD COLUMN money DECIMAL; CREATE INDEX ix_money ON public_data(money);",|_|Ok(())).unwrap();
 let mut writer=f.client("writer",WRITE);let mut reader=f.client("reader",READ);
 let val=Value::Decimal(Decimal::parse("12345678901234567890.123456789").unwrap());
 assert_eq!(execute(&mut writer,"UPDATE public_data SET money=? WHERE id=0",&[val.clone()]).0,server::OK);
 let(status,ev)=execute(&mut reader,"SELECT money FROM public_data WHERE money=?",&[val.clone()]);assert_eq!(status,server::OK);assert_eq!(ev.iter().find(|e|e.kind==remote_sql::ROW).unwrap().values,vec![val]);
 invalid(&mut writer,"UPDATE public_data SET money=? WHERE id=0",&[Value::Real(1.0)]);
 denied(&mut reader,"SELECT money FROM private_data",&[]);
 drop(reader);drop(writer);f.shutdown();
}

#[test]
fn actual_tls_temporal_typed_roundtrip_negative_epoch(){
 use atomdb::relational::{Date,Time,Timestamp};
 let mut f=Fixture::new();
 f.db.sql("ALTER TABLE public_data ADD COLUMN day DATE; ALTER TABLE public_data ADD COLUMN clock TIME; ALTER TABLE public_data ADD COLUMN stamp TIMESTAMP; CREATE INDEX ix_stamp ON public_data(stamp);",|_|Ok(())).unwrap();
 let mut writer=f.client("writer",WRITE);let mut reader=f.client("reader",READ);
 let values=vec![Value::Date(Date::new(-1).unwrap()),Value::Time(Time::new(86_399_999_999).unwrap()),Value::Timestamp(Timestamp::new(-1).unwrap())];
 assert_eq!(execute(&mut writer,"UPDATE public_data SET day=?,clock=?,stamp=? WHERE id=0",&values).0,server::OK);
 let (status,events)=execute(&mut reader,"SELECT day,clock,stamp FROM public_data WHERE stamp=?",&[values[2].clone()]);
 assert_eq!(status,server::OK);assert_eq!(events.iter().find(|e|e.kind==remote_sql::ROW).unwrap().values,values);
 invalid(&mut writer,"UPDATE public_data SET stamp=? WHERE id=0",&[Value::Integer(-1)]);
 denied(&mut reader,"SELECT stamp FROM private_data",&[]);drop(reader);drop(writer);f.shutdown();
}

#[test]
fn actual_tls_exact_json_typed_validation_and_acl(){
 use atomdb::relational::Json;
 let mut f=Fixture::new();
 f.db.sql("ALTER TABLE public_data ADD COLUMN doc JSON; CREATE INDEX ix_doc ON public_data(doc);",|_|Ok(())).unwrap();
 let mut writer=f.client("writer",WRITE);let mut reader=f.client("reader",READ);
 let raw=r#"{"မြန်မာ":"စာ","n":1000000000000000000000.0001,"n":2}"#;
 let v=Value::Json(Json::parse(raw).unwrap());
 assert_eq!(execute(&mut writer,"UPDATE public_data SET doc=? WHERE id=0",&[v.clone()]).0,server::OK);
 let(status,events)=execute(&mut reader,"SELECT doc FROM public_data WHERE doc=?",&[v.clone()]);
 assert_eq!(status,server::OK);assert_eq!(events.iter().find(|e|e.kind==remote_sql::ROW).unwrap().values,vec![v]);
 invalid(&mut writer,"UPDATE public_data SET doc=? WHERE id=0",&[Value::Text(raw.into())]);
 invalid(&mut writer,"UPDATE public_data SET doc='[1,]' WHERE id=0",&[]);
 denied(&mut reader,"SELECT doc FROM private_data",&[]);drop(reader);drop(writer);f.shutdown();
}

#[test]
fn actual_remote_auto_ids_preserve_atomicity_and_acl(){
 let mut f=Fixture::setup_with_auto(false,true);
 let mut writer=f.client("writer",WRITE);let mut reader=f.client("reader",READ);let mut other=f.client("other",OTHER);
 assert_eq!(execute(&mut writer,"INSERT INTO ids_source(v) VALUES(?),(?)",&[Value::Text("second".into()),Value::Text("third".into())]).0,server::OK);
 let(status,events)=execute(&mut reader,"SELECT id FROM ids_source ORDER BY id",&[]);assert_eq!(status,server::OK);
 assert_eq!(events.iter().filter(|e|e.kind==remote_sql::ROW).map(|e|e.values[0].clone()).collect::<Vec<_>>(),vec![Value::Unsigned(1),Value::Unsigned(2),Value::Unsigned(3)]);
 invalid(&mut writer,"INSERT INTO ids_source(v) VALUES('rolled back'),(NULL)",&[]);
 assert_eq!(execute(&mut writer,"DELETE FROM ids_source WHERE id=3",&[]).0,server::OK);
 assert_eq!(execute(&mut writer,"INSERT INTO ids_source(v) VALUES('fourth')",&[]).0,server::OK);
 let(status,events)=execute(&mut reader,"SELECT id FROM ids_source WHERE v='fourth'",&[]);assert_eq!(status,server::OK);
 assert_eq!(events.iter().find(|e|e.kind==remote_sql::ROW).unwrap().values,vec![Value::Unsigned(4)]);
 denied(&mut reader,"INSERT INTO ids_source(v) VALUES('read only')",&[]);
 denied(&mut other,"SELECT id FROM ids_source",&[]);
 denied(&mut writer,"CREATE TABLE extra(id UNSIGNED PRIMARY KEY AUTOINCREMENT,v TEXT)",&[]);
 invalid(&mut writer,"INSERT INTO public_data(word) VALUES('no explicit id')",&[]);
 drop(reader);drop(writer);drop(other);f.shutdown();
}

#[test]
fn actual_tls_primary_keyset_offset_and_analyze_denial(){
 let mut f=Fixture::new();let mut reader=f.client("reader",READ);
 let(s,e)=execute(&mut reader,"SELECT id FROM public_data WHERE id>=? ORDER BY id LIMIT ? OFFSET ?",&[Value::Unsigned(9),Value::Unsigned(2),Value::Unsigned(1)]);
 assert_eq!(s,server::OK);assert_eq!(e.iter().filter(|x|x.kind==remote_sql::ROW).map(|x|x.values[0].clone()).collect::<Vec<_>>(),vec![Value::Unsigned(10),Value::Unsigned(11)]);
 denied(&mut reader,"SELECT id FROM private_data WHERE id>0 LIMIT 1 OFFSET 1",&[]);
 denied(&mut reader,"EXPLAIN ANALYZE SELECT id FROM public_data WHERE id>0 LIMIT 1",&[]);
 drop(reader);f.shutdown();
}

#[test]
fn actual_tls_work_budget_before_first_row_and_atomic_dml(){
 let mut f=Fixture::setup_with_work(false,true,Some(2));
 let mut reader=f.client("reader",READ);let mut writer=f.client("writer",WRITE);
 let(status,events)=execute(&mut reader,"SELECT id FROM public_data WHERE n=-99",&[]);
 assert_eq!(status,remote_sql::LIMIT_REPLY);assert!(events.iter().all(|e|e.kind!=remote_sql::ROW));
 let(status,events)=execute(&mut writer,"INSERT INTO ids_source(v) VALUES('two'),('three'),('four')",&[]);
 assert_eq!(status,remote_sql::LIMIT_REPLY);assert!(events.is_empty());
 assert_eq!(execute(&mut writer,"INSERT INTO ids_source(v) VALUES('after rollback')",&[]).0,server::OK);
 let(status,events)=execute(&mut reader,"SELECT id FROM ids_source WHERE v='after rollback'",&[]);
 assert_eq!(status,server::OK);assert_eq!(events.iter().find(|e|e.kind==remote_sql::ROW).unwrap().values,vec![Value::Unsigned(2)]);
 let(status,events)=execute(&mut reader,"SELECT id FROM public_data ORDER BY id LIMIT 1 OFFSET 10",&[]);
 assert_eq!(status,remote_sql::LIMIT_REPLY);assert!(events.iter().all(|e|e.kind!=remote_sql::ROW));
 let(status,events)=execute(&mut reader,"SELECT id FROM public_data WHERE id>=100 ORDER BY id LIMIT 1",&[]);
 assert_eq!(status,server::OK);assert_eq!(events.iter().find(|e|e.kind==remote_sql::ROW).unwrap().values,vec![Value::Unsigned(100)]);
 drop(reader);drop(writer);f.shutdown();
}

#[cfg(feature="server-pq")]
#[test]
fn pq_key_bound_relational_acl_and_read_only_enforced(){
    use atomdb::pq_identity::OwnerSigningKey;
    let d=tempfile::tempdir().unwrap();let (ca,crt,key)=certs(d.path());
    let mut local=RelDb::create_encrypted(d.path().join("db.atomdb"),4096,b"storage test",None).unwrap();
    sql::execute_script(&mut local,"CREATE TABLE shared_data (id UNSIGNED PRIMARY KEY, word TEXT); CREATE TABLE private_data (id UNSIGNED PRIMARY KEY, word TEXT); INSERT INTO shared_data VALUES(1,'public'); INSERT INTO private_data VALUES(1,'private');",|_|Ok(())).unwrap();
    let db=SharedRelDb::new(local).unwrap();let id=db.capture_rollback_anchor().unwrap().identity();
    let owner=OwnerSigningKey::generate().unwrap();let reader=OwnerSigningKey::generate().unwrap();
    let mut users=Users::new().unwrap();users.pin_database_identity(id).unwrap();
    users.add_relational("owner",Role::Admin,ADMIN,&[]).unwrap();users.require_signing_key("owner",&owner.public_key().unwrap()).unwrap();
    users.add_relational("reader",Role::ReadOnly,READ,&["shared_data".into()]).unwrap();users.require_signing_key("reader",&reader.public_key().unwrap()).unwrap();
    let store=d.path().join("users");users.save_new(&store).unwrap();
    let mut opts=Options::default();opts.require_owner_keys=true;opts.attempts_per_window=50;
    let srv=Server::bind_relational("127.0.0.1:0".parse().unwrap(),db.clone(),Users::load(&store).unwrap(),server::tls_config_relational(&crt,&key).unwrap(),d.path().join("audit"),opts).unwrap();
    let addr=srv.local_addr().unwrap();let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();let worker=thread::spawn(move||srv.serve(flag));
    let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
        let mut r=RelClient::connect(addr,"localhost",&ca,TIMEOUT).unwrap();
        assert_eq!(r.authenticate_with_key("reader",READ,id,&reader).unwrap().status,server::OK);
        assert_eq!(r.execute("SELECT * FROM shared_data",&[],10,4096,|_|Ok(true)).unwrap(),server::OK);
        assert_ne!(r.execute("SELECT * FROM private_data",&[],10,4096,|_|Ok(true)).unwrap(),server::OK);
        assert_ne!(r.execute("UPDATE shared_data SET word='forbidden' WHERE id=1",&[],10,4096,|_|Ok(true)).unwrap(),server::OK);
        r.quit().unwrap();
        let mut a=RelClient::connect(addr,"localhost",&ca,TIMEOUT).unwrap();
        assert_eq!(a.authenticate_with_key("owner",ADMIN,id,&owner).unwrap().status,server::OK);
        assert_eq!(a.execute("UPDATE shared_data SET word='approved' WHERE id=1",&[],10,4096,|_|Ok(true)).unwrap(),server::OK);
        assert_eq!(a.execute("SELECT * FROM private_data",&[],10,4096,|_|Ok(true)).unwrap(),server::OK);a.quit().unwrap();
    }));
    stop.store(true,Ordering::Release);worker.join().unwrap().unwrap();result.unwrap();
}

#[test]
fn explicit_remote_batch_atomic_prepared_acl_and_budget(){
    let mut f=Fixture::new();
    let mut w=f.client("writer",WRITE);
    let mut r=f.client("reader",READ);
    let mut events=Vec::new();
    let s="INSERT INTO public_data VALUES(?, ?, 42, NULL); UPDATE public_data SET n=? WHERE id=?; SELECT word,n FROM public_data WHERE id=?";
    let injection="မြန်မာ; DELETE FROM private_data;";
    let params=[Value::Unsigned(500),Value::Text(injection.into()),Value::Integer(99),Value::Unsigned(500),Value::Unsigned(500)];
    assert_eq!(w.execute_batch(s,&params,10,8192,|e|{events.push(e);Ok(true)}).unwrap(),server::OK);
    assert_eq!(events.iter().find(|e|e.kind==remote_sql::ROW).unwrap().values,vec![Value::Text(injection.into()),Value::Integer(99)]);
    assert_eq!(f.db.get("public_data",500).unwrap().unwrap().values[1],Value::Integer(99));
    // Authorization of the entire batch happens before any callback or mutation.
    let mut n=0;
    assert_eq!(w.execute_batch("INSERT INTO public_data VALUES(501,'first',1,NULL); SELECT * FROM private_data",&[],10,8192,|_|{n+=1;Ok(true)}).unwrap(),server::DENIED);
    assert_eq!(n,0);assert!(f.db.get("public_data",501).unwrap().is_none());
    assert_eq!(r.execute_batch("SELECT * FROM public_data WHERE id=0; DELETE FROM public_data WHERE id=0",&[],10,8192,|_|{n+=1;Ok(true)}).unwrap(),server::DENIED);
    assert_eq!(n,0);assert!(f.db.get("public_data",0).unwrap().is_some());
    // A late constraint failure and a late result-budget failure roll back earlier writes.
    assert_ne!(w.execute_batch("INSERT INTO public_data VALUES(502,'first',1,NULL); INSERT INTO public_data VALUES(0,'duplicate',1,NULL)",&[],10,8192,|_|Ok(true)).unwrap(),server::OK);
    assert!(f.db.get("public_data",502).unwrap().is_none());
    assert_eq!(w.execute_batch("INSERT INTO public_data VALUES(503,'first',1,NULL); SELECT id FROM public_data",&[],1,8192,|_|Ok(true)).unwrap(),remote_sql::LIMIT_REPLY);
    assert!(f.db.get("public_data",503).unwrap().is_none());
    assert_eq!(w.execute_batch("INSERT INTO public_data VALUES(504,'first',1,NULL); SELECT id FROM public_data WHERE id=?",&[],10,8192,|_|Ok(true)).unwrap(),server::INVALID);
    assert!(f.db.get("public_data",504).unwrap().is_none());
    // Expanded query AST is available only on explicit batch command.
    events.clear();
    assert_eq!(r.execute_batch("SELECT COUNT(*) FROM public_data; SELECT word FROM public_data WHERE id=500 AND n=99; SELECT DISTINCT word FROM public_data WHERE id=500 ORDER BY word",&[],10,8192,|e|{events.push(e);Ok(true)}).unwrap(),server::OK);
    assert!(events.iter().any(|e|e.kind==remote_sql::ROW&&e.values==vec![Value::Text(injection.into())]));
    events.clear();
    assert_eq!(r.execute_batch("SELECT public_data.word, private_data.word FROM public_data INNER JOIN private_data ON public_data.id=private_data.id",&[],10,8192,|e|{events.push(e);Ok(true)}).unwrap(),server::DENIED);
    assert!(events.is_empty());
    w.quit().unwrap();r.quit().unwrap();drop(w);drop(r);f.db.check().unwrap();f.shutdown();
}

#[test]
fn remote_unindexed_update_run_preserves_acl_events_and_work_rollback(){
    let mut f=Fixture::setup_with_work(false,false,Some(4));
    let mut admin=f.client("admin",ADMIN);
    let mut writer=f.client("writer",WRITE);
    let mut reader=f.client("other",OTHER);
    let script="UPDATE private_data SET word=? WHERE id=?; UPDATE private_data SET word=? WHERE id=?";
    let params=[Value::Text("မြန်မာ".into()),Value::Unsigned(1),Value::Text("final".into()),Value::Unsigned(1)];
    for c in [&mut writer,&mut reader]{
        let mut n=0;
        assert_eq!(c.execute_batch(script,&params,10,8192,|_|{n+=1;Ok(true)}).unwrap(),server::DENIED);
        assert_eq!(n,0);
    }
    let mut events=vec![];
    assert_eq!(admin.execute_batch(script,&params,10,8192,|e|{events.push(e);Ok(true)}).unwrap(),server::OK);
    assert_eq!(events.iter().filter(|e|e.kind==remote_sql::AFFECTED&&e.affected==1).count(),2);
    assert_eq!(f.db.get("private_data",1).unwrap().unwrap().values,vec![Value::Text("final".into())]);
    events.clear();
    assert_eq!(admin.execute_batch("UPDATE private_data SET word='one' WHERE id=1; UPDATE private_data SET word='two' WHERE id=1; UPDATE private_data SET word='three' WHERE id=1",&[],10,8192,|e|{events.push(e);Ok(true)}).unwrap(),remote_sql::LIMIT_REPLY);
    assert_eq!(events.iter().filter(|e|e.kind==remote_sql::AFFECTED&&e.affected==1).count(),2);
    assert_eq!(f.db.get("private_data",1).unwrap().unwrap().values,vec![Value::Text("final".into())]);
    assert_ne!(admin.execute_batch("UPDATE private_data SET word='bad' WHERE id=1; UPDATE private_data SET word='missing' WHERE id=99",&[],10,8192,|_|Ok(true)).unwrap(),server::OK);
    assert_eq!(f.db.get("private_data",1).unwrap().unwrap().values,vec![Value::Text("final".into())]);
    admin.quit().unwrap();writer.quit().unwrap();reader.quit().unwrap();drop(admin);drop(writer);drop(reader);
    f.db.check().unwrap();f.shutdown();
}

#[test]
fn actual_remote_snapshot_multiple_requests_and_conflict_acl(){
    let mut f=Fixture::new();
    let mut writer=f.client("writer",WRITE);
    assert_eq!(writer.begin_snapshot().unwrap(),server::OK);
    let mut rows=vec![];
    assert_eq!(writer.snapshot_query("SELECT word FROM public_data WHERE id=1",&[],100,8192,|e|{if e.kind==remote_sql::ROW{rows.push(e.values);}Ok(true)}).unwrap(),server::OK);
    assert_eq!(rows,vec![vec![Value::Text("row1".into())]]);
    // No lock over network think time; an unrelated table may commit.
    f.db.sql("UPDATE private_data SET word='independent' WHERE id=1", |_|Ok(())).unwrap();
    assert_eq!(writer.snapshot_commit("UPDATE public_data SET word=? WHERE id=1; SELECT word FROM public_data WHERE id=1",&[Value::Text("remote snapshot".into())],100,8192,|_|Ok(true)).unwrap(),server::OK);
    assert_eq!(f.db.get("public_data",1).unwrap().unwrap().values[0],Value::Text("remote snapshot".into()));
    assert_eq!(writer.begin_snapshot().unwrap(),server::OK);
    f.db.sql("INSERT INTO public_data VALUES(999,'phantom',1,x'00')", |_|Ok(())).unwrap();
    let mut rows=vec![];
    assert_eq!(writer.snapshot_query("SELECT COUNT(*) FROM public_data WHERE n=1",&[],100,8192,|e|{if e.kind==remote_sql::ROW{rows.push(e.values);}Ok(true)}).unwrap(),server::OK);
    assert_eq!(rows,vec![vec![Value::Unsigned(1)]]);
    let mut seen=0;
    assert_eq!(writer.snapshot_commit("UPDATE public_data SET word='stale' WHERE id=1",&[],100,8192,|_|{seen+=1;Ok(true)}).unwrap(),remote_sql::SNAPSHOT_CONFLICT);
    assert_eq!(seen,0);assert_eq!(f.db.get("public_data",1).unwrap().unwrap().values[0],Value::Text("remote snapshot".into()));
    assert_eq!(writer.begin_snapshot().unwrap(),server::OK);
    assert!(writer.execute("DELETE FROM public_data WHERE id=1",&[],100,8192,|_|Ok(true)).is_err());
    assert_eq!(writer.rollback_snapshot().unwrap(),server::OK);
    assert_eq!(writer.begin_snapshot().unwrap(),server::OK);
    let mut seen=0;
    assert_eq!(writer.snapshot_query("SELECT public_data.word,private_data.word FROM public_data JOIN private_data ON public_data.id=private_data.id",&[],100,8192,|_|{seen+=1;Ok(true)}).unwrap(),server::DENIED);
    assert_eq!(seen,0);
    assert_eq!(writer.begin_snapshot().unwrap(),server::OK);
    assert_eq!(writer.snapshot_commit("UPDATE private_data SET word='denied' WHERE id=1",&[],100,8192,|_|{seen+=1;Ok(true)}).unwrap(),server::DENIED);
    assert_eq!(seen,0);
    assert_eq!(writer.quit().unwrap().status,server::OK);drop(writer);
    let mut reader=f.client("reader",READ);
    assert_eq!(reader.begin_snapshot().unwrap(),server::OK);
    assert_eq!(reader.snapshot_commit("DELETE FROM public_data WHERE id=1",&[],100,8192,|_|Ok(true)).unwrap(),server::DENIED);
    assert!(f.db.get("public_data",1).unwrap().is_some());
    assert_eq!(reader.begin_snapshot().unwrap(),server::OK);
    drop(reader); // disconnect discards snapshot, no writer transaction outstanding.
    f.shutdown();
}

#[test]
fn aliased_multitable_join_authorizes_every_table_before_output(){
    let mut f=Fixture::new();
    let mut reader=f.client("reader",READ);
    let mut writer=f.client("writer",WRITE);
    let good="SELECT a.id,b.word,c.word FROM public_data a JOIN public_data b ON a.id=b.id JOIN public_data c ON b.id=c.id WHERE a.id=0 ORDER BY c.word";
    let bad="SELECT a.id,b.word,c.word FROM public_data a JOIN public_data b ON a.id=b.id JOIN private_data c ON b.id=c.id WHERE a.id=0 ORDER BY c.word";
    let mut seen=0;
    assert_eq!(reader.execute_batch(good,&[],10,8192,|_|{seen+=1;Ok(true)}).unwrap(),server::OK);
    assert!(seen>0);seen=0;
    for q in [bad.to_owned(),format!("EXPLAIN {bad}"),format!("EXPLAIN ANALYZE {bad}")]{
        assert_eq!(reader.execute_batch(&q,&[],10,8192,|_|{seen+=1;Ok(true)}).unwrap(),server::DENIED);
        assert_eq!(seen,0);
    }
    assert_eq!(writer.begin_snapshot().unwrap(),server::OK);
    assert_eq!(writer.snapshot_query(bad,&[],10,8192,|_|{seen+=1;Ok(true)}).unwrap(),server::DENIED);
    assert_eq!(seen,0);
    reader.quit().unwrap();writer.quit().unwrap();f.shutdown();
}

#[test]
fn local_point_abi_rejects_actual_authenticated_remote_handle(){
    use atomdb::ffi::*;
    use std::{ffi::c_void,ptr};
    let mut f=Fixture::new();let addr=f.addr.to_string();let ca=f.ca.to_str().unwrap();let mut h=0;
    let rc=unsafe{atomdb_remote_open(addr.as_ptr(),addr.len(),b"localhost".as_ptr(),9,ca.as_ptr(),ca.len(),b"reader".as_ptr(),6,READ.as_ptr(),READ.len(),ptr::null(),0,ptr::null(),0,10_000,&mut h)};
    assert_eq!(rc,OK);assert_ne!(h,0);
    unsafe extern "C" fn no_row(user:*mut c_void,_:*const AtomEvent)->i32{unsafe{*(user as *mut usize)+=1};0}
    let mut called=0usize;let u=(&mut called as *mut usize).cast::<c_void>();
    assert_eq!(unsafe{atomdb_relational_get(h,b"private_data".as_ptr(),12,1,BASE_TYPES,Some(no_row),u)},INVALID);
    assert_eq!(unsafe{atomdb_relational_get(h,b"public_data".as_ptr(),11,0,BASE_TYPES,Some(no_row),u)},INVALID);
    assert_eq!(called,0);assert_eq!(atomdb_close(h),OK);
    // Real authorized API remains functional, and private table is still denied.
    let mut reader=f.client("reader",READ);assert_eq!(execute(&mut reader,"SELECT id FROM public_data WHERE id=0",&[]).0,server::OK);denied(&mut reader,"SELECT * FROM private_data",&[]);drop(reader);f.shutdown();
}

#[test]
fn actual_tls_json_path_batch_acl_legacy_denial_and_snapshot(){
 use atomdb::relational::Json;
 let mut f=Fixture::new();
 f.db.sql("ALTER TABLE public_data ADD COLUMN doc JSON; ALTER TABLE private_data ADD COLUMN doc JSON;",|_|Ok(())).unwrap();
 let v=Value::Json(Json::parse(r#"{"name":"မြန်မာ","n":1.00,"inner":[{"a":"😀"}]}"#).unwrap());
 f.db.prepared("UPDATE public_data SET doc=? WHERE id=0",&[v],|_|Ok(())).unwrap();
 f.db.sql("UPDATE private_data SET doc='{\"name\":\"secret\"}' WHERE id=1",|_|Ok(())).unwrap();
 let mut r=f.client("reader",READ);let mut w=f.client("writer",WRITE);
 denied(&mut r,"SELECT JSON_VALUE(doc,'$.name') FROM public_data WHERE id=0",&[]);
 denied(&mut r,"SELECT id FROM public_data WHERE JSON_VALUE(doc,'$.name')='မြန်မာ'",&[]);
 let mut events=vec![];
 assert_eq!(r.execute_batch("SELECT JSON_VALUE(doc,?),JSON_EXTRACT(doc,'$.n') FROM public_data WHERE id=0 AND JSON_VALUE(doc,'$.name')=?",&[Value::Text("$.inner[0].a".into()),Value::Text("မြန်မာ".into())],10,8192,|e|{events.push(e);Ok(true)}).unwrap(),server::OK);
 assert_eq!(events.iter().find(|e|e.kind==remote_sql::ROW).unwrap().values,vec![Value::Text("😀".into()),Value::Json(Json::parse("1.00").unwrap())]);
 let mut callbacks=0;
 assert_eq!(r.execute_batch("SELECT JSON_VALUE(doc,'$.name') FROM private_data",&[],10,8192,|_|{callbacks+=1;Ok(true)}).unwrap(),server::DENIED);assert_eq!(callbacks,0);
 assert_eq!(r.begin_snapshot().unwrap(),server::OK);
 assert_eq!(execute(&mut w,"UPDATE public_data SET doc='{\"name\":\"changed\"}' WHERE id=0",&[]).0,server::OK);
 let mut rows=vec![];
 assert_eq!(r.snapshot_query("SELECT JSON_VALUE(doc,'$.name') FROM public_data WHERE id=0",&[],10,8192,|e|{if e.kind==remote_sql::ROW{rows.push(e.values);}Ok(true)}).unwrap(),server::OK);
 assert_eq!(rows,vec![vec![Value::Text("မြန်မာ".into())]]);
 drop(r);drop(w);f.shutdown();
}

#[test]
fn interactive_catalog_idle_keeps_acl_and_bounded_shutdown(){
    let mut f=Fixture::new();
    let mut reader=f.client("reader",READ);
    let (st,events)=execute(&mut reader,"SHOW TABLES LIMIT 1 OFFSET 0",&[]);
    assert_eq!(st,server::OK);
    let rows:Vec<_>=events.iter().filter(|e|e.kind==remote_sql::ROW).collect();
    assert_eq!(rows.len(),1);
    assert_eq!(rows[0].values[1],Value::Text("public_data".into()));
    let (st,events)=execute(&mut reader,"SHOW TABLES LIMIT 1 OFFSET 1",&[]);
    assert_eq!(st,server::OK);
    assert!(events.iter().all(|e|e.kind!=remote_sql::ROW));
    denied(&mut reader,"DESCRIBE private_data",&[]);
    denied(&mut reader,"SHOW STATUS",&[]);
    assert_eq!(execute(&mut reader,"DESCRIBE public_data",&[]).0,server::OK);
    // Above the old five-second authenticated read deadline: a human
    // can inspect/edit SQL without needing to authenticate for every action.
    std::thread::sleep(std::time::Duration::from_secs(6));
    assert_eq!(execute(&mut reader,"SELECT word FROM public_data WHERE id=0",&[]).0,server::OK);
    let start=std::time::Instant::now();
    f.shutdown(); // active but idle authenticated connection
    assert!(start.elapsed()<std::time::Duration::from_secs(8),"server shutdown must not wait the full idle period");
    drop(reader);
}
