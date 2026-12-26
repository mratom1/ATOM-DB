use atomdb::{Db,Error,Result,server::{self,Options,Role,Server,Users},snapshot::{SharedDb,SharedRelDb},relational::{RelDb,Value}};
use std::{fs::File,io::{Read,Write},net::SocketAddr,sync::{Arc,atomic::AtomicBool},path::Path,time::Duration};
use zeroize::Zeroizing;
fn arg(a:&[String],i:usize)->Result<&str>{a.get(i).map(String::as_str).ok_or(Error::Invalid("missing argument"))}
fn password(path:&str)->Result<Zeroizing<Vec<u8>>>{
    let mut b=Zeroizing::new(Vec::new());File::open(path)?.take(1025).read_to_end(&mut *b)?;
    if b.is_empty()||b.len()>1024{return Err(Error::Invalid("password file must be 1..1024 bytes"));}
    Ok(b)
}
fn key_file(path:&str)->Result<Zeroizing<[u8;32]>>{
    let mut key=Zeroizing::new([0;32]);let mut f=File::open(path)?;
    f.read_exact(&mut *key)?;let mut extra=Zeroizing::new([0]);if f.read(&mut *extra)?!=0{return Err(Error::Invalid("key file must contain exactly 32 bytes"));}
    Ok(key)
}
fn require_reply(r:server::Reply)->Result<Vec<u8>>{
    if r.status==server::OK{Ok(r.data)}else{
        Err(Error::Io(std::io::Error::other(format!("server status {}",r.status))))
    }
}
fn read_bounded(path:&str,max:usize)->Result<Vec<u8>>{
    let mut b=Vec::new();File::open(path)?.take(max as u64+1).read_to_end(&mut b)?;
    if b.len()>max{return Err(Error::Invalid("parameter file too large"));}
    Ok(b)
}
fn main_run(a:&[String])->Result<()>{
    match arg(a,1)?{
        "users-create"=>{
            let out=arg(a,2)?;
            if a.len()<6||(a.len()-3)%3!=0{return Err(Error::Invalid("provide username role password-file triples"));}
            let mut users=Users::new()?;
            for chunk in a[3..].chunks_exact(3){users.add(&chunk[0],Role::parse(&chunk[1])?,&password(&chunk[2])?)?;}
            users.save_new(out)?;println!("new private verifier store created");
        }
        "users-create-rel"=>{
            let out=arg(a,2)?;
            if a.len()<7||(a.len()-3)%4!=0{return Err(Error::Invalid("provide username role tables-csv password-file groups"));}
            let mut users=Users::new()?;
            for c in a[3..].chunks_exact(4){
                let tables:Vec<String>=if c[2]=="-"{vec![]}else{c[2].split(',').map(str::to_owned).collect()};
                users.add_relational(&c[0],Role::parse(&c[1])?,&password(&c[3])?,&tables)?;
            }
            users.save_new(out)?;println!("new private relational verifier store created");
        }
        "serve"|"serve-rel"=>{
            let dbfile=arg(a,2)?;let pw=password(arg(a,3)?)?;
            let users=Users::load(arg(a,4)?)?;let relational=arg(a,1)?=="serve-rel";let tls=if relational{server::tls_config_relational(arg(a,5)?,arg(a,6)?)?}else{server::tls_config(arg(a,5)?,arg(a,6)?)?};
            let audit=arg(a,7)?;
            // Local-only default. Explicit non-loopback opt-in requires
            // final --allow-remote argument; no implicit public binding.
            let addr=a.get(8).map(String::as_str).unwrap_or("127.0.0.1:7040").parse::<SocketAddr>().map_err(|_|Error::Invalid("invalid listen address"))?;
            let mut options=Options::default();let mut db_key=None;let mut flags=a.iter().skip(9);
            while let Some(flag)=flags.next(){match flag.as_str(){
                "--allow-remote"=>options.allow_remote=true,
                "--query-timeout-ms"=>options.query_timeout=Duration::from_millis(flags.next().ok_or(Error::Invalid("missing query timeout"))?.parse::<u64>().map_err(|_|Error::Invalid("invalid query timeout"))?),
                "--max-query-work"=>options.max_query_work=flags.next().ok_or(Error::Invalid("missing query work budget"))?.parse::<u64>().map_err(|_|Error::Invalid("invalid query work budget"))?,
                "--db-key-file"=>db_key=Some(key_file(flags.next().ok_or(Error::Invalid("missing database key file"))?)?),
                _=>return Err(Error::Invalid("unknown server option")),
            }}
            let server=if relational{
                let db=SharedRelDb::new(RelDb::open_encrypted(Path::new(dbfile),&pw,db_key.as_ref().map(|k|&**k))?)?;
                Server::bind_relational(addr,db,users,tls,audit,options)?
            }else{
                let db=SharedDb::new(Db::open_encrypted(Path::new(dbfile),&pw,db_key.as_ref().map(|k|&**k))?)?;
                Server::bind(addr,db,users,tls,audit,options)?
            };drop(pw);drop(db_key);
            println!("ATOM DB TLS server listening at {} ({}, authentication required)",server.local_addr()?,server::TLS_SECURITY_PROFILE);
            server.serve(Arc::new(AtomicBool::new(false)))?;
        }
        "client-sql"=>{
            let addr=arg(a,2)?.parse::<SocketAddr>().map_err(|_|Error::Invalid("invalid server address"))?;
            let secret=password(arg(a,6)?)?;
            let sql=String::from_utf8(read_bounded(arg(a,7)?,1024*1024)?).map_err(|_|Error::Invalid("SQL must be UTF-8"))?;
            if a.len()>1032{return Err(Error::Invalid("too many parameters"));}
            let mut params=Vec::new();let mut budget=sql.len();
            for p in &a[8..]{
                let v=if p=="null"{Value::Null}else{
                    let (ty,x)=p.split_once(':').ok_or(Error::Invalid("typed parameter expected"))?;
                    match ty{
                        "i64"=>Value::Integer(x.parse().map_err(|_|Error::Invalid("invalid i64"))?),
                        "u64"=>Value::Unsigned(x.parse().map_err(|_|Error::Invalid("invalid u64"))?),
                        "real"=>Value::Real(x.parse().map_err(|_|Error::Invalid("invalid real"))?),
                        "bool"=>Value::Boolean(x.parse().map_err(|_|Error::Invalid("invalid bool"))?),
                        "uuid"=>Value::Uuid(atomdb::relational::parse_uuid(x)?),
                        "decimal"=>Value::Decimal(atomdb::relational::Decimal::parse(x)?),
                        "date"=>Value::Date(atomdb::relational::Date::parse(x)?),
                        "time"=>Value::Time(atomdb::relational::Time::parse(x)?),
                        "timestamp"=>Value::Timestamp(atomdb::relational::Timestamp::parse(x)?),
                        "json"=>Value::Json(atomdb::relational::Json::parse(x)?),
                        "text-file"|"blob-file"=>{
                            let b=read_bounded(x,(16*1024*1024usize).saturating_sub(budget))?;
                            budget+=b.len();
                            if ty=="text-file"{Value::Text(String::from_utf8(b).map_err(|_|Error::Invalid("text must be UTF-8"))?)}else{Value::Blob(b)}
                        }
                        _=>return Err(Error::Invalid("unknown parameter type")),
                    }
                };params.push(v);
            }
            let mut client=server::RelClient::connect(addr,arg(a,3)?,arg(a,4)?,Duration::from_secs(10))?;
            require_reply(client.authenticate(arg(a,5)?,&secret)?)?;drop(secret);
            let status=client.execute(&sql,&params,1000,4*1024*1024,|event|{println!("{event:?}");Ok(true)})?;
            require_reply(server::Reply{status,data:vec![]})?;println!("statement completed");
            require_reply(client.quit()?)?;
        }
        "client-get"|"client-put"|"client-delete"|"client-check"=>{
            let cmd=arg(a,1)?;let addr=arg(a,2)?.parse::<SocketAddr>().map_err(|_|Error::Invalid("invalid server address"))?;
            let hostname=arg(a,3)?;let ca=arg(a,4)?;let user=arg(a,5)?;let secret=password(arg(a,6)?)?;
            let mut client=server::Client::connect(addr,hostname,ca,Duration::from_secs(10))?;
            require_reply(client.authenticate(user,&secret)?)?;drop(secret);
            let key=||arg(a,7)?.parse::<u64>().map_err(|_|Error::Invalid("invalid record ID"));
            match cmd{
                "client-get"=>{
                    let bytes=Zeroizing::new(require_reply(client.get(key()?)?)?);let out=std::io::stdout();let mut out=out.lock();
                    for x in bytes.iter(){write!(out,"{x:02x}")?;}writeln!(out)?;
                }
                "client-put"=>{
                    let mut bytes=Zeroizing::new(Vec::new());File::open(arg(a,8)?)?.take(16*1024*1024+1).read_to_end(&mut *bytes)?;
                    if bytes.len()>16*1024*1024{return Err(Error::Invalid("value file exceeds 16 MiB"));}
                    require_reply(client.put(key()?,&bytes)?)?;println!("committed");
                }
                "client-delete"=>{require_reply(client.delete(key()?)?)?;println!("deleted");}
                _=>{
                    let r=require_reply(client.check()?)?;
                    let count=u64::from_le_bytes(r.as_slice().try_into().map_err(|_|Error::Invalid("invalid check response length"))?);
                    println!("verified_records={count}");
                }
            }
            require_reply(client.quit()?)?;
        }
        "help"|"--help"=>println!("ATOM DB 0.4.0 experimental raw/relational TLS server\nusers-create NEW_USERS_FILE USER ROLE PASSWORD_FILE [USER ROLE PASSWORD_FILE ...]\nserve DB.atomdb DB_PASSWORD_FILE USERS_FILE TLS_CERT_PEM TLS_KEY_PEM AUDIT_FILE [LISTEN_ADDR] [--allow-remote] [--db-key-file KEY_FILE]\nclient-get ADDR HOSTNAME CA_FILE USER PASSWORD_FILE KEY\nclient-put ADDR HOSTNAME CA_FILE USER PASSWORD_FILE KEY VALUE_FILE\nclient-delete ADDR HOSTNAME CA_FILE USER PASSWORD_FILE KEY\nclient-check ADDR HOSTNAME CA_FILE USER PASSWORD_FILE\nusers-create-rel NEW_USERS_FILE USER ROLE TABLES_CSV PASSWORD_FILE [USER ROLE TABLES_CSV PASSWORD_FILE ...]\nserve-rel same arguments as serve\nclient-sql ADDR HOSTNAME CA_FILE USER PASSWORD_FILE SQL_FILE [null|i64:N|u64:N|real:N|bool:true|uuid:VALUE|decimal:VALUE|date:VALUE|time:VALUE|timestamp:VALUE|text-file:PATH|blob-file:PATH ...]\nDefault 127.0.0.1:7040. Roles readonly/writer/admin. No anonymous access."),
        _=>return Err(Error::Invalid("unknown server command")),
    }
    Ok(())
}
fn main(){if let Err(e)=main_run(&std::env::args().collect::<Vec<_>>()){eprintln!("ATOM DB server: {e}");std::process::exit(1);}}
