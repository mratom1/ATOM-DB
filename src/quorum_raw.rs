//! Separately opted-in authenticated client listener for native quorum raw
//! operations. Reads are explicitly local committed state, not linearizable.
//! Conditional writes retain the exact predecessor and scoped idempotency
//! nonce in the authenticated log; clients never automatically retry/rebase.
use super::*;
use crate::{consensus_election::{LogPosition,NodeId,MAX_LOG_PAYLOAD},replicated_apply::{encode_request,REQUEST_OVERHEAD},pq_identity::OwnerSigningKey};
use blake2::{Blake2b512,Digest};
pub const QUORUM_RAW_ALPN:&[u8]=b"atomdb-quorum-raw-v1";
const STATUS:u8=32;
const READ_LOCAL:u8=33;
const WRITE:u8=34;
const RESOLVE:u8=35;
const STATUS_LEN:usize=8+16+16+1+80+8;
const REQUEST_HEADER:usize=1+80+16;
fn bad(s:&'static str)->Error{Error::Invalid(s)}
pub fn cluster_identity(membership:[u8;64])->[u8;16]{
    let mut h=Blake2b512::new();h.update(b"ATOMDB-QUORUM-RAW-CLIENT-IDENTITY-V1\0");h.update(membership);
    h.finalize()[..16].try_into().unwrap()
}
fn scope(identity:[u8;16],name:&str,public_key:&[u8])->[u8;32]{
    let mut h=Blake2b512::new();h.update(b"ATOMDB-QUORUM-RAW-PRINCIPAL-V1\0");h.update(identity);h.update([name.len()as u8]);h.update(name.as_bytes());h.update(public_key);
    h.finalize()[..32].try_into().unwrap()
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct QuorumStatus{pub term:u64,pub node:NodeId,pub known_leader:Option<NodeId>,pub ready:bool,pub native_healthy:bool,pub committed:LogPosition,pub native_applied_index:u64}
#[derive(Debug,Eq,PartialEq)]
pub struct QuorumRead{pub position:LogPosition,pub value:Option<Vec<u8>>}
impl Server{
    /// Explicit separate port, strict-PQ certificate policy, exact node
    /// leaf binding and cluster-pinned AUTH3 credentials mandatory.
    pub fn bind_quorum_raw(addr:SocketAddr,auto:Arc<AutoElection>,users:Users,cert:impl AsRef<Path>,tls_key:impl AsRef<Path>,
        audit_path:impl AsRef<Path>,options:Options)->Result<Self>{
        if !options.require_owner_keys||users.db_identity!=Some(auto.client_identity())||
            users.users.values().any(|u|!u.tables.is_empty())||
            options.max_value_bytes+9<REQUEST_HEADER+MAX_LOG_PAYLOAD-REQUEST_OVERHEAD{
            return Err(bad("quorum raw requires cluster AUTH3, raw roles and full batch frame budget"));
        }
        let (_,native,_)=auto.client_status()?;
        if !native.enabled||!native.healthy{return Err(bad("quorum client listener requires verified native raw application"));}
        let tls=tls_config_for(cert.as_ref(),tls_key.as_ref(),QUORUM_RAW_ALPN,true,Some(auto.local_leaf_pin()?))?;
        Self::bind_backend(addr,Backend::QuorumRaw(auto),QUORUM_RAW_ALPN,users,tls,audit_path.as_ref(),options,None)
    }
}
impl State{
    pub(super) fn quorum_command(&self,auto:&AutoElection,principal:&Principal,peer:IpAddr,name:&str,b:&[u8],
        stream:&mut StreamOwned<ServerConnection,DeadlineSocket>)->Result<()>{
        let op=match b[0]{STATUS=>"quorum_status",READ_LOCAL=>"quorum_read_local",WRITE=>"quorum_write",RESOLVE=>"quorum_resolve",_=>"quorum_invalid"};
        if matches!(b[0],WRITE|RESOLVE)&&!matches!(principal.role,Role::Writer|Role::Admin){
            self.audit.log(peer,name,op,"denied")?;stream.sock.reset();reply(stream,DENIED,&[])?;return Ok(());
        }
        let result=(||->Result<(u8,Zeroizing<Vec<u8>>)>{
            let mut out=Zeroizing::new(Vec::new());
            match b[0]{
                STATUS if b.len()==1=>{
                    let (state,native,observed)=auto.client_status()?;
                    let consistent=state.term==observed.term;
                    out.extend_from_slice(&state.term.to_be_bytes());out.extend_from_slice(&state.checkpoint.node);
                    out.extend_from_slice(&if consistent{observed.leader.unwrap_or([0;16])}else{[0;16]});
                    out.push((consistent&&observed.ready&&native.healthy&&native.last_verified_applied_index==native.committed_index)as u8|((native.healthy as u8)<<1));
                    out.extend_from_slice(&state.committed.bytes());out.extend_from_slice(&native.last_verified_applied_index.to_be_bytes());
                }
                READ_LOCAL if b.len()==9=>{
                    let key=u64::from_be_bytes(b[1..].try_into().unwrap());if key==0{return Err(bad("reserved key"));}
                    let (value,pos)=auto.client_get(key)?;
                    out.extend_from_slice(&pos.bytes());out.push(value.is_some()as u8);
                    if let Some(value)=value{if value.len()>self.options.max_value_bytes{return Err(bad("read exceeds value budget"));}out.extend_from_slice(&value);}
                }
                WRITE|RESOLVE if b.len()>=REQUEST_HEADER+12&&b.len()<=REQUEST_HEADER+MAX_LOG_PAYLOAD-REQUEST_OVERHEAD=>{
                    let expected=LogPosition::parse(&b[1..81])?;
                    let nonce=b[81..97].try_into().unwrap();
                    let payload=encode_request(scope(auto.client_identity(),name,principal.signing_key.as_deref().ok_or(bad("missing verified principal key"))?),nonce,&b[97..])?;
                    if b[0]==WRITE{self.audit.log(peer,name,op,"intent")?;}
                    // Exact outcome only. All post-request errors are ambiguous
                    // to the caller; no alternative operation is proposed.
                    let result=auto.conditional_write(expected,&payload,b[0]==RESOLVE);
                    match result?{
                        ConditionalWrite::CommittedApplied(p)=>{out.push(1);out.extend_from_slice(&p.bytes());}
                        ConditionalWrite::CommittedPendingApply(p)=>{out.push(2);out.extend_from_slice(&p.bytes());}
                        ConditionalWrite::Conflict=>out.push(3),
                        ConditionalWrite::Pending=>out.push(4),
                        ConditionalWrite::NotReady=>out.push(5),
                    }
                }
                _=>return Err(bad("quorum raw command shape")),
            }
            Ok((OK,out))
        })();
        let (status,data)=match result{Ok(r)=>r,Err(Error::Invalid(_)) if !matches!(b[0],WRITE|RESOLVE)=>(INVALID,Zeroizing::new(vec![])),Err(_)=>(SERVER_ERROR,Zeroizing::new(vec![]))};
        self.audit.log(peer,name,op,if status==OK{"ok"}else{"error"})?;
        stream.sock.reset();reply(stream,status,&data)
    }
}
/// No automatic redirect, retry or rebase. A failed request is ambiguous;
/// persist the original predecessor, nonce and batch and resolve them on an
/// independently pinned current node. Only exact verified local application
/// is returned as CommittedApplied.
pub struct QuorumRawClient{client:Client}
impl QuorumRawClient{
    #[allow(clippy::too_many_arguments)]
    pub fn connect(addr:SocketAddr,hostname:&str,ca:impl AsRef<Path>,leaf_pin:[u8;64],identity:[u8;16],name:&str,password:&[u8],key:&OwnerSigningKey,timeout:Duration)->Result<Self>{
        if leaf_pin==[0;64]||identity==[0;16]{return Err(bad("independent quorum endpoint and cluster pins required"));}
        let mut client=Client::connect_for(addr,hostname,ca.as_ref(),timeout,QUORUM_RAW_ALPN,true)?;
        if client.verified_peer_leaf_blake2b512()?!=leaf_pin{client.close_before_authentication();return Err(bad("quorum TLS leaf pin mismatch"));}
        let r=client.authenticate_with_key(name,password,identity,key)?;
        if r.status!=OK||!r.data.is_empty(){return Err(bad("required quorum AUTH3 authentication failed"));}
        Ok(Self{client})
    }
    pub fn status(&mut self)->Result<QuorumStatus>{
        let r=self.client.request_bounded(&[STATUS],STATUS_LEN+1)?;
        let b=&r.data;if r.status!=OK||b.len()!=STATUS_LEN||b[40]>3{return Err(bad("invalid quorum status reply"));}
        let leader:[u8;16]=b[24..40].try_into().unwrap();
        Ok(QuorumStatus{term:u64::from_be_bytes(b[..8].try_into().unwrap()),node:b[8..24].try_into().unwrap(),known_leader:(leader!=[0;16]).then_some(leader),
            ready:b[40]&1!=0,native_healthy:b[40]&2!=0,committed:LogPosition::parse(&b[41..121])?,native_applied_index:u64::from_be_bytes(b[121..129].try_into().unwrap())})
    }
    pub fn get_local(&mut self,key:u64)->Result<QuorumRead>{
        if key==0{return Err(bad("reserved key"));}
        let mut b=vec![READ_LOCAL];b.extend_from_slice(&key.to_be_bytes());
        let r=self.client.request_bounded(&b,MAX_LOG_PAYLOAD+82)?;
        if r.status!=OK||r.data.len()<81||r.data[80]>1||r.data[80]==0&&r.data.len()!=81{return Err(bad("local quorum read unavailable or malformed"));}
        Ok(QuorumRead{position:LogPosition::parse(&r.data[..80])?,value:if r.data[80]==1{Some(r.data[81..].to_vec())}else{None}})
    }
    pub fn write(&mut self,expected:LogPosition,nonce:[u8;16],batch:&[u8])->Result<ConditionalWrite>{self.conditional(WRITE,expected,nonce,batch)}
    pub fn resolve(&mut self,expected:LogPosition,nonce:[u8;16],batch:&[u8])->Result<ConditionalWrite>{self.conditional(RESOLVE,expected,nonce,batch)}
    fn conditional(&mut self,cmd:u8,expected:LogPosition,nonce:[u8;16],batch:&[u8])->Result<ConditionalWrite>{
        expected.validate()?;encode_request([1;32],nonce,batch)?;
        let mut b=Zeroizing::new(vec![cmd]);b.extend_from_slice(&expected.bytes());b.extend_from_slice(&nonce);b.extend_from_slice(batch);
        let r=self.client.request_bounded(&b,82)?;
        if r.status!=OK{return Err(bad("quorum write denied or outcome uncertain; resolve original token"));}
        match r.data.as_slice(){
            [1|2,rest @ ..] if rest.len()==80=>{
                let pos=LogPosition::parse(rest)?;
                if expected.index.checked_add(1)!=Some(pos.index){return Err(bad("quorum response successor mismatch"));}
                Ok(if r.data[0]==1{ConditionalWrite::CommittedApplied(pos)}else{ConditionalWrite::CommittedPendingApply(pos)})
            }
            [3]=>Ok(ConditionalWrite::Conflict),[4]=>Ok(ConditionalWrite::Pending),[5]=>Ok(ConditionalWrite::NotReady),
            _=>Err(bad("malformed quorum write response; resolve original token")),
        }
    }
    pub fn quit(&mut self)->Result<()>{let r=self.client.quit()?;if r.status==OK&&r.data.is_empty(){Ok(())}else{Err(bad("quorum quit denied"))}}
}
