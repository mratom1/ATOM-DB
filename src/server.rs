//! Opt-in TLS 1.3 raw server. No network listener in default embedded build.
use crate::{Error,Result,snapshot::{SharedDb,SharedRelDb},remote_sql,relational::Value};
use argon2::{Argon2,Algorithm,Version,Params,PasswordHasher,PasswordVerifier,password_hash::{PasswordHash,SaltString}};
use rustls::{ClientConfig,ClientConnection,RootCertStore,ServerConfig as TlsConfig,ServerConnection,StreamOwned,pki_types::ServerName};
use std::{
    collections::{BTreeMap,BTreeSet},fs::{self,File,OpenOptions},io::{self,Read,Write,BufReader},
    net::{IpAddr,SocketAddr,TcpListener,TcpStream},path::Path,
    sync::{Arc,Mutex,RwLock,RwLockReadGuard,atomic::{AtomicBool,AtomicUsize,Ordering}},
    thread,time::{Duration,Instant,SystemTime,UNIX_EPOCH},
};
use zeroize::Zeroizing;

const FORMAT:&str="ATOMDB-AUTH1";
const FORMAT2:&str="ATOMDB-AUTH2";
const FORMAT3:&str="ATOMDB-AUTH3";
const LOGIN_KEY_BYTES:usize=1952;
#[cfg(feature="server-pq")]
const LOGIN_EXPORTER:&[u8]=b"EXPORTER-ATOMDB-MLDSA65-LOGIN-V1";
const ALPN:&[u8]=b"atomdb-raw-v1";
const REL_ALPN:&[u8]=b"atomdb-rel-v1";
const MAX_USERS:usize=1024;
const MAX_AUTH_FILE:usize=1024*1024;
const MAX_AUTH_FRAME:usize=1+1+64+1024;
const MAX_PEERS:usize=4096;
const MAX_VALUE:usize=16*1024*1024;
pub const AUTH:u8=1;
pub const GET:u8=2;
pub const PUT:u8=3;
pub const DELETE:u8=4;
pub const CHECK:u8=5;
pub const QUIT:u8=6;
/// Authenticated, read-only static ownership binding; unsupported on ordinary raw servers.
pub const TOPOLOGY_BINDING:u8=7;
pub const OK:u8=0;
pub const NOT_FOUND:u8=1;
pub const INVALID:u8=2;
pub const AUTH_REQUIRED:u8=3;
pub const DENIED:u8=4;
pub const RATE_LIMITED:u8=5;
pub const BUSY:u8=6;
pub const SERVER_ERROR:u8=7;
pub const KEY_PROOF_REQUIRED:u8=11;
pub const KEY_PROOF:u8=12;

fn io_other(e:impl std::fmt::Display)->Error{Error::Io(io::Error::other(e.to_string()))}
fn username(s:&str)->bool{
    s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)&&s.len()<=64&&s.bytes().all(|c|c.is_ascii_alphanumeric()||matches!(c,b'_'|b'-'|b'.'))
}
fn kdf()->Result<Argon2<'static>>{
    Ok(Argon2::new(Algorithm::Argon2id,Version::V0x13,Params::new(65_536,3,1,Some(32)).map_err(|_|Error::Invalid("invalid auth KDF parameters"))?))
}
fn hash_password(password:&[u8])->Result<String>{
    if password.len()<12||password.len()>1024{return Err(Error::Invalid("new auth password length 12..1024 bytes"));}
    let mut salt=[0u8;16];getrandom::getrandom(&mut salt).map_err(|_|Error::Invalid("secure randomness unavailable"))?;
    let salt=SaltString::encode_b64(&salt).map_err(io_other)?;
    Ok(kdf()?.hash_password(password,&salt).map_err(io_other)?.to_string())
}
fn parse_hash(phc:&str)->Result<PasswordHash<'_>>{
    // Never allow arbitrary PHC-supplied memory/time cost or custom parameters.
    if phc.len()>512{return Err(Error::Invalid("auth verifier length"));}
    let h=PasswordHash::new(phc).map_err(|_|Error::Invalid("malformed auth verifier"))?;
    if h.algorithm.as_str()!="argon2id"||h.version!=Some(19)||
        h.params.iter().count()!=3||h.params.get_decimal("m")!=Some(65_536)||
        h.params.get_decimal("t")!=Some(3)||h.params.get_decimal("p")!=Some(1)||
        !h.hash.as_ref().is_some_and(|x|x.len()==32){
        return Err(Error::Invalid("auth verifier parameters not allowed"));
    }
    let mut salt=[0;64];
    if !h.salt.as_ref().and_then(|s|s.decode_b64(&mut salt).ok()).is_some_and(|s|s.len()==16){
        return Err(Error::Invalid("auth verifier salt length"));
    }
    Ok(h)
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Role{ReadOnly,Writer,Admin}
impl Role{
    pub fn parse(s:&str)->Result<Self>{match s{"readonly"=>Ok(Self::ReadOnly),"writer"=>Ok(Self::Writer),"admin"=>Ok(Self::Admin),_=>Err(Error::Invalid("unknown role"))}}
    pub fn name(self)->&'static str{match self{Self::ReadOnly=>"readonly",Self::Writer=>"writer",Self::Admin=>"admin"}}
    fn permits(self,command:u8)->bool{
        match command{GET|QUIT|TOPOLOGY_BINDING=>true,PUT|DELETE=>matches!(self,Self::Writer|Self::Admin),CHECK=>self==Self::Admin,_=>false}
    }
}
struct User{role:Role,phc:String,tables:BTreeSet<String>,ids:BTreeSet<u64>,signing_key:Option<Vec<u8>>}
struct Principal{role:Role,ids:BTreeSet<u64>,#[cfg(feature="server-pq")] signing_key:Option<Vec<u8>>}
fn table_name(name:&str)->Result<String>{
    if name.is_empty()||name.len()>128||
        !name.as_bytes().first().is_some_and(|c|c.is_ascii_alphabetic()||*c==b'_')||
        !name.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_'){
        return Err(Error::Invalid("invalid ACL table name"));
    }
    Ok(name.to_ascii_lowercase())
}
#[cfg(feature="server-pq")]
#[path="account_lifecycle.rs"]
mod account_lifecycle;
#[cfg(feature="server-pq")]
pub use account_lifecycle::AccountKeyChange;
#[cfg(feature="server-pq")]
#[path="account_reload.rs"]
mod account_reload;
#[cfg(feature="server-pq")]
pub use account_reload::{AccountConfigurationStatus,AccountReloadHandle};
#[cfg(all(unix,feature="server-pq"))]
#[path="account_activation.rs"]
mod account_activation;
#[cfg(all(unix,feature="server-pq"))]
pub use account_activation::{AccountActivationCheckpoint,ACCOUNT_ACTIVATION_CHECKPOINT_BYTES,
    create_account_activation_journal,inspect_account_activation_journal};
