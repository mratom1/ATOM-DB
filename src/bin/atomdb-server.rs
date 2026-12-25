use atomdb::{Db,Error,Result,server::{self,Options,Role,Server,Users},snapshot::SharedDb};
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
fn main_run(a:&[String])->Result<()>{
    match arg(a,1)?{
        "users-create"=>{
            let out=arg(a,2)?;
            if a.len()<6||(a.len()-3)%3!=0{return Err(Error::Invalid("provide username role password-file triples"));}
            let mut users=Users::new()?;
            for chunk in a[3..].chunks_exact(3){users.add(&chunk[0],Role::parse(&chunk[1])?,&password(&chunk[2])?)?;}
            users.save_new(out)?;println!("new private verifier store created");
        }
        "serve"=>{
            let dbfile=arg(a,2)?;let pw=password(arg(a,3)?)?;
            let users=Users::load(arg(a,4)?)?;let tls=server::tls_config(arg(a,5)?,arg(a,6)?)?;
            let audit=arg(a,7)?;
            // Local-only default. Explicit non-loopback opt-in requires
            // final --allow-remote argument; no implicit public binding.
            let addr=a.get(8).map(String::as_str).unwrap_or("127.0.0.1:7040").parse::<SocketAddr>().map_err(|_|Error::Invalid("invalid listen address"))?;
            let mut options=Options::default();let mut db_key=None;let mut flags=a.iter().skip(9);
            while let Some(flag)=flags.next(){match flag.as_str(){
                "--allow-remote"=>options.allow_remote=true,
                "--db-key-file"=>db_key=Some(key_file(flags.next().ok_or(Error::Invalid("missing database key file"))?)?),
                _=>return Err(Error::Invalid("unknown server option")),
            }}
            let db=SharedDb::new(Db::open_encrypted(Path::new(dbfile),&pw,db_key.as_ref().map(|k|&**k))?)?;drop(pw);drop(db_key);
            let server=Server::bind(addr,db,users,tls,audit,options)?;
            println!("ATOM DB raw TLS server listening at {} (TLS 1.3, authentication required)",server.local_addr()?);
            server.serve(Arc::new(AtomicBool::new(false)))?;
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
        "help"|"--help"=>println!("ATOM DB 0.4.0 experimental raw TLS server\nusers-create NEW_USERS_FILE USER ROLE PASSWORD_FILE [USER ROLE PASSWORD_FILE ...]\nserve DB.atomdb DB_PASSWORD_FILE USERS_FILE TLS_CERT_PEM TLS_KEY_PEM AUDIT_FILE [LISTEN_ADDR] [--allow-remote] [--db-key-file KEY_FILE]\nclient-get ADDR HOSTNAME CA_FILE USER PASSWORD_FILE KEY\nclient-put ADDR HOSTNAME CA_FILE USER PASSWORD_FILE KEY VALUE_FILE\nclient-delete ADDR HOSTNAME CA_FILE USER PASSWORD_FILE KEY\nclient-check ADDR HOSTNAME CA_FILE USER PASSWORD_FILE\nDefault 127.0.0.1:7040. Roles readonly/writer/admin. No anonymous access."),
        _=>return Err(Error::Invalid("unknown server command")),
    }
    Ok(())
}
fn main(){if let Err(e)=main_run(&std::env::args().collect::<Vec<_>>()){eprintln!("ATOM DB server: {e}");std::process::exit(1);}}
