//! Explicit range partitioning over independent native ATOM DB raw servers.
//! The immutable routing map is operator-supplied, not a consensus service.
//! Only point requests are supported. No replication, automatic failover,
//! multi-node transactions, or cluster-wide snapshot are implied.

use std::{collections::BTreeSet,fmt,net::SocketAddr,path::PathBuf};

pub const MAX_SHARDS:usize=1024;
pub const MAX_SCOPE_KEYS:usize=100_000;
pub type ShardId=[u8;16];
pub type Result<T>=std::result::Result<T,DistributedError>;

/// Errors carry only trusted shard IDs and categories, not passwords, paths,
/// server-supplied error text or values. A failed read is not "not found".
#[derive(Debug,Clone,PartialEq,Eq)]
pub enum DistributedError{
    InvalidMap(&'static str),
    InvalidRequest(&'static str),
    UnsupportedReplication,
    CrossShardTransactionUnsupported,
    ConnectionUnverified{shard:ShardId},
    CertificatePinMismatch{shard:ShardId},
    AuthenticationUnverified{shard:ShardId},
    TopologyBindingMismatch{shard:ShardId},
    Rejected{shard:ShardId,status:u8},
    ReadFailed{shard:ShardId},
    /// A mutating request might have committed before transport/protocol or
    /// storage failure. The router never retries it, elsewhere or locally.
    MutationOutcomeUnknown{shard:ShardId},
}
fn shard_name(id:&ShardId)->String{id.iter().map(|v|format!("{v:02x}")).collect()}
impl fmt::Display for DistributedError{
    fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{
        match self{
            Self::InvalidMap(c)=>write!(f,"invalid shard map: {c}"),
            Self::InvalidRequest(c)=>write!(f,"invalid routed request: {c}"),
            Self::UnsupportedReplication=>write!(f,"replication factor other than 1 is not implemented"),
            Self::CrossShardTransactionUnsupported=>write!(f,"cross-shard transactions are not implemented"),
            Self::ConnectionUnverified{shard}=>write!(f,"cannot reach or verify shard {}",shard_name(shard)),
            Self::CertificatePinMismatch{shard}=>write!(f,"verified TLS leaf certificate does not match independent pin for shard {}",shard_name(shard)),
            Self::AuthenticationUnverified{shard}=>write!(f,"cannot establish pinned database identity and account proof for shard {}",shard_name(shard)),
            Self::TopologyBindingMismatch{shard}=>write!(f,"authenticated shard {} does not report the exact expected topology binding",shard_name(shard)),
            Self::Rejected{shard,status}=>write!(f,"shard {} rejected request, status {status}",shard_name(shard)),
            Self::ReadFailed{shard}=>write!(f,"read failed on shard {}",shard_name(shard)),
            Self::MutationOutcomeUnknown{shard}=>write!(f,"mutation outcome unknown on shard {}; do not retry blindly",shard_name(shard)),
        }
    }
}
impl std::error::Error for DistributedError{}

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct ShardSpec{
    pub first:u64,
    pub last:u64,
    /// The independently pinned identity from the target encrypted database,
    /// not a user-created route label.
    pub database_id:ShardId,
    pub address:SocketAddr,
    pub tls_hostname:String,
    pub trusted_ca:PathBuf,
    /// BLAKE2b-512 of the exact, independently pinned server leaf X.509
    /// DER. Must be distinct across shards and checked before sending AUTH.
    pub leaf_der_blake2b512:[u8;64],
}

/// Validated immutable full-domain route map. Every unsigned 64-bit key has
/// exactly one partition. No default node, overlapping range or silent gap.
#[derive(Debug,Clone)]
pub struct ShardMap{shards:Vec<ShardSpec>}
impl ShardMap{
    /// Replication factor must be 1. Other factors fail explicitly rather than
    /// suggesting a degree of redundancy this implementation does not have.
    pub fn new(mut shards:Vec<ShardSpec>,replication_factor:u8)->Result<Self>{
        if replication_factor!=1{return Err(DistributedError::UnsupportedReplication);}
        if shards.is_empty()||shards.len()>MAX_SHARDS{
            return Err(DistributedError::InvalidMap("partition count outside bounds"));
        }
        shards.sort_unstable_by_key(|s|s.first);
        let mut identities=BTreeSet::new();
        let mut addresses=BTreeSet::new();
        let mut leaf_pins=BTreeSet::new();
        let mut expected=Some(0u64);
        for s in &shards{
            if expected!=Some(s.first)||s.last<s.first{
                return Err(DistributedError::InvalidMap("ranges must cover u64 domain exactly without overlaps or gaps"));
            }
            expected=s.last.checked_add(1);
            if s.database_id==[0;16]||!identities.insert(s.database_id){
                return Err(DistributedError::InvalidMap("zero or duplicate database identity"));
            }
            if s.leaf_der_blake2b512==[0;64]||!leaf_pins.insert(s.leaf_der_blake2b512){
                return Err(DistributedError::InvalidMap("zero or duplicate server leaf certificate pin"));
            }
            let ip=s.address.ip().to_canonical();
            if s.address.port()==0||ip.is_unspecified()||ip.is_multicast()||
                ip==std::net::IpAddr::V4(std::net::Ipv4Addr::BROADCAST)||
                !addresses.insert((ip,s.address.port())){
                return Err(DistributedError::InvalidMap("invalid or duplicate server endpoint"));
            }
            if s.tls_hostname.is_empty()||s.tls_hostname.len()>253||
                rustls::pki_types::ServerName::try_from(s.tls_hostname.as_str()).is_err(){
                return Err(DistributedError::InvalidMap("invalid TLS hostname"));
            }
            let path=s.trusted_ca.as_os_str();
            if path.is_empty()||path.len()>32_768||path.as_encoded_bytes().contains(&0){
                return Err(DistributedError::InvalidMap("invalid trusted CA path"));
            }
        }
        if expected.is_some(){return Err(DistributedError::InvalidMap("missing final u64 range"));}
        Ok(Self{shards})
    }
    pub fn shards(&self)->&[ShardSpec]{&self.shards}
    fn index(&self,key:u64)->usize{
        // Construction proves one first=0, sorted complete disjoint ranges.
        self.shards.partition_point(|s|s.first<=key)-1
    }
    pub fn route(&self,key:u64)->&ShardSpec{&self.shards[self.index(key)]}
    /// Routing introspection only. No data read or fanout, snapshot or range
    /// scan is implied; raw TLS protocol currently exposes point operations.
    pub fn intersecting(&self,first:u64,last:u64)->Result<&[ShardSpec]>{
        if first>last{return Err(DistributedError::InvalidRequest("inverted range"));}
        Ok(&self.shards[self.index(first)..=self.index(last)])
    }
    /// Preflight a transaction key scope. Does NOT execute a transaction:
    /// the raw remote protocol only supports individual atomic point writes.
    /// Reject a cross-shard scope before any network access or mutation.
    pub fn single_partition_scope(&self,keys:&[u64])->Result<&ShardSpec>{
        if keys.is_empty()||keys.len()>MAX_SCOPE_KEYS{
            return Err(DistributedError::InvalidRequest("scope key count outside bounds"));
        }
        let first=self.index(keys[0]);
        if keys.iter().any(|k|self.index(*k)!=first){
            return Err(DistributedError::CrossShardTransactionUnsupported);
        }
        Ok(&self.shards[first])
    }
}

// Only server-pq supports real authentication bound to the encrypted DB's
// independently trusted identity. Never expose a password-only router or
// silently weaken the strict TLS certificate/handshake policy.
#[cfg(feature="server-pq")]
mod pinned{
    use super::*;
    use crate::{pq_identity::OwnerSigningKey,server::{self,Client,Reply}};
    use std::{collections::{BTreeMap,VecDeque},time::Duration};
    use zeroize::{Zeroize,Zeroizing};

    pub const MAX_CACHED_CONNECTIONS:usize=64;
    /// Successful authenticated liveness GET. Value bytes are discarded;
    /// absence is success, distinct from node/transport/auth failure.
    #[derive(Debug,Clone,Copy,PartialEq,Eq)]
    pub enum Health{BoundaryPresent,BoundaryAbsent}
    const MAX_VALUE_BYTES:usize=16*1024*1024;

    /// One local caller credential per shard; role enforcement stays in native
    /// AUTH3 server. The signing private key never crosses the network.
    /// Owned password storage is zeroized on drop.
    pub struct ShardCredentials{
        id:ShardId,username:String,password:Zeroizing<Vec<u8>>,signing_key:OwnerSigningKey,
    }
    impl ShardCredentials{
        pub fn new(id:ShardId,username:impl Into<String>,password:Vec<u8>,signing_key:OwnerSigningKey)->Result<Self>{
            let username=username.into();
            let password=Zeroizing::new(password);
            if id==[0;16]||username.len()>64||
                !username.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)||
                !username.bytes().all(|c|c.is_ascii_alphanumeric()||matches!(c,b'_'|b'-'|b'.'))||
                !(12..=1024).contains(&password.len()){
                return Err(DistributedError::InvalidRequest("invalid per-shard credential input"));
            }
            Ok(Self{id,username,password,signing_key})
        }
        pub fn database_id(&self)->ShardId{self.id}
    }

    /// Sequential, bounded, lazy TLS connection cache for a fixed topology.
    /// Connections are authenticated with the pinned database ID on creation.
    /// There is no automatic request retry/failover or hidden reconnection
    /// during an operation. Independent routers can operate concurrently.
    pub struct Router{
        map:ShardMap,credentials:BTreeMap<ShardId,ShardCredentials>,
        clients:BTreeMap<ShardId,Client>,lru:VecDeque<ShardId>,
        capacity:usize,timeout:Duration,expected_topology:Option<crate::topology::VerifiedTopology>,
    }
    enum Op<'a>{Get,Put(&'a[u8]),Delete}
    impl Op<'_>{
        fn mutating(&self)->bool{!matches!(self,Self::Get)}
        fn valid_success(&self,r:&Reply)->bool{
            match self{
                Self::Get=>r.status==server::OK||r.status==server::NOT_FOUND&&r.data.is_empty(),
                Self::Put(_)=>r.status==server::OK&&r.data.is_empty(),
                Self::Delete=>matches!(r.status,server::OK|server::NOT_FOUND)&&r.data.is_empty(),
            }
        }
    }
    impl Router{
        /// Credentials must exactly match the set of independently pinned
        /// database IDs. No missing node is treated as a fallback/replica.
        pub fn new(map:ShardMap,credentials:Vec<ShardCredentials>,capacity:usize,timeout:Duration)->Result<Self>{
            if capacity==0||capacity>MAX_CACHED_CONNECTIONS||
                timeout<Duration::from_millis(100)||timeout>Duration::from_secs(60)||
                credentials.len()!=map.shards.len(){
                return Err(DistributedError::InvalidRequest("cache, timeout or credential count outside bounds"));
            }
            let ids:BTreeSet<_>=map.shards.iter().map(|s|s.database_id).collect();
            let mut stored=BTreeMap::new();
            for cred in credentials{
                if !ids.contains(&cred.id)||stored.insert(cred.id,cred).is_some(){
                    return Err(DistributedError::InvalidRequest("unknown or duplicate shard credential"));
                }
            }
            // Configuration is complete but no socket is opened until routed.
            Ok(Self{map,credentials:stored,clients:BTreeMap::new(),lru:VecDeque::new(),capacity,timeout,expected_topology:None})
        }
        /// Verify exact route-map agreement with an independently pinned
        /// authenticated static ownership topology before any authentication.
        pub fn new_with_topology(map:ShardMap,topology:&crate::topology::VerifiedTopology,
            credentials:Vec<ShardCredentials>,capacity:usize,timeout:Duration)->Result<Self>{
            topology.validate_route_map(&map).map_err(|_|DistributedError::InvalidMap("router differs from verified signed topology"))?;
            let mut router=Self::new(map,credentials,capacity,timeout)?;
            router.expected_topology=Some(topology.clone());
            Ok(router)
        }
        pub fn map(&self)->&ShardMap{&self.map}
        pub fn cached_connections(&self)->usize{self.clients.len()}
        fn evict(&mut self,id:ShardId){
            self.clients.remove(&id);
            self.lru.retain(|i|*i!=id);
        }
        /// Explicitly drop a cached connection; the next separate operation
        /// creates a fresh authenticated connection. No failed request resends.
        pub fn disconnect(&mut self,id:ShardId)->Result<()>{
            if !self.credentials.contains_key(&id){return Err(DistributedError::InvalidRequest("unknown shard identity"));}
            self.evict(id);Ok(())
        }
        fn connection(&mut self,index:usize)->Result<ShardId>{
            let spec=&self.map.shards[index];
            let id=spec.database_id;
            if !self.clients.contains_key(&id){
                // Drop the oldest socket *before* opening a new one so the
                // hard connection budget also holds during handshake.
                if self.clients.len()==self.capacity{
                    let oldest=self.lru.pop_front().ok_or(DistributedError::InvalidRequest("cache state invariant"))?;
                    self.clients.remove(&oldest);
                }
                let cred=self.credentials.get(&id).ok_or(DistributedError::InvalidRequest("credential state invariant"))?;
                let mut client=Client::connect_with_pq_cert(spec.address,&spec.tls_hostname,&spec.trusted_ca,self.timeout)
                    .map_err(|_|DistributedError::ConnectionUnverified{shard:id})?;
                // CA/hostname alone could authenticate a different endpoint
                // reusing a trust root/name. Verify the independent exact leaf
                // pin before *any* application login/password is transmitted.
                if client.verified_peer_leaf_blake2b512().ok()!=Some(spec.leaf_der_blake2b512){
                    client.close_before_authentication();
                    return Err(DistributedError::CertificatePinMismatch{shard:id});
                }
                let reply=client.authenticate_with_key(&cred.username,&cred.password,id,&cred.signing_key)
                    .map_err(|_|DistributedError::AuthenticationUnverified{shard:id})?;
                if reply.status!=server::OK||!reply.data.is_empty(){
                    return Err(DistributedError::AuthenticationUnverified{shard:id});
                }
                if let Some(topology)=&self.expected_topology{
                    let expected=topology.binding_bytes(id).map_err(|_|DistributedError::TopologyBindingMismatch{shard:id})?;
                    let binding=client.topology_binding().map_err(|_|DistributedError::TopologyBindingMismatch{shard:id})?;
                    if binding.status!=server::OK||binding.data!=expected{return Err(DistributedError::TopologyBindingMismatch{shard:id});}
                }
                self.clients.insert(id,client);
            }
            self.lru.retain(|i|*i!=id);
            self.lru.push_back(id);
            Ok(id)
        }
        fn request(&mut self,key:u64,op:Op<'_>)->Result<Reply>{
            if matches!(&op,Op::Put(value) if value.len()>MAX_VALUE_BYTES){
                return Err(DistributedError::InvalidRequest("value exceeds 16 MiB"));
            }
            let index=self.map.index(key);
            let id=self.connection(index)?;
            let client=self.clients.get_mut(&id).ok_or(DistributedError::InvalidRequest("client state invariant"))?;
            let result=match op{
                Op::Get=>client.get(key),
                Op::Put(value)=>client.put(key,value),
                Op::Delete=>client.delete(key),
            };
            let mutating=op.mutating();
            let failed=||if mutating{DistributedError::MutationOutcomeUnknown{shard:id}}else{DistributedError::ReadFailed{shard:id}};
            let reply=match result{
                Ok(reply)=>reply,
                Err(_)=>{self.evict(id);return Err(failed());}
            };
            if op.valid_success(&reply){return Ok(reply);}
            if reply.data.is_empty()&&matches!(reply.status,server::DENIED|server::INVALID|server::AUTH_REQUIRED|server::RATE_LIMITED|server::BUSY){
                // ACL/validation errors do not mutate. A changed auth epoch or
                // resource rejection may close the session; discard it.
                if matches!(reply.status,server::AUTH_REQUIRED|server::RATE_LIMITED|server::BUSY){self.evict(id);}
                return Err(DistributedError::Rejected{shard:id,status:reply.status});
            }
            // Includes SERVER_ERROR and malformed/unexpected responses.
            // A failed durable publication may have committed before the
            // failure was reported; never represent as safely rolled back.
            self.evict(id);
            Err(failed())
        }
        pub fn get(&mut self,key:u64)->Result<Option<Vec<u8>>>{
            let reply=self.request(key,Op::Get)?;
            if reply.status==server::NOT_FOUND{Ok(None)}else{Ok(Some(reply.data))}
        }
        pub fn put(&mut self,key:u64,value:&[u8])->Result<()>{
            self.request(key,Op::Put(value))?;Ok(())
        }
        pub fn delete(&mut self,key:u64)->Result<bool>{
            Ok(self.request(key,Op::Delete)?.status==server::OK)
        }
        /// Probe one independently selected shard using READ-ONLY GET of its
        /// assigned lower boundary, never an expensive integrity CHECK. Bounded
        /// by ordinary remote GET limits; discard bytes and return presence vs
        /// absent. A failure remains the exact routed error; no automatic probe
        /// retry, reconnection or fallback within the operation.
        pub fn probe(&mut self,id:ShardId)->Result<Health>{
            let first=self.map.shards.iter().find(|s|s.database_id==id)
                .ok_or(DistributedError::InvalidRequest("unknown shard identity"))?.first;
            let mut reply=self.request(first,Op::Get)?;
            reply.data.zeroize();
            Ok(if reply.status==server::NOT_FOUND{Health::BoundaryAbsent}else{Health::BoundaryPresent})
        }
    }
}

#[cfg(feature="server-pq")]
pub use pinned::{Router,ShardCredentials,Health,MAX_CACHED_CONNECTIONS};