/// Offline provisioning only. PHC verifier strings, not plaintext passwords.
pub struct Users{users:BTreeMap<String,User>,dummy:String,db_identity:Option<[u8;16]>}
impl Users{
    pub fn new()->Result<Self>{
        let mut dummy=Zeroizing::new([0;32]);
        getrandom::getrandom(&mut *dummy).map_err(|_|Error::Invalid("secure randomness unavailable"))?;
        Ok(Self{users:BTreeMap::new(),dummy:hash_password(&*dummy)?,db_identity:None})
    }
    pub fn add(&mut self,name:&str,role:Role,password:&[u8])->Result<()>{
        if !username(name)||self.users.len()>=MAX_USERS{return Err(Error::Invalid("invalid username/user count"));}
        if self.users.contains_key(name){return Err(Error::Exists);}
        let phc=hash_password(password)?;
        self.users.insert(name.into(),User{role,phc,tables:BTreeSet::new(),ids:BTreeSet::new(),signing_key:None});Ok(())
    }
    pub fn add_relational(&mut self,name:&str,role:Role,password:&[u8],tables:&[String])->Result<()>{
        if tables.len()>256||role==Role::Admin&&!tables.is_empty()||role!=Role::Admin&&tables.is_empty(){
            return Err(Error::Invalid("non-admin table ACL required; admin accesses all tables"));
        }
        let mut acl=BTreeSet::new();
        for t in tables{if !acl.insert(table_name(t)?){return Err(Error::Invalid("duplicate ACL table"));}}
        self.add(name,role,password)?;
        self.users.get_mut(name).unwrap().tables=acl;
        Ok(())
    }
    /// Build a new strict authentication store for one encrypted database ID.
    /// Every account must have a distinct independently enrolled public key.
    pub fn pin_database_identity(&mut self,identity:[u8;16])->Result<()>{
        if !cfg!(feature="server-pq"){return Err(Error::Invalid("key authentication requires server-pq"));}
        if identity==[0;16]||self.db_identity.is_some(){return Err(Error::Invalid("invalid/duplicate database identity pin"));}
        self.db_identity=Some(identity);Ok(())
    }
    pub fn require_signing_key(&mut self,name:&str,public_key:&[u8])->Result<()>{
        if !cfg!(feature="server-pq")||self.db_identity.is_none(){return Err(Error::Invalid("pin database identity in server-pq mode first"));}
        if public_key.len()!=LOGIN_KEY_BYTES||public_key.iter().all(|b|*b==0){return Err(Error::Invalid("invalid login public key"));}
        if self.users.values().any(|u|u.signing_key.as_deref()==Some(public_key)){return Err(Error::Invalid("duplicate user public key"));}
        let user=self.users.get_mut(name).ok_or(Error::NotFound)?;
        if user.signing_key.is_some(){return Err(Error::Invalid("user public key already enrolled"));}
        user.signing_key=Some(public_key.to_vec());Ok(())
    }
    fn validate_key_store(&self,require_keys:bool)->Result<()>{
        if self.db_identity.is_some(){
            if !cfg!(feature="server-pq")||self.users.values().any(|u|u.signing_key.is_none()){return Err(Error::Invalid("strict key store requires every account to have an enrolled public key"));}
        }else if require_keys||self.users.values().any(|u|u.signing_key.is_some()){
            return Err(Error::Invalid("strict key-bound auth store required"));
        }
        Ok(())
    }
    fn resolve_tables(&mut self,db:&SharedRelDb)->Result<()>{
        let snapshot=db.snapshot()?;
        for u in self.users.values_mut(){
            u.ids.clear();
            for name in &u.tables{
                let t=snapshot.table(name).map_err(|_|Error::Invalid("ACL table not present in database"))?;
                u.ids.insert(t.id);
            }
        }
        Ok(())
    }
    pub fn save_new(&self,path:impl AsRef<Path>)->Result<()>{
        let p=path.as_ref();crate::backup::require_new(p)?;self.validate_key_store(false)?;
        if self.users.is_empty(){return Err(Error::Invalid("no users configured"));}
        let mut f=tempfile::NamedTempFile::new_in(crate::backup::parent_of(p))?;
        let relational=self.users.values().any(|u|!u.tables.is_empty());
        let header=if let Some(id)=self.db_identity{format!("{FORMAT3}\t{}",hex_auth(&id))}else if relational{FORMAT2.into()}else{FORMAT.into()};writeln!(f,"{header}")?;
        let mut written=header.len()+1;
        for (name,u) in &self.users{
            let line=if let Some(k)=&u.signing_key{
                let acl=u.tables.iter().map(String::as_str).collect::<Vec<_>>().join(",");
                format!("{}\t{}\t{}\t{}\t{}\n",name,u.role.name(),u.phc,acl,hex_auth(k))
            }else if relational{
                let acl=u.tables.iter().map(String::as_str).collect::<Vec<_>>().join(",");
                format!("{}\t{}\t{}\t{}\n",name,u.role.name(),u.phc,acl)
            }else{format!("{}\t{}\t{}\n",name,u.role.name(),u.phc)};
            written=written.checked_add(line.len()).ok_or(Error::Invalid("auth file size overflow"))?;
            if written>MAX_AUTH_FILE{return Err(Error::Invalid("auth file exceeds limit"));}
            f.write_all(line.as_bytes())?;
        }
        f.as_file().sync_all()?;
        f.persist_noclobber(p).map_err(|e|Error::Io(e.error))?;
        #[cfg(unix)] File::open(crate::backup::parent_of(p))?.sync_all()?;
        Ok(())
    }
    pub fn load(path:impl AsRef<Path>)->Result<Self>{
        let p=path.as_ref();let m=fs::symlink_metadata(p)?;
        if !m.file_type().is_file()||m.len()>MAX_AUTH_FILE as u64{return Err(Error::Invalid("auth file type/size"));}
        private_permissions(&m)?;
        let file=File::open(p)?;let opened=file.metadata()?;
        if !opened.is_file()||opened.len()>MAX_AUTH_FILE as u64{return Err(Error::Invalid("auth file type/size"));}
        private_permissions(&opened)?;
        #[cfg(unix)]{
            use std::os::unix::fs::MetadataExt;
            if (m.dev(),m.ino())!=(opened.dev(),opened.ino()){return Err(Error::Invalid("auth file changed during open"));}
        }
        let mut text=String::new();file.take(MAX_AUTH_FILE as u64+1).read_to_string(&mut text)?;
        if text.len()>MAX_AUTH_FILE{return Err(Error::Invalid("auth file too large"));}
        let mut lines=text.lines();
        let header=lines.next().ok_or(Error::Invalid("auth file format"))?;
        let mut result=Self::new()?;
        let relational=match header{FORMAT=>false,FORMAT2=>true,_=>{
            let hex=header.strip_prefix("ATOMDB-AUTH3\t").ok_or(Error::Invalid("auth file format"))?;
            let id=decode_auth_hex(hex,16)?;
            result.pin_database_identity(id.try_into().map_err(|_|Error::Invalid("database identity length"))?)?;
            true
        }};
        for line in lines{
            let mut fields=line.split('\t');let name=fields.next().unwrap_or("");
            let role=Role::parse(fields.next().ok_or(Error::Invalid("missing auth role"))?)?;
            let phc=fields.next().ok_or(Error::Invalid("missing auth verifier"))?;
            let mut tables=BTreeSet::new();
            if relational{
                let acl=fields.next().ok_or(Error::Invalid("missing table ACL field"))?;
                if !acl.is_empty(){
                    for t in acl.split(','){
                        if tables.len()>=256||table_name(t)?!=t||!tables.insert(t.into()){
                            return Err(Error::Invalid("invalid/duplicate ACL table"));
                        }
                    }
                }
                if role==Role::Admin&&!tables.is_empty(){return Err(Error::Invalid("admin ACL must be empty"));}
            }
            let signing_key=if result.db_identity.is_some(){Some(decode_auth_hex(fields.next().ok_or(Error::Invalid("missing login public key"))?,LOGIN_KEY_BYTES)?)}else{None};
            if fields.next().is_some()||!username(name)||result.users.len()>=MAX_USERS||result.users.contains_key(name){return Err(Error::Invalid("auth file record"));}
            parse_hash(phc)?;
            result.users.insert(name.into(),User{role,phc:phc.into(),tables,ids:BTreeSet::new(),signing_key:None});
            if let Some(k)=signing_key{result.require_signing_key(name,&k)?;}
        }
        if result.users.is_empty(){return Err(Error::Invalid("no configured users"));}
        result.validate_key_store(false)?;Ok(result)
    }
    fn verify(&self,name:&str,password:&[u8])->Result<Option<Principal>>{
        if password.is_empty()||password.len()>1024{return Ok(None);}
        // Unknown usernames still run the same bounded KDF on a dummy verifier.
        let user=self.users.get(name);
        let phc=user.map(|u|u.phc.as_str()).unwrap_or(&self.dummy);
        let h=parse_hash(phc)?;
        let valid=kdf()?.verify_password(password,&h).is_ok();
        Ok(if valid{user.map(|u|Principal{role:u.role,ids:u.ids.clone(),#[cfg(feature="server-pq")] signing_key:u.signing_key.clone()})}else{None})
    }
}
fn hex_auth(bytes:&[u8])->String{bytes.iter().map(|b|format!("{b:02x}")).collect()}
fn decode_auth_hex(text:&str,n:usize)->Result<Vec<u8>>{
    if text.len()!=n*2||!text.bytes().all(|b|b.is_ascii_hexdigit()){return Err(Error::Invalid("invalid auth hex length/data"));}
    (0..n).map(|i|u8::from_str_radix(&text[2*i..2*i+2],16).map_err(|_|Error::Invalid("invalid auth hex"))).collect()
}
fn private_permissions(m:&fs::Metadata)->Result<()>{
    #[cfg(unix)]{
        use std::os::unix::fs::PermissionsExt;
        if m.permissions().mode()&0o077!=0{return Err(Error::Invalid("auth/audit file must not be group/world accessible"));}
    }
    #[cfg(not(unix))]let _=m;
    Ok(())
}
fn bounded_file(path:&Path)->Result<BufReader<io::Take<File>>>{
    let f=File::open(path)?;
    if f.metadata()?.len()>1024*1024{return Err(Error::Invalid("TLS certificate/key file too large"));}
    Ok(BufReader::new(f.take(1024*1024+1)))
}
/// Explicit provider selection: standard build remains classical; server-pq
/// builds enforce hybrid ML-KEM-768 + X25519 and AES-256-GCM with no fallback.
/// The historical provider allows classical certificate PKI. Strict PQ certificate
/// policy is an independent opt-in via tls_config_*_strict_pq and connect_with_pq_cert.
pub fn tls_crypto_provider()->Arc<rustls::crypto::CryptoProvider>{
    #[cfg(feature="server-pq")]
    {
        use rustls::crypto::aws_lc_rs;
        let mut provider=aws_lc_rs::default_provider();
        provider.kx_groups=vec![aws_lc_rs::kx_group::X25519MLKEM768];
        provider.cipher_suites=vec![aws_lc_rs::cipher_suite::TLS13_AES_256_GCM_SHA384];
        Arc::new(provider)
    }
    #[cfg(not(feature="server-pq"))]
    {
        #[allow(deprecated)]
        let provider=rustls::crypto::ring::default_provider();
        Arc::new(provider)
    }
}
pub const TLS_SECURITY_PROFILE:&str=if cfg!(feature="server-pq"){
    "TLS 1.3 / X25519MLKEM768 required / AES-256-GCM; certificate PKI"
}else{"TLS 1.3 / classical certificate PKI"};
fn pq_connection_ok(group:Option<&'static dyn rustls::crypto::SupportedKxGroup>,suite:Option<rustls::SupportedCipherSuite>)->bool{
    !cfg!(feature="server-pq") ||
        (group.map(|g|g.name())==Some(rustls::NamedGroup::X25519MLKEM768) &&
         suite.map(|c|c.suite())==Some(rustls::CipherSuite::TLS13_AES_256_GCM_SHA384))
}
pub fn tls_config(cert:impl AsRef<Path>,key:impl AsRef<Path>)->Result<Arc<TlsConfig>>{
    tls_config_for(cert.as_ref(),key.as_ref(),ALPN,false,None)
}
pub fn tls_config_relational(cert:impl AsRef<Path>,key:impl AsRef<Path>)->Result<Arc<TlsConfig>>{
    tls_config_for(cert.as_ref(),key.as_ref(),REL_ALPN,false,None)
}
/// Strict post-quantum TLS endpoint: hybrid key exchange, AES-256-GCM,
/// ML-DSA-65 public keys and certificate signatures, no fallback.
#[cfg(feature="server-pq")]
pub fn tls_config_strict_pq(cert:impl AsRef<Path>,key:impl AsRef<Path>)->Result<Arc<TlsConfig>>{
    tls_config_for(cert.as_ref(),key.as_ref(),ALPN,true,None)
}
#[cfg(feature="server-pq")]
pub fn tls_config_relational_strict_pq(cert:impl AsRef<Path>,key:impl AsRef<Path>)->Result<Arc<TlsConfig>>{
    tls_config_for(cert.as_ref(),key.as_ref(),REL_ALPN,true,None)
}
#[allow(deprecated)]
fn tls_config_for(cert:&Path,key:&Path,protocol:&[u8],strict_pq_cert:bool,expected_leaf:Option<[u8;64]>)->Result<Arc<TlsConfig>>{
    let mut cert_file=bounded_file(cert)?;
    let certs=rustls_pemfile::certs(&mut cert_file).collect::<std::result::Result<Vec<_>,_>>()?;
    if let Some(pin)=expected_leaf{
        use blake2::{Blake2b512,Digest};
        let first=certs.first().ok_or(Error::Invalid("missing topology TLS leaf"))?;
        let digest:[u8;64]=Blake2b512::digest(first.as_ref()).into();
        if digest!=pin{return Err(Error::Invalid("server TLS leaf differs from independently signed topology"));}
    }
    private_permissions(&fs::metadata(key)?)?;
    let mut key_file=bounded_file(key)?;
    let key=rustls_pemfile::private_key(&mut key_file)?.ok_or(Error::Invalid("missing TLS private key"))?;
    #[cfg(feature="server-pq")]
    let mut config=if strict_pq_cert{
        let provider=crate::pq_tls_policy::provider()?;
        let resolver=crate::pq_tls_policy::server_key(certs,key,&provider)?;
        TlsConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13]).map_err(io_other)?
            .with_no_client_auth().with_cert_resolver(resolver)
    }else{
        TlsConfig::builder_with_provider(tls_crypto_provider())
            .with_protocol_versions(&[&rustls::version::TLS13]).map_err(io_other)?
            .with_no_client_auth().with_single_cert(certs,key).map_err(io_other)?
    };
    #[cfg(not(feature="server-pq"))]
    let mut config={
        if strict_pq_cert{return Err(Error::Invalid("strict PQ certificate policy requires server-pq"));}
        TlsConfig::builder_with_provider(tls_crypto_provider())
            .with_protocol_versions(&[&rustls::version::TLS13]).map_err(io_other)?
            .with_no_client_auth().with_single_cert(certs,key).map_err(io_other)?
    };
    config.alpn_protocols=vec![protocol.to_vec()];
    if cfg!(feature="server-pq"){config.send_tls13_tickets=0;}
    Ok(Arc::new(config))
}

#[derive(Clone,Debug)]
pub struct Options{
    pub max_connections:usize,
    pub max_auth_inflight:usize,
    pub max_value_bytes:usize,
    pub attempts_per_window:u32,
    pub auth_window:Duration,
    pub io_timeout:Duration,
    pub max_audit_bytes:u64,
    pub max_query_rows:u32,
    pub max_query_bytes:u32,
    pub query_timeout:Duration,
    pub max_query_work:u64,
    pub allow_remote:bool,
    pub require_owner_keys:bool,
}
impl Default for Options{fn default()->Self{Self{
    max_connections:8,max_auth_inflight:2,max_value_bytes:1024*1024,
    attempts_per_window:5,auth_window:Duration::from_secs(60),io_timeout:Duration::from_secs(5),
    max_audit_bytes:16*1024*1024,max_query_rows:1000,max_query_bytes:4*1024*1024,query_timeout:Duration::from_secs(30),max_query_work:10_000_000,allow_remote:false,require_owner_keys:false,
}}}
impl Options{
    fn validate(&self)->Result<()>{
        if !(1..=32).contains(&self.max_connections)||!(1..=4).contains(&self.max_auth_inflight)||self.max_auth_inflight>self.max_connections||
            !(1..=MAX_VALUE).contains(&self.max_value_bytes)||self.max_connections.checked_mul(self.max_value_bytes).is_none_or(|n|n>128*1024*1024)||
            !(1..=1000).contains(&self.attempts_per_window)||self.auth_window<Duration::from_secs(1)||self.auth_window>Duration::from_secs(3600)||
            self.io_timeout<Duration::from_millis(100)||self.io_timeout>Duration::from_secs(60)||
            !(1024..=1024*1024*1024).contains(&self.max_audit_bytes)||
            !(1..=10000).contains(&self.max_query_rows)||!(128..=16*1024*1024).contains(&self.max_query_bytes)||self.query_timeout.is_zero()||self.query_timeout>Duration::from_secs(86400)||self.max_query_work==0{
            return Err(Error::Invalid("server resource options outside bounds"));
        }
        Ok(())
    }
}
struct Audit{file:Mutex<File>,limit:u64}
impl Audit{
    fn open(path:&Path,limit:u64)->Result<Self>{
        // New audit segment only. Never append to an arbitrary existing
        // file, including the database or a hard-linked alias.
        let mut options=OpenOptions::new();options.create_new(true).append(true);
        #[cfg(unix)]{use std::os::unix::fs::OpenOptionsExt;options.mode(0o600);}
        let f=options.open(path)?;
        #[cfg(unix)]File::open(crate::backup::parent_of(path))?.sync_all()?;
        Ok(Self{file:Mutex::new(f),limit})
    }
    fn log(&self,peer:IpAddr,user:&str,op:&str,result:&str)->Result<()>{
        let now=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        let name=if username(user){user}else{"-"};
        let line=format!("{now}\t{peer}\t{name}\t{op}\t{result}\n");
        let mut f=self.file.lock().map_err(|_|Error::Poisoned)?;
        if f.metadata()?.len().checked_add(line.len()as u64).is_none_or(|n|n>self.limit){return Err(Error::Invalid("audit log full"));}
        f.write_all(line.as_bytes())?;f.sync_data()?;Ok(())
    }
}
struct Rate{peers:BTreeMap<IpAddr,(Instant,u32)>,window:Duration,limit:u32}
impl Rate{
    fn allow(&mut self,peer:IpAddr)->bool{
        let now=Instant::now();let window=self.window;
        self.peers.retain(|_,(start,_)|now.duration_since(*start)<window);
        if !self.peers.contains_key(&peer)&&self.peers.len()>=MAX_PEERS{return false;}
        let entry=self.peers.entry(peer).or_insert((now,0));
        if entry.1>=self.limit{return false;}
        entry.1+=1;true
    }
}
struct Guard{counter:Arc<AtomicUsize>}
impl Drop for Guard{fn drop(&mut self){self.counter.fetch_sub(1,Ordering::AcqRel);}}
fn reserve(counter:&Arc<AtomicUsize>,limit:usize)->Option<Guard>{
    let mut n=counter.load(Ordering::Acquire);
    loop{
        if n>=limit{return None;}
        match counter.compare_exchange_weak(n,n+1,Ordering::AcqRel,Ordering::Acquire){
            Ok(_)=>return Some(Guard{counter:counter.clone()}),Err(current)=>n=current,
        }
    }
}
#[derive(Clone)]
pub struct Monitor{active:Arc<AtomicUsize>,rejected:Arc<AtomicUsize>}
impl Monitor{
    pub fn active(&self)->usize{self.active.load(Ordering::Acquire)}
    pub fn rejected(&self)->usize{self.rejected.load(Ordering::Acquire)}
}
enum Backend{Raw(SharedDb),Relational(SharedRelDb),
    #[cfg(all(unix,feature="server-pq"))] QuorumRaw(Arc<AutoElection>),
}
/// Auth snapshots are cheap Arc clones. Admission locks guard one complete
/// operation (including durable commit and response); never hold them while
/// waiting for a new network request or while computing an auth challenge.
struct AuthGeneration{
    users:Arc<Users>,epoch:u64,
    #[cfg(feature="server-pq")]
    previous:BTreeSet<[u8;32]>,
    #[cfg(feature="server-pq")]
    retired_keys:BTreeSet<[u8;32]>,
    #[cfg(all(unix,feature="server-pq"))]
    durable:Option<account_activation::AccountActivationJournal>,
}
struct AuthState{
    current:RwLock<AuthGeneration>,pending:AtomicBool,active:AtomicUsize,stopped:AtomicBool,failed_closed:AtomicBool,
    #[cfg(feature="server-pq")]
    reload_lock:Mutex<()>,
}
struct StopFlag<'a>(&'a AtomicBool);
impl Drop for StopFlag<'_>{fn drop(&mut self){self.0.store(true,Ordering::Release);}}
struct AuthPermit<'a>{_generation:RwLockReadGuard<'a,AuthGeneration>,active:&'a AtomicUsize}
impl Drop for AuthPermit<'_>{fn drop(&mut self){self.active.fetch_sub(1,Ordering::AcqRel);}}
impl AuthState{
    fn new(users:Users)->Self{
        Self{current:RwLock::new(AuthGeneration{
            users:Arc::new(users),epoch:1,
            #[cfg(feature="server-pq")]
            previous:BTreeSet::new(),
            #[cfg(feature="server-pq")]
            retired_keys:BTreeSet::new(),
            #[cfg(all(unix,feature="server-pq"))]
            durable:None,
        }),pending:AtomicBool::new(false),active:AtomicUsize::new(0),stopped:AtomicBool::new(false),failed_closed:AtomicBool::new(false),
            #[cfg(feature="server-pq")]
            reload_lock:Mutex::new(()),
        }
    }
    fn snapshot(&self)->Result<Option<(u64,Arc<Users>)>>{
        if self.pending.load(Ordering::Acquire)||self.failed_closed.load(Ordering::Acquire){return Ok(None);}
        let g=self.current.read().map_err(|_|Error::Poisoned)?;
        if self.pending.load(Ordering::Acquire)||self.failed_closed.load(Ordering::Acquire){return Ok(None);}
        Ok(Some((g.epoch,g.users.clone())))
    }
    fn admit(&self,epoch:u64)->Result<Option<AuthPermit<'_>>>{
        // Reject rather than queue old sessions behind pending activation.
        // Double-check after locking closes the race with a new reload.
        if self.pending.load(Ordering::Acquire)||self.failed_closed.load(Ordering::Acquire){return Ok(None);}
        let g=self.current.read().map_err(|_|Error::Poisoned)?;
        if g.epoch!=epoch||self.pending.load(Ordering::Acquire)||self.failed_closed.load(Ordering::Acquire){return Ok(None);}
        self.active.fetch_add(1,Ordering::AcqRel);
        Ok(Some(AuthPermit{_generation:g,active:&self.active}))
    }
}

#[cfg(all(unix,feature="server-pq"))]
#[path="replica_pull.rs"]
mod replica_pull;
#[cfg(all(unix,feature="server-pq"))]
pub use replica_pull::{ReplicaClient,ReplicaPullOptions};
#[cfg(all(unix,feature="server-pq"))]
#[path="replica_follow.rs"]
mod replica_follow;
#[cfg(all(unix,feature="server-pq"))]
pub use replica_follow::{ReplicaFollower,ReplicaFollowPolicy,ReplicaFollowStep,ReplicaAuthority,ReplicaAuthorityStep,publish_replica_target,retryable_replica_follow_error};

struct RawPartition{first:u64,last:u64,binding:Vec<u8>}
struct State{
    db:Backend,protocol:&'static [u8],auth:AuthState,tls:Arc<TlsConfig>,audit:Audit,
    rate:Mutex<Rate>,auth_active:Arc<AtomicUsize>,options:Options,session_idle_ms:AtomicUsize,
    raw_partition:Option<RawPartition>,
    #[cfg(all(unix,feature="server-pq"))]
    pull:Option<replica_pull::PullState>,
}
pub struct Server{listener:TcpListener,state:Arc<State>,monitor:Monitor}
impl Server{
    pub fn bind(addr:SocketAddr,db:SharedDb,users:Users,tls:Arc<TlsConfig>,audit_path:impl AsRef<Path>,options:Options)->Result<Self>{
        if !db.stats()?.encrypted{return Err(Error::Invalid("server requires encrypted raw database"));}
        if users.users.values().any(|u|!u.tables.is_empty()){return Err(Error::Invalid("relational ACL store not valid for raw server"));}
        Self::bind_backend(addr,Backend::Raw(db),ALPN,users,tls,audit_path.as_ref(),options,None)
    }
    pub fn bind_relational(addr:SocketAddr,db:SharedRelDb,mut users:Users,tls:Arc<TlsConfig>,audit_path:impl AsRef<Path>,options:Options)->Result<Self>{
        if !db.stats()?.encrypted{return Err(Error::Invalid("server requires encrypted relational database"));}
        users.resolve_tables(&db)?;
        Self::bind_backend(addr,Backend::Relational(db),REL_ALPN,users,tls,audit_path.as_ref(),options,None)
    }
    /// Bind an opt-in full-archive pull endpoint on a strict PQ relational listener.
    /// A regular relational listener never enables this extension.
    #[cfg(all(unix,feature="server-pq"))]
    #[allow(clippy::too_many_arguments)]
    pub fn bind_relational_replica(addr:SocketAddr,db:SharedRelDb,users:Users,cert:impl AsRef<Path>,key:impl AsRef<Path>,
        audit_path:impl AsRef<Path>,options:Options,pull:ReplicaPullOptions)->Result<Self>{
        options.validate()?;
        if !options.require_owner_keys||options.max_value_bytes+9<2*crate::pitr::PITR_CHECKPOINT_BYTES+10{
            return Err(Error::Invalid("replica pull requires AUTH3 and minimum frame budget"));
        }
        db.pitr_checkpoint()?; // fail before binding if no native attached archive
        let state=replica_pull::PullState::new(pull,&users)?;
        let tls=tls_config_relational_strict_pq(cert,key)?;
        let mut server=Self::bind_relational(addr,db,users,tls,audit_path,options)?;
        Arc::get_mut(&mut server.state).ok_or(Error::Poisoned)?.pull=Some(state);
        Ok(server)
    }
    /// Open one durable, immutable, signed raw partition; the server owns the
    /// exclusive source handle, and every network key is checked before
    /// lookup or mutation. Strict PQ cert config uses the exact authenticated
    /// leaf from this same read, not a separately inspected earlier file.
    #[cfg(all(unix,feature="server-pq"))]
    #[allow(clippy::too_many_arguments)]
    pub fn bind_partition(addr:SocketAddr,source:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>,
        topology:&crate::topology::VerifiedTopology,users:Users,cert:impl AsRef<Path>,tls_key:impl AsRef<Path>,
        audit_path:impl AsRef<Path>,options:Options)->Result<Self>{
        if !options.require_owner_keys{return Err(Error::Invalid("signed partition server requires owner key authentication"));}
        if users.users.values().any(|u|!u.tables.is_empty()){return Err(Error::Invalid("relational ACL store not valid for raw server"));}
        let (native,ownership)=crate::topology::open_associated(source.as_ref(),password,key,topology)?;
        if users.db_identity!=Some(ownership.partition.database_identity){return Err(Error::Invalid("AUTH3 users store differs from partition identity"));}
        let tls=tls_config_for(cert.as_ref(),tls_key.as_ref(),ALPN,true,Some(ownership.partition.leaf_der_blake2b512))?;
        let raw_partition=RawPartition{first:ownership.partition.first,last:ownership.partition.last,binding:topology.binding_bytes(ownership.partition.database_identity)?};
        let db=SharedDb::new(native)?;
        Self::bind_backend(addr,Backend::Raw(db),ALPN,users,tls,audit_path.as_ref(),options,Some(raw_partition))
    }
    fn bind_backend(addr:SocketAddr,db:Backend,protocol:&'static [u8],users:Users,tls:Arc<TlsConfig>,audit_path:&Path,options:Options,raw_partition:Option<RawPartition>)->Result<Self>{
        options.validate()?;
        if !addr.ip().is_loopback()&&!options.allow_remote{return Err(Error::Invalid("explicit remote bind opt-in required"));}
        if users.users.is_empty(){return Err(Error::Invalid("no configured users"));}
        users.validate_key_store(options.require_owner_keys)?;
        if let Some(id)=users.db_identity{
            let actual=match &db{Backend::Raw(db)=>db.capture_rollback_anchor()?.identity(),Backend::Relational(db)=>db.capture_rollback_anchor()?.identity(),
                #[cfg(all(unix,feature="server-pq"))] Backend::QuorumRaw(auto)=>auto.client_identity()};
            if id!=actual{return Err(Error::Invalid("auth store pinned to a different database"));}
        }
        let listener=TcpListener::bind(addr)?;listener.set_nonblocking(true)?;
        let audit=Audit::open(audit_path,options.max_audit_bytes)?;
        let rate=Rate{peers:BTreeMap::new(),window:options.auth_window,limit:options.attempts_per_window};
        let state=Arc::new(State{db,protocol,auth:AuthState::new(users),tls,audit,rate:Mutex::new(rate),auth_active:Arc::new(AtomicUsize::new(0)),options,session_idle_ms:AtomicUsize::new(300_000),raw_partition,#[cfg(all(unix,feature="server-pq"))]pull:None});
        Ok(Self{listener,state,monitor:Monitor{active:Arc::new(AtomicUsize::new(0)),rejected:Arc::new(AtomicUsize::new(0))}})
    }
    pub fn local_addr(&self)->Result<SocketAddr>{Ok(self.listener.local_addr()?)}
    pub fn monitor(&self)->Monitor{self.monitor.clone()}
    /// Explicit trusted local operator handle; no remote admin protocol.
    /// Does not keep the listener or database alive after shutdown.
    #[cfg(feature="server-pq")]
    pub fn account_reload_handle(&self)->Result<AccountReloadHandle>{
        AccountReloadHandle::new(&self.state)
    }
    /// Opt in before serve() to the authenticated durable activation journal.
    /// Startup refuses a verifier store that does not match its exact head.
    /// An attachment error poisons this bound listener; callers cannot
    /// accidentally ignore the error and fall back to ephemeral auth.
    #[cfg(all(unix,feature="server-pq"))]
    pub fn enable_durable_account_activation(&mut self,dir:impl AsRef<Path>,management_key:&[u8;32],
        minimum:Option<AccountActivationCheckpoint>)->Result<AccountActivationCheckpoint>{
        let result=account_reload::attach_durable(&self.state,dir.as_ref(),management_key,minimum);
        if result.is_err(){self.state.auth.failed_closed.store(true,Ordering::Release);}
        result
    }

    /// Set the bounded interactive SQL idle wait before serve(). Existing
    /// Options struct and raw-server network behavior remain compatible.
    pub fn set_relational_idle_timeout(&mut self,timeout:Duration)->Result<()>{
        if !matches!(&self.state.db,Backend::Relational(_))||timeout<Duration::from_secs(1)||timeout>Duration::from_secs(300){
            return Err(Error::Invalid("relational idle timeout outside bounds"));
        }
        self.state.session_idle_ms.store(timeout.as_millis() as usize,Ordering::Relaxed);
        Ok(())
    }

    pub fn serve(self,stop:Arc<AtomicBool>)->Result<()>{
        if self.state.auth.failed_closed.load(Ordering::Acquire){return Err(Error::Poisoned);}
        let stop_flag=StopFlag(&self.state.auth.stopped);
        let mut threads:Vec<thread::JoinHandle<()>>=Vec::new();
        let result=loop{
            let mut i=0;
            while i<threads.len(){if threads[i].is_finished(){let _=threads.swap_remove(i).join();}else{i+=1;}}
            if stop.load(Ordering::Acquire){break Ok(());}
            match self.listener.accept(){
                Ok((socket,peer))=>{
                    if let Some(guard)=reserve(&self.monitor.active,self.state.options.max_connections){
                        let state=self.state.clone();let stop=stop.clone();
                        match thread::Builder::new().name("atomdb-client".into()).spawn(move||{
                            let _guard=guard;
                            let _=state.session(socket,peer.ip(),&stop);
                        }){
                            Ok(worker)=>threads.push(worker),
                            Err(e)=>break Err(Error::Io(e)),
                        }
                    }else{self.monitor.rejected.fetch_add(1,Ordering::Relaxed);drop(socket);}
                }
                Err(e)if e.kind()==io::ErrorKind::WouldBlock=>thread::sleep(Duration::from_millis(5)),
                Err(e)=>break Err(e.into()),
            }
        };
        drop(stop_flag); // No new live activation after accept loop stops.
        for t in threads{let _=t.join();}
        // Wait for any trusted operator reload that began before stop; its
        // final gate checks stopped and returns without late publication.
        #[cfg(feature="server-pq")]
        let _reload=self.state.auth.reload_lock.lock().map_err(|_|Error::Poisoned)?;
        result
    }
}
/// Absolute network-phase deadline, not just a per-read idle timer. A
/// slow client cannot extend one frame indefinitely by sending single bytes.
struct DeadlineSocket{inner:TcpStream,timeout:Duration,deadline:Instant}
impl DeadlineSocket{
    fn new(inner:TcpStream,timeout:Duration)->io::Result<Self>{
        inner.set_nodelay(true)?;
        Ok(Self{inner,timeout,deadline:Instant::now()+timeout})
    }
    fn reset(&mut self){self.deadline=Instant::now()+self.timeout;}
    fn remaining(&self)->io::Result<Duration>{
        self.deadline.checked_duration_since(Instant::now()).filter(|t|!t.is_zero())
            .ok_or_else(||io::Error::new(io::ErrorKind::TimedOut,"ATOM DB network phase deadline"))
    }
}
impl Read for DeadlineSocket{
    fn read(&mut self,b:&mut [u8])->io::Result<usize>{self.inner.set_read_timeout(Some(self.remaining()?))?;self.inner.read(b)}
}
impl Write for DeadlineSocket{
    fn write(&mut self,b:&[u8])->io::Result<usize>{self.inner.set_write_timeout(Some(self.remaining()?))?;self.inner.write(b)}
    fn flush(&mut self)->io::Result<()>{self.inner.set_write_timeout(Some(self.remaining()?))?;self.inner.flush()}
}
fn read_frame(r:&mut impl Read,max:usize)->Result<Option<Zeroizing<Vec<u8>>>>{
    let mut h=[0;4];
    if r.read(&mut h[..1])?==0{return Ok(None);}
    finish_frame(r,h,max)
}
fn finish_frame(r:&mut impl Read, mut h:[u8;4], max:usize)->Result<Option<Zeroizing<Vec<u8>>>>{
    r.read_exact(&mut h[1..])?;
    let n=u32::from_be_bytes(h)as usize;
    if n==0||n>max{return Err(Error::Invalid("protocol frame length"));}
    let mut b=Zeroizing::new(vec![0;n]);r.read_exact(&mut b)?;Ok(Some(b))
}
/// Authenticated relational sessions may idle while a human edits SQL.
/// Poll at the existing short network timeout so shutdown remains bounded.
/// Once the first plaintext frame byte arrives, the rest of the frame still
/// has the original absolute I/O deadline. No unauthenticated timeout changes.
fn read_authenticated_frame(
    stream:&mut StreamOwned<ServerConnection,DeadlineSocket>,max:usize,
    idle:Duration,stop:&AtomicBool,
)->Result<Option<Zeroizing<Vec<u8>>>>{
    let end=Instant::now()+idle;
    loop{
        if stop.load(Ordering::Acquire){return Ok(None);}
        let now=Instant::now();
        let Some(remaining)=end.checked_duration_since(now).filter(|t|!t.is_zero())else{return Ok(None);};
        stream.sock.deadline=now+remaining.min(stream.sock.timeout);
        let mut h=[0;4];
        match stream.read(&mut h[..1]){
            Ok(0)=>return Ok(None),
            Ok(1)=>{stream.sock.reset();return finish_frame(stream,h,max);},
            Ok(_)=>return Err(Error::Invalid("invalid first frame byte")),
            Err(e)if matches!(e.kind(),io::ErrorKind::TimedOut|io::ErrorKind::WouldBlock)=>continue,
            Err(e)=>return Err(e.into()),
        }
    }
}
fn write_frame(w:&mut impl Write,body:&[u8])->Result<()>{
    let n=u32::try_from(body.len()).map_err(|_|Error::Invalid("protocol frame length"))?;
    if n==0{return Err(Error::Invalid("empty protocol frame"));}
    w.write_all(&n.to_be_bytes())?;w.write_all(body)?;w.flush()?;Ok(())
}
fn reply(w:&mut impl Write,status:u8,data:&[u8])->Result<()>{
    let len=u32::try_from(data.len().checked_add(1).ok_or(Error::Invalid("reply length"))?).map_err(|_|Error::Invalid("reply length"))?;
    w.write_all(&len.to_be_bytes())?;w.write_all(&[status])?;w.write_all(data)?;w.flush()?;Ok(())
}
fn parse_auth(b:&[u8])->Option<(&str,&[u8])>{
    if b.len()<3||b[0]!=AUTH{return None;}
    let n=b[1]as usize;
    if n==0||n>64||b.len()<=2+n{return None;}
    let name=std::str::from_utf8(&b[2..2+n]).ok()?;
    let pw=&b[2+n..];if !username(name)||pw.len()>1024{return None;}
    Some((name,pw))
}
fn key(b:&[u8])->u64{u64::from_le_bytes(b[1..9].try_into().unwrap())}
fn op_name(cmd:u8)->&'static str{match cmd{GET=>"get",PUT=>"put",DELETE=>"delete",CHECK=>"check",QUIT=>"quit",TOPOLOGY_BINDING=>"topology_binding",_=>"invalid"}}
impl State{
    fn session(&self,socket:TcpStream,peer:IpAddr,stop:&AtomicBool)->Result<()>{
        let mut socket=DeadlineSocket::new(socket,self.options.io_timeout)?;
        let mut conn=ServerConnection::new(self.tls.clone()).map_err(io_other)?;
        conn.set_buffer_limit(Some(64*1024));
        while conn.is_handshaking(){
            if let Err(e)=conn.complete_io(&mut socket){let _=self.audit.log(peer,"-","tls","failed");return Err(e.into());}
        }
        if conn.alpn_protocol()!=Some(self.protocol)||conn.protocol_version()!=Some(rustls::ProtocolVersion::TLSv1_3){self.audit.log(peer,"-","tls","protocol_denied")?;return Err(Error::Invalid("TLS1.3 ALPN required"));}
        if !pq_connection_ok(conn.negotiated_key_exchange_group(),conn.negotiated_cipher_suite()){
            self.audit.log(peer,"-","tls","pq_profile_denied")?;return Err(Error::Invalid("required hybrid TLS profile not negotiated"));
        }
        let mut stream=StreamOwned::new(conn,socket);
        stream.sock.reset();
        let b=match read_frame(&mut stream,MAX_AUTH_FRAME){
            Ok(Some(b))=>b,Ok(None)=>return Ok(()),
            Err(e)=>{self.audit.log(peer,"-","auth","malformed_frame")?;return Err(e);}
        };
        let allowed=self.rate.lock().map_err(|_|Error::Poisoned)?.allow(peer);
        if !allowed{self.audit.log(peer,"-","auth","rate_limited")?;stream.sock.reset();reply(&mut stream,RATE_LIMITED,&[])?;return Ok(());}
        let Some((name,password))=parse_auth(&b)else{
            self.audit.log(peer,"-","auth","required")?;stream.sock.reset();reply(&mut stream,AUTH_REQUIRED,&[])?;return Ok(());
        };
        let Some(guard)=reserve(&self.auth_active,self.options.max_auth_inflight)else{
            self.audit.log(peer,name,"auth","busy")?;stream.sock.reset();reply(&mut stream,BUSY,&[])?;return Ok(());
        };
        let Some((auth_epoch,auth_users))=self.auth.snapshot()? else{
            self.audit.log(peer,name,"auth","configuration_pending")?;
            stream.sock.reset();reply(&mut stream,BUSY,&[])?;return Ok(());
        };
        let role=auth_users.verify(name,password);
        drop(guard);
        let role=match role{
            Ok(Some(role))=>role,
            _=>{self.audit.log(peer,name,"auth","denied")?;stream.sock.reset();reply(&mut stream,AUTH_REQUIRED,&[])?;return Ok(());}
        };
        let name=name.to_owned();drop(b); // zeroizes auth frame bytes
        #[cfg(feature="server-pq")]
        if let Some(public_key)=&role.signing_key{
            let identity=auth_users.db_identity.ok_or(Error::Invalid("missing login database identity"))?;
            let mut nonce=[0u8;32];getrandom::getrandom(&mut nonce).map_err(|_|Error::Invalid("secure randomness unavailable"))?;
            let binding=stream.conn.export_keying_material([0u8;32],LOGIN_EXPORTER,Some(self.protocol)).map_err(io_other)?;
            let mut challenge=[0u8;48];challenge[..16].copy_from_slice(&identity);challenge[16..].copy_from_slice(&nonce);
            // Exactly one proof, bounded by one absolute network phase deadline.
            self.audit.log(peer,&name,"key_auth","challenge")?;
            stream.sock.reset();reply(&mut stream,KEY_PROOF_REQUIRED,&challenge)?;
            let proof=read_frame(&mut stream,1+crate::pq_identity::SIGNATURE_BYTES);
            let valid=matches!(proof,Ok(Some(ref b)) if b.len()==1+crate::pq_identity::SIGNATURE_BYTES && b[0]==KEY_PROOF && crate::pq_identity::verify_login_challenge(public_key,identity,nonce,binding,&name,&b[1..]).is_ok());
            if !valid{
                self.audit.log(peer,&name,"key_auth","denied")?;
                stream.sock.reset();let _=reply(&mut stream,AUTH_REQUIRED,&[]);return Ok(());
            }
            self.audit.log(peer,&name,"key_auth","ok")?;
        }
        // A successful password/key proof from an old snapshot never gains
        // authority if a reload began or completed during authentication.
        let Some(auth_permit)=self.auth.admit(auth_epoch)? else{
            self.audit.log(peer,&name,"auth","configuration_changed")?;
            stream.sock.reset();reply(&mut stream,AUTH_REQUIRED,&[])?;return Ok(());
        };
        self.audit.log(peer,&name,"auth","ok")?;
        stream.sock.reset();reply(&mut stream,OK,&[])?;
        drop(auth_permit);drop(auth_users);
        #[cfg(all(unix,feature="server-pq"))]
        let mut transfer=None;
        let mut snapshot:Option<(crate::snapshot::SqlSnapshotTx,Instant)>=None;
        loop{
            if stop.load(Ordering::Acquire){break;}
            stream.sock.reset();
            let frame=if matches!(&self.db,Backend::Relational(_)){
                {
                    let idle=Duration::from_millis(self.session_idle_ms.load(Ordering::Relaxed) as u64);
                    let idle=snapshot.as_ref().map_or(idle,|(_,deadline)|idle.min(deadline.saturating_duration_since(Instant::now())));
                    read_authenticated_frame(&mut stream,self.options.max_value_bytes+9,idle,stop)
                }
            }else{read_frame(&mut stream,self.options.max_value_bytes+9)};
            let b=match frame{
                Ok(Some(b))=>b,Ok(None)=>break,
                Err(e)=>{self.audit.log(peer,&name,"frame","malformed")?;return Err(e);}
            };
            if stop.load(Ordering::Acquire){break;}
            // Admission spans validation, SQL/raw execution, any durable
            // write, audit and response. Reload cannot acknowledge until all
            // these guards drain; an old session cannot begin a later write.
            let Some(_command_permit)=self.auth.admit(auth_epoch)? else{
                self.audit.log(peer,&name,"auth","session_configuration_changed")?;
                stream.sock.reset();reply(&mut stream,AUTH_REQUIRED,&[])?;break;
            };
            let cmd=b[0];
            if let Backend::Relational(db)=&self.db{
                #[cfg(all(unix,feature="server-pq"))]
                {
                    if replica_pull::is_command(cmd){
                        if snapshot.take().is_some(){stream.sock.reset();reply(&mut stream,INVALID,&[])?;continue;}
                        self.pull_command(db,&role,peer,&name,&b,&mut stream,&mut transfer)?;
                        continue;
                    }
                    // Unrelated commands terminate any outstanding spool.
                    transfer=None;
                }
                if cmd==QUIT&&b.len()==1{
                    self.audit.log(peer,&name,"quit","ok")?;stream.sock.reset();reply(&mut stream,OK,&[])?;break;
                }
                if cmd==remote_sql::SNAPSHOT_BEGIN&&b.len()==1{
                    if snapshot.is_some(){snapshot=None;stream.sock.reset();reply(&mut stream,INVALID,&[])?;continue;}
                    snapshot=Some((db.begin_sql_snapshot()?,Instant::now()+Duration::from_secs(60)));
                    self.audit.log(peer,&name,"sql_snapshot_begin","ok")?;stream.sock.reset();reply(&mut stream,OK,&[])?;continue;
                }
                if cmd==remote_sql::SNAPSHOT_ROLLBACK&&b.len()==1{
                    let active=snapshot.take().is_some();self.audit.log(peer,&name,"sql_snapshot_rollback",if active{"ok"}else{"invalid"})?;
                    stream.sock.reset();reply(&mut stream,if active{OK}else{INVALID},&[])?;continue;
                }
                if !matches!(cmd,remote_sql::SQL_COMMAND|remote_sql::SQL_BATCH_COMMAND|remote_sql::SNAPSHOT_QUERY|remote_sql::SNAPSHOT_COMMIT){
                    snapshot=None;self.audit.log(peer,&name,"sql","invalid_command")?;stream.sock.reset();reply(&mut stream,INVALID,&[])?;continue;
                }
                let snapshot_command=matches!(cmd,remote_sql::SNAPSHOT_QUERY|remote_sql::SNAPSHOT_COMMIT);
                if snapshot_command!=snapshot.is_some(){snapshot=None;stream.sock.reset();reply(&mut stream,INVALID,&[])?;continue;}
                self.relational_query(db,&role,peer,&name,&b,&mut stream,&mut snapshot)?;
                continue;
            }
            #[cfg(all(unix,feature="server-pq"))]
            if let Backend::QuorumRaw(auto)=&self.db{
                if cmd==QUIT&&b.len()==1{self.audit.log(peer,&name,"quit","ok")?;stream.sock.reset();reply(&mut stream,OK,&[])?;break;}
                self.quorum_command(auto,&role,peer,&name,&b,&mut stream)?;
                continue;
            }
            let Backend::Raw(db)=&self.db else{unreachable!()};
            let op=op_name(cmd);
            let shape=match cmd{GET|DELETE=>b.len()==9,PUT=>b.len()>=9&&b.len()-9<=self.options.max_value_bytes,CHECK|QUIT|TOPOLOGY_BINDING=>b.len()==1,_=>false};
            if !shape{self.audit.log(peer,&name,op,"invalid")?;stream.sock.reset();reply(&mut stream,INVALID,&[])?;continue;}
            if !role.role.permits(cmd){self.audit.log(peer,&name,op,"denied")?;stream.sock.reset();reply(&mut stream,DENIED,&[])?;continue;}
            if matches!(cmd,GET|PUT|DELETE)&&self.raw_partition.as_ref().is_some_and(|p|key(&b)<p.first||key(&b)>p.last){
                // Do not reveal whether an out-of-range key exists; no intent
                // audit or storage operation occurs for a denied key.
                self.audit.log(peer,&name,op,"partition_denied")?;
                stream.sock.reset();reply(&mut stream,DENIED,&[])?;continue;
            }
            if cmd==QUIT{self.audit.log(peer,&name,op,"ok")?;stream.sock.reset();reply(&mut stream,OK,&[])?;break;}
            if matches!(cmd,PUT|DELETE){self.audit.log(peer,&name,op,"intent")?;}
            let (status,data)=match cmd{
                GET=>match db.get_bounded(key(&b),self.options.max_value_bytes){
                    Ok(Some(v))=>(OK,Zeroizing::new(v)),Ok(None)=>(NOT_FOUND,Zeroizing::new(vec![])),Err(Error::Invalid(_))=>(INVALID,Zeroizing::new(vec![])),Err(_)=>(SERVER_ERROR,Zeroizing::new(vec![]))
                },
                PUT=>match db.put(key(&b),&b[9..]){Ok(())=>(OK,Zeroizing::new(vec![])),Err(_)=>(SERVER_ERROR,Zeroizing::new(vec![]))},
                DELETE=>match db.delete(key(&b)){Ok(true)=>(OK,Zeroizing::new(vec![])),Ok(false)=>(NOT_FOUND,Zeroizing::new(vec![])),Err(_)=>(SERVER_ERROR,Zeroizing::new(vec![]))},
                CHECK=>match db.check(){Ok(n)=>(OK,Zeroizing::new(n.to_le_bytes().to_vec())),Err(_)=>(SERVER_ERROR,Zeroizing::new(vec![]))},
                TOPOLOGY_BINDING=>match &self.raw_partition{Some(p)=>(OK,Zeroizing::new(p.binding.clone())),None=>(INVALID,Zeroizing::new(vec![]))},
                _=>unreachable!()
            };
            let label=match status{OK=>"ok",NOT_FOUND=>"not_found",INVALID=>"invalid",_=>"error"};
            // If audit fails after commit, fail closed connection; client
            // must resolve uncertain outcome rather than blindly retry.
            self.audit.log(peer,&name,op,label)?;
            stream.sock.reset();reply(&mut stream,status,&data)?;
        }
        stream.conn.send_close_notify();let _=stream.flush();Ok(())
    }
    fn relational_query(&self,db:&SharedRelDb,principal:&Principal,peer:IpAddr,name:&str,frame:&[u8],stream:&mut StreamOwned<ServerConnection,DeadlineSocket>,snapshot:&mut Option<(crate::snapshot::SqlSnapshotTx,Instant)>)->Result<()>{
        let query=match remote_sql::decode_query(frame,self.options.max_value_bytes+9){
            Ok(q) if q.rows<=self.options.max_query_rows&&q.bytes<=self.options.max_query_bytes=>q,
            _=>{snapshot.take();self.audit.log(peer,name,"sql","invalid")?;stream.sock.reset();reply(stream,INVALID,&[])?;return Ok(());}
        };
        let now=Instant::now();
        let deadline=if let Some((_,expiry))=snapshot.as_ref(){(now+self.options.query_timeout).min(*expiry)}else{now+self.options.query_timeout};
        if deadline<=now{snapshot.take();self.audit.log(peer,name,"sql_snapshot","expired")?;stream.sock.reset();reply(stream,remote_sql::LIMIT_REPLY,&[])?;return Ok(());}
        let mut control=crate::sql::QueryControl::new(Some(deadline.duration_since(now)),Some(self.options.max_query_work),None)?;
        let mut rows=0u32;let mut total=0u32;
        let authorize=|_:&str,id,write|{
            if principal.role!=Role::Admin&&(id==0||!principal.ids.contains(&id)||write&&principal.role!=Role::Writer){
                return Err(Error::Invalid("remote table access denied"));
            }
            if write{self.audit.log(peer,name,"sql_write","intent")?;}
            Ok(())
        };
        let mut visit=|event|{
            if matches!(event,crate::sql::Event::Transaction(_)){return Ok(());}
            if Instant::now()>deadline{return Err(Error::Invalid("remote result budget exceeded"));}
            if matches!(event,crate::sql::Event::Row(_)){
                rows=rows.checked_add(1).ok_or(Error::Invalid("remote result budget exceeded"))?;
                if rows>query.rows{return Err(Error::Invalid("remote result budget exceeded"));}
            }
            let body=remote_sql::encode_event(&event,self.options.max_value_bytes)
                .map_err(|_|Error::Invalid("remote result budget exceeded"))?.ok_or(Error::Invalid("remote event missing"))?;
            let n=u32::try_from(body.len()+5).map_err(|_|Error::Invalid("remote result budget exceeded"))?;
            total=total.checked_add(n).ok_or(Error::Invalid("remote result budget exceeded"))?;
            if total>query.bytes{return Err(Error::Invalid("remote result budget exceeded"));}
            stream.sock.reset();reply(stream,remote_sql::EVENT_REPLY,&body)?;
            Ok(())
        };
        let result=match frame[0]{
            remote_sql::SQL_BATCH_COMMAND=>db.batch_authorized(&query.sql,&query.params,&mut control,authorize,&mut visit),
            remote_sql::SNAPSHOT_QUERY=>snapshot.as_mut().ok_or(Error::Invalid("snapshot missing"))?.0.query_authorized(&query.sql,&query.params,&mut control,authorize,&mut visit),
            remote_sql::SNAPSHOT_COMMIT=>snapshot.take().ok_or(Error::Invalid("snapshot missing"))?.0.commit_batch_authorized(&query.sql,&query.params,&mut control,authorize,&mut visit)
                .and_then(|committed|if committed{Ok(())}else{Err(Error::Invalid("SQL snapshot conflict"))}),
            _=>db.prepared_authorized(&query.sql,&query.params,&mut control,authorize,&mut visit)
        };
        if result.is_err(){snapshot.take();}
        let status=match result{
            Ok(())=>OK,
            Err(Error::Invalid("SQL snapshot conflict"))=>remote_sql::SNAPSHOT_CONFLICT,
            Err(Error::Invalid("remote table access denied"|"remote SQL statement denied"))=>DENIED,
            Err(Error::Invalid("remote result budget exceeded"|"query work budget exceeded"|"query deadline exceeded"|"query cancelled"))=>remote_sql::LIMIT_REPLY,
            Err(Error::Invalid(_))=>INVALID,
            Err(Error::Io(e))=>{let _=self.audit.log(peer,name,"sql","connection_or_io_error");return Err(e.into());},
            Err(_)=>SERVER_ERROR,
        };
        let label=match status{OK=>"ok",DENIED=>"denied",INVALID=>"invalid",remote_sql::LIMIT_REPLY=>"result_limit",remote_sql::SNAPSHOT_CONFLICT=>"snapshot_conflict",_=>"error"};
        self.audit.log(peer,name,"sql",label)?;
        stream.sock.reset();reply(stream,status,&[])?;
        Ok(())
    }

}

/// Verified TLS raw client. No certificate or hostname verification bypass.
pub struct Client{stream:StreamOwned<ClientConnection,DeadlineSocket>}
pub struct Reply{pub status:u8,pub data:Vec<u8>}
impl Client{

    pub fn connect(addr:SocketAddr,hostname:&str,ca:impl AsRef<Path>,timeout:Duration)->Result<Self>{
        Self::connect_for(addr,hostname,ca.as_ref(),timeout,ALPN,false)
    }
    /// Require ML-DSA-65 certificates, including independently trusted roots,
    /// and ML-DSA-65 handshake authentication. No downgrade to classical PKI.
    #[cfg(feature="server-pq")]
    pub fn connect_with_pq_cert(addr:SocketAddr,hostname:&str,ca:impl AsRef<Path>,timeout:Duration)->Result<Self>{
        Self::connect_for(addr,hostname,ca.as_ref(),timeout,ALPN,true)
    }
    #[allow(deprecated)]
    fn connect_for(addr:SocketAddr,hostname:&str,ca:&Path,timeout:Duration,protocol:&[u8],strict_pq_cert:bool)->Result<Self>{
        if strict_pq_cert&&!cfg!(feature="server-pq"){return Err(Error::Invalid("strict PQ certificate policy requires server-pq"));}
        let mut roots=RootCertStore::empty();let mut f=bounded_file(ca)?;
        for cert in rustls_pemfile::certs(&mut f){
            let cert=cert?;
            #[cfg(feature="server-pq")]
            if strict_pq_cert{crate::pq_tls_policy::roots_add(&mut roots,cert)?;continue;}
            roots.add(cert).map_err(io_other)?;
        }
        if roots.is_empty(){return Err(Error::Invalid("empty TLS trust roots"));}
        #[cfg(feature="server-pq")]
        let mut cfg=if strict_pq_cert{
            let provider=crate::pq_tls_policy::provider()?;
            let verifier=crate::pq_tls_policy::StrictVerifier::new(roots,provider.clone())?;
            // Custom verifier only adds constraints; it delegates chain, name,
            // time and handshake signature verification to WebPKI.
            ClientConfig::builder_with_provider(provider)
                .with_protocol_versions(&[&rustls::version::TLS13]).map_err(io_other)?
                .dangerous().with_custom_certificate_verifier(verifier).with_no_client_auth()
        }else{
            ClientConfig::builder_with_provider(tls_crypto_provider())
                .with_protocol_versions(&[&rustls::version::TLS13]).map_err(io_other)?
                .with_root_certificates(roots).with_no_client_auth()
        };
        #[cfg(not(feature="server-pq"))]
        let mut cfg=ClientConfig::builder_with_provider(tls_crypto_provider())
            .with_protocol_versions(&[&rustls::version::TLS13]).map_err(io_other)?
            .with_root_certificates(roots).with_no_client_auth();
        cfg.alpn_protocols=vec![protocol.to_vec()];
        if cfg!(feature="server-pq"){cfg.resumption=rustls::client::Resumption::disabled();}
        let name=ServerName::try_from(hostname.to_owned()).map_err(io_other)?;
        let mut conn=ClientConnection::new(Arc::new(cfg),name).map_err(io_other)?;
        conn.set_buffer_limit(Some(64*1024));
        if timeout<Duration::from_millis(100)||timeout>Duration::from_secs(60){return Err(Error::Invalid("client timeout bounds"));}
        let mut socket=DeadlineSocket::new(TcpStream::connect_timeout(&addr,timeout)?,timeout)?;
        while conn.is_handshaking(){conn.complete_io(&mut socket)?;}
        if conn.alpn_protocol()!=Some(protocol){return Err(Error::Invalid("TLS ALPN mismatch"));}
        if !pq_connection_ok(conn.negotiated_key_exchange_group(),conn.negotiated_cipher_suite()){
            return Err(Error::Invalid("required hybrid TLS profile not negotiated"));
        }
        Ok(Self{stream:StreamOwned::new(conn,socket)})
    }
    /// Digest of the leaf certificate DER on this already verified TLS
    /// connection. Compare with an independently trusted pin *before*
    /// transmitting application credentials if endpoint pinning is required.
    pub fn verified_peer_leaf_blake2b512(&self)->Result<[u8;64]>{
        use blake2::{Blake2b512,Digest};
        let cert=self.stream.conn.peer_certificates().and_then(|certs|certs.first())
            .filter(|cert|!cert.as_ref().is_empty())
            .ok_or(Error::Invalid("verified peer certificate missing"))?;
        Ok(Blake2b512::digest(cert.as_ref()).into())
    }
    /// Drop a rejected pre-authentication TLS connection without an AUTH
    /// frame. A close notification is best effort, never a request/retry.
    #[cfg(feature="server-pq")]
    pub(crate) fn close_before_authentication(mut self){
        self.stream.conn.send_close_notify();self.stream.sock.reset();let _=self.stream.flush();
    }
    pub fn request(&mut self,b:&[u8])->Result<Reply>{
        self.request_bounded(b,MAX_VALUE+1)
    }
    fn request_bounded(&mut self,b:&[u8],max_reply:usize)->Result<Reply>{
        if b.len()>MAX_VALUE+9{return Err(Error::Invalid("client request length"));}
        self.stream.sock.reset();write_frame(&mut self.stream,b)?;
        self.stream.sock.reset();let response=read_frame(&mut self.stream,max_reply)?.ok_or(Error::Invalid("server disconnected before reply"))?;
        Ok(Reply{status:response[0],data:response[1..].to_vec()})
    }
    pub fn authenticate(&mut self,name:&str,password:&[u8])->Result<Reply>{
        if !username(name)||password.is_empty()||password.len()>1024{return Err(Error::Invalid("invalid auth input"));}
        let mut b=Zeroizing::new(vec![AUTH,name.len()as u8]);b.extend_from_slice(name.as_bytes());b.extend_from_slice(password);self.request(&b)
    }
    #[cfg(feature="server-pq")]
    pub fn authenticate_with_key(&mut self,name:&str,password:&[u8],expected_database_id:[u8;16],key:&crate::pq_identity::OwnerSigningKey)->Result<Reply>{
        let challenge=self.authenticate(name,password)?;
        if challenge.status!=KEY_PROOF_REQUIRED||challenge.data.len()!=48||challenge.data[..16]!=expected_database_id{
            let _=self.stream.sock.inner.shutdown(std::net::Shutdown::Both);
            return Err(Error::Invalid("required database key challenge not returned or identity mismatch"));
        }
        let nonce=challenge.data[16..].try_into().map_err(|_|Error::Invalid("invalid challenge nonce"))?;
        let protocol=self.stream.conn.alpn_protocol().ok_or(Error::Invalid("missing TLS protocol"))?;
        let binding=self.stream.conn.export_keying_material([0u8;32],LOGIN_EXPORTER,Some(protocol)).map_err(io_other)?;
        let signature=key.sign_login_challenge(expected_database_id,nonce,binding,name)?;
        let mut proof=vec![KEY_PROOF];proof.extend_from_slice(&signature);self.request(&proof)
    }
    pub fn get(&mut self,key:u64)->Result<Reply>{let mut b=vec![GET];b.extend_from_slice(&key.to_le_bytes());self.request(&b)}
    pub fn put(&mut self,key:u64,value:&[u8])->Result<Reply>{
        if value.len()>MAX_VALUE{return Err(Error::Invalid("client value bound"));}
        let mut b=Zeroizing::new(vec![PUT]);b.extend_from_slice(&key.to_le_bytes());b.extend_from_slice(value);self.request(&b)
    }
    pub fn delete(&mut self,key:u64)->Result<Reply>{let mut b=vec![DELETE];b.extend_from_slice(&key.to_le_bytes());self.request(&b)}
    pub fn check(&mut self)->Result<Reply>{self.request(&[CHECK])}
    pub fn topology_binding(&mut self)->Result<Reply>{self.request(&[TOPOLOGY_BINDING])}
    pub fn quit(&mut self)->Result<Reply>{self.request(&[QUIT])}
}

/// Verified TLS relational client for bounded typed single-statement SQL.
/// Prior emitted events provisional until final OK.
pub struct RelClient{client:Client,closed:bool,snapshot_active:bool}
impl RelClient{
    pub fn connect(addr:SocketAddr,hostname:&str,ca:impl AsRef<Path>,timeout:Duration)->Result<Self>{
        Ok(Self{client:Client::connect_for(addr,hostname,ca.as_ref(),timeout,REL_ALPN,false)?,closed:false,snapshot_active:false})
    }
    #[cfg(feature="server-pq")]
    pub fn connect_with_pq_cert(addr:SocketAddr,hostname:&str,ca:impl AsRef<Path>,timeout:Duration)->Result<Self>{
        Ok(Self{client:Client::connect_for(addr,hostname,ca.as_ref(),timeout,REL_ALPN,true)?,closed:false,snapshot_active:false})
    }
    pub fn authenticate(&mut self,name:&str,password:&[u8])->Result<Reply>{
        if self.closed{return Err(Error::Invalid("relational client closed"));}
        self.client.authenticate(name,password)
    }
    #[cfg(feature="server-pq")]
    pub fn authenticate_with_key(&mut self,name:&str,password:&[u8],expected_database_id:[u8;16],key:&crate::pq_identity::OwnerSigningKey)->Result<Reply>{
        if self.closed{return Err(Error::Invalid("relational client closed"));}
        self.client.authenticate_with_key(name,password,expected_database_id,key)
    }
    /// Returning false closes transport, returns CLIENT_CANCELLED.
    /// For mutation transport cancellation cannot guarantee rollback if
    /// commit already happened; never blindly retry uncertain operations.
    pub fn execute(&mut self,sql:&str,params:&[Value],rows:u32,bytes:u32,visit:impl FnMut(remote_sql::RemoteEvent)->Result<bool>)->Result<u8>{
        self.execute_impl(sql,params,rows,bytes,remote_sql::SQL_COMMAND,visit)
    }
    /// Execute a bounded batch as one atomic transaction. No cross-request
    /// locks. All callback events remain provisional until status OK.
    pub fn execute_batch(&mut self,sql:&str,params:&[Value],rows:u32,bytes:u32,visit:impl FnMut(remote_sql::RemoteEvent)->Result<bool>)->Result<u8>{
        self.execute_impl(sql,params,rows,bytes,remote_sql::SQL_BATCH_COMMAND,visit)
    }
    /// Capture one connection-scoped server snapshot. No physical writer lock
    /// is retained between calls. The server drops it on expiry or revoke.
    pub fn begin_snapshot(&mut self)->Result<u8>{
        if self.closed||self.snapshot_active{return Err(Error::Invalid("client unavailable or snapshot already active"));}
        let r=match self.client.request(&[remote_sql::SNAPSHOT_BEGIN]){Ok(r)=>r,Err(e)=>{self.close_transport();return Err(e);}};
        if !r.data.is_empty(){self.close_transport();return Err(Error::Invalid("snapshot begin response"));}
        self.snapshot_active=r.status==OK;Ok(r.status)
    }
    pub fn snapshot_query(&mut self,sql:&str,params:&[Value],rows:u32,bytes:u32,visit:impl FnMut(remote_sql::RemoteEvent)->Result<bool>)->Result<u8>{
        self.execute_impl(sql,params,rows,bytes,remote_sql::SNAPSHOT_QUERY,visit)
    }
    pub fn snapshot_commit(&mut self,sql:&str,params:&[Value],rows:u32,bytes:u32,visit:impl FnMut(remote_sql::RemoteEvent)->Result<bool>)->Result<u8>{
        self.execute_impl(sql,params,rows,bytes,remote_sql::SNAPSHOT_COMMIT,visit)
    }
    pub fn rollback_snapshot(&mut self)->Result<u8>{
        if self.closed||!self.snapshot_active{return Err(Error::Invalid("no active client snapshot"));}
        let result=self.client.request(&[remote_sql::SNAPSHOT_ROLLBACK]);self.snapshot_active=false;
        match result{Ok(r) if r.data.is_empty()=>Ok(r.status),Ok(_)=>{self.close_transport();Err(Error::Invalid("snapshot rollback response"))},Err(e)=>{self.close_transport();Err(e)}}
    }
    fn execute_impl(&mut self,sql:&str,params:&[Value],rows:u32,bytes:u32,command:u8,mut visit:impl FnMut(remote_sql::RemoteEvent)->Result<bool>)->Result<u8>{
        if self.closed{return Err(Error::Invalid("relational client closed"));}
        let snapshot_command=matches!(command,remote_sql::SNAPSHOT_QUERY|remote_sql::SNAPSHOT_COMMIT);
        if self.snapshot_active!=snapshot_command{return Err(Error::Invalid("SQL request does not match active snapshot state"));}
        let mut request=Zeroizing::new(remote_sql::encode_query(sql,params,rows,bytes)?);request[0]=command;
        let result=(||{
            self.client.stream.sock.reset();write_frame(&mut self.client.stream,&request)?;
            let mut received_rows=0u32;let mut received_bytes=0u32;
            let deadline=Instant::now()+self.client.stream.sock.timeout;
            loop{
                if Instant::now()>deadline{return Err(Error::Invalid("remote client query deadline"));}
                self.client.stream.sock.reset();
                let response=read_frame(&mut self.client.stream,MAX_VALUE+1)?.ok_or(Error::Invalid("server disconnected before SQL resolution"))?;
                if response[0]!=remote_sql::EVENT_REPLY{
                    if response.len()!=1||!matches!(response[0],OK|NOT_FOUND|INVALID|AUTH_REQUIRED|DENIED|RATE_LIMITED|BUSY|SERVER_ERROR|remote_sql::LIMIT_REPLY|remote_sql::SNAPSHOT_CONFLICT){return Err(Error::Invalid("remote SQL status payload"));}
                    return Ok(response[0]);
                }
                let n=u32::try_from(response.len()+4).map_err(|_|Error::Invalid("remote client result budget"))?;
                received_bytes=received_bytes.checked_add(n).ok_or(Error::Invalid("remote client result budget"))?;
                if received_bytes>bytes{return Err(Error::Invalid("remote client result budget"));}
                let event=remote_sql::decode_event(&response[1..])?;
                if event.kind==remote_sql::ROW{
                    received_rows=received_rows.checked_add(1).ok_or(Error::Invalid("remote client row budget"))?;
                    if received_rows>rows{return Err(Error::Invalid("remote client row budget"));}
                }
                if !visit(event)?{return Ok(remote_sql::CLIENT_CANCELLED);}
            }
        })();
        if snapshot_command&&(command==remote_sql::SNAPSHOT_COMMIT||!matches!(result,Ok(OK))){self.snapshot_active=false;}
        if result.is_err()||matches!(result,Ok(remote_sql::CLIENT_CANCELLED)){self.close_transport();}
        result
    }
    fn close_transport(&mut self){
        let _=self.client.stream.sock.inner.shutdown(std::net::Shutdown::Both);self.closed=true;
    }
    pub fn quit(&mut self)->Result<Reply>{
        if self.closed{return Err(Error::Invalid("relational client closed"));}
        let r=self.client.quit()?;self.closed=true;Ok(r)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn rate_map_bounded_expiration_and_resource_policy(){
        let mut r=Rate{peers:BTreeMap::new(),window:Duration::from_secs(1),limit:2};
        let ip:std::net::IpAddr = "127.0.0.1".parse().unwrap();
        assert!(r.allow(ip));assert!(r.allow(ip));assert!(!r.allow(ip));
        r.peers.get_mut(&ip).unwrap().0=Instant::now()-Duration::from_secs(2);
        assert!(r.allow(ip));
        r.peers.clear();
        for i in 0..MAX_PEERS{r.peers.insert(IpAddr::from((i as u32).to_be_bytes()),(Instant::now(),1));}
        assert!(!r.allow("8.8.8.8".parse().unwrap()));
        let mut opt=Options::default();opt.max_connections=32;opt.max_value_bytes=MAX_VALUE;assert!(opt.validate().is_err());
    }
    #[test]
    fn audit_new_file_only_and_bounded_no_payload(){
        let d=tempfile::tempdir().unwrap();
        let p=d.path().join("audit");
        let existing=d.path().join("other");
        fs::write(&existing,b"untouched").unwrap();
        assert!(Audit::open(&existing,1024).is_err());
        assert_eq!(fs::read(&existing).unwrap(),b"untouched");
        let audit=Audit::open(&p,1024).unwrap();
        let ip="127.0.0.1".parse().unwrap();
        let mut writes=0;
        while audit.log(ip,"reader","get","ok").is_ok(){writes+=1;assert!(writes<100);}
        assert!(writes>0);assert!(fs::metadata(&p).unwrap().len()<=1024);
        assert!(Audit::open(&p,1024).is_err());
    }
}


#[cfg(all(unix,feature="server-pq"))]
#[path="election_transport.rs"]
mod election_transport;
#[cfg(all(unix,feature="server-pq"))]
pub use election_transport::{ElectionPeerMap,ElectionNetwork,ElectionControl,CampaignReport,ReplicationReport,ConditionalWrite,NativeApplyStatus,HeartbeatHint,HeartbeatReport,ELECTION_ALPN,REPLICATED_LOG_ALPN};
#[cfg(all(unix,feature="server-pq"))]
#[path="election_auto.rs"]
mod election_auto;
#[cfg(all(unix,feature="server-pq"))]
pub use election_auto::{AutoElection,AutoConfig,AutoStatus};

#[cfg(all(unix,feature="server-pq"))]
#[path="quorum_raw.rs"] mod quorum_raw;
#[cfg(all(unix,feature="server-pq"))]
pub use quorum_raw::{QuorumRawClient,QuorumStatus,QuorumRead,QUORUM_RAW_ALPN,cluster_identity};
