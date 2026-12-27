//! Opt-in post-quantum detached signatures for immutable, owner-authorized
//! exports. A signature proves authenticity against an independently trusted
//! public key; it does NOT encrypt data or grant access to a live database.
use crate::{Error,Result};
use aws_lc_rs::{digest,signature::{KeyPair,PqdsaKeyPair,UnparsedPublicKey,ML_DSA_65,ML_DSA_65_SIGNING}};
use std::io::Read;
use zeroize::Zeroizing;

const DOMAIN:&[u8]=b"ATOMDB-SNAPSHOT-SIGNATURE-V1\0";
const MAGIC:&[u8;8]=b"ATOMSIG1";
pub const PUBLIC_KEY_BYTES:usize=1952;
pub const SIGNATURE_BYTES:usize=3309;
pub const MANIFEST_BYTES:usize=8+32+8+8+64+SIGNATURE_BYTES;

/// Keep private material on a trusted owner device. Never upload it to a DB
/// server. Import only from a protected external PKCS#8 key store.
pub struct OwnerSigningKey(PqdsaKeyPair);
impl OwnerSigningKey{
    pub fn generate()->Result<Self>{
        PqdsaKeyPair::generate(&ML_DSA_65_SIGNING).map(Self).map_err(|_|Error::Invalid("ML-DSA key generation failed"))
    }
    pub fn from_pkcs8(der:&[u8])->Result<Self>{
        if der.len()>16384{return Err(Error::Invalid("owner key exceeds bound"));}
        PqdsaKeyPair::from_pkcs8(&ML_DSA_65_SIGNING,der).map(Self).map_err(|_|Error::Invalid("invalid ML-DSA-65 private key"))
    }
    pub fn public_key(&self)->Result<[u8;PUBLIC_KEY_BYTES]>{
        self.0.public_key().as_ref().try_into().map_err(|_|Error::Invalid("unexpected ML-DSA public key size"))
    }
    /// Prove possession of a replacement account key on its owner device.
    /// A signed request is not an authentication token or administrator grant.
    pub fn sign_account_key_request(&self,request:&[u8])->Result<[u8;SIGNATURE_BYTES]>{
        let key=self.public_key()?;
        let message=account_key_request_message(&key,request)?;
        let mut sig=[0;SIGNATURE_BYTES];
        let n=self.0.sign(&message,&mut sig).map_err(|_|Error::Invalid("account key proof signing failed"))?;
        if n!=SIGNATURE_BYTES{return Err(Error::Invalid("unexpected account key proof signature size"));}
        Ok(sig)
    }
    /// Sign a domain-separated, single-session login challenge. Caller must
    /// independently pin the expected database identity and TLS endpoint.
    pub fn sign_login_challenge(&self,database_id:[u8;16],nonce:[u8;32],binding:[u8;32],user:&str)->Result<[u8;SIGNATURE_BYTES]>{
        let msg=login_message(database_id,nonce,binding,user)?;
        let mut sig=[0;SIGNATURE_BYTES];
        let n=self.0.sign(&msg,&mut sig).map_err(|_|Error::Invalid("login signature failed"))?;
        if n!=SIGNATURE_BYTES{return Err(Error::Invalid("unexpected login signature size"));}
        Ok(sig)
    }
    /// Sign only an exact checkpoint selected by the independently trusted
    /// replication authority. This is a separate domain from login/topology
    /// and generic snapshot signatures; it neither grants database access
    /// nor independently certifies that the caller's checkpoint is correct.
    #[cfg(unix)]
    pub fn sign_replica_target(&self,policy:[u8;16],checkpoint:crate::pitr::PitrCheckpoint)->Result<[u8;REPLICA_TARGET_BYTES]>{
        let mut artifact=[0;REPLICA_TARGET_BYTES];
        let body=replica_target_body(policy,checkpoint)?;
        artifact[..REPLICA_TARGET_BODY_BYTES].copy_from_slice(&body);
        let n=self.0.sign(&replica_target_message(&body),&mut artifact[REPLICA_TARGET_BODY_BYTES..])
            .map_err(|_|Error::Invalid("replica checkpoint signing failed"))?;
        if n!=SIGNATURE_BYTES{return Err(Error::Invalid("unexpected replica checkpoint signature size"));}
        Ok(artifact)
    }
    /// Sign a canonical bounded topology body under a separate domain.
    pub(crate) fn sign_topology_body(&self,body:&[u8])->Result<[u8;SIGNATURE_BYTES]>{
        let msg=topology_message(body)?;
        let mut sig=[0;SIGNATURE_BYTES];
        let n=self.0.sign(&msg,&mut sig).map_err(|_|Error::Invalid("topology signing failed"))?;
        if n!=SIGNATURE_BYTES{return Err(Error::Invalid("unexpected topology signature size"));}
        Ok(sig)
    }
    #[cfg(unix)]
    pub(crate) fn sign_election_body(&self,kind:u8,body:&[u8])->Result<[u8;SIGNATURE_BYTES]>{
        let message=election_message(kind,body)?;
        let mut sig=[0;SIGNATURE_BYTES];
        let n=self.0.sign(&message,&mut sig).map_err(|_|Error::Invalid("election signing failed"))?;
        if n!=SIGNATURE_BYTES{return Err(Error::Invalid("unexpected election signature size"));}
        Ok(sig)
    }
    /// Sign bytes of an immutable, already consistent export. The caller is
    /// responsible for snapshot consistency and independently trusted database
    /// identifier and sequence. No database file is mutated.
    pub fn sign_snapshot(&self,reader:impl Read,database_id:[u8;32],sequence:u64)->Result<Vec<u8>>{
        let (len,hash)=content_hash(reader)?;
        let mut manifest=Vec::with_capacity(MANIFEST_BYTES);
        manifest.extend_from_slice(MAGIC);manifest.extend_from_slice(&database_id);
        manifest.extend_from_slice(&sequence.to_be_bytes());manifest.extend_from_slice(&len.to_be_bytes());
        manifest.extend_from_slice(&hash);
        let message=message(&manifest);
        let mut sig=[0;SIGNATURE_BYTES];
        let n=self.0.sign(&message,&mut sig).map_err(|_|Error::Invalid("snapshot signing failed"))?;
        if n!=SIGNATURE_BYTES{return Err(Error::Invalid("unexpected ML-DSA signature size"));}
        manifest.extend_from_slice(&sig);
        Ok(manifest)
    }
}
fn content_hash(mut reader:impl Read)->Result<(u64,[u8;64])>{
    let mut ctx=digest::Context::new(&digest::SHA512);
    let mut buf=Zeroizing::new(vec![0u8;64*1024]);
    let mut len=0u64;
    loop{
        let n=match reader.read(&mut buf){Ok(n)=>n,Err(e) if e.kind()==std::io::ErrorKind::Interrupted=>continue,Err(e)=>return Err(e.into())};
        if n==0{break;}
        len=len.checked_add(n as u64).ok_or(Error::Invalid("snapshot length overflow"))?;
        ctx.update(&buf[..n]);
    }
    let hash=ctx.finish();
    Ok((len,hash.as_ref().try_into().map_err(|_|Error::Invalid("unexpected hash length"))?))
}
fn message(header:&[u8])->Vec<u8>{
    let mut msg=Vec::with_capacity(DOMAIN.len()+header.len());msg.extend_from_slice(DOMAIN);msg.extend_from_slice(header);msg
}
/// Verify the detached signature using a pinned public key, expected database
/// identifier and independently recorded minimum sequence. Never trust a
/// public key or freshness assertion supplied by the same untrusted snapshot.
pub fn verify_snapshot(reader:impl Read,manifest:&[u8],trusted_public_key:&[u8],expected_database_id:[u8;32],minimum_sequence:u64)->Result<u64>{
    if manifest.len()!=MANIFEST_BYTES||trusted_public_key.len()!=PUBLIC_KEY_BYTES||&manifest[..8]!=MAGIC{return Err(Error::Invalid("invalid snapshot signature format"));}
    if manifest[8..40]!=expected_database_id{return Err(Error::Invalid("unexpected snapshot database identity"));}
    let seq=u64::from_be_bytes(manifest[40..48].try_into().unwrap());
    if seq<minimum_sequence{return Err(Error::Invalid("stale snapshot sequence"));}
    let prefix=MANIFEST_BYTES-SIGNATURE_BYTES;
    // Reject forged manifests before reading potentially huge snapshot data.
    UnparsedPublicKey::new(&ML_DSA_65,trusted_public_key).verify(&message(&manifest[..prefix]),&manifest[prefix..])
        .map_err(|_|Error::Invalid("snapshot signature not authenticated"))?;
    let (len,hash)=content_hash(reader)?;
    if len!=u64::from_be_bytes(manifest[48..56].try_into().unwrap()) || hash!=manifest[56..120]{return Err(Error::Corrupt("signed snapshot content mismatch"));}
    Ok(seq)
}

fn login_message(database_id:[u8;16],nonce:[u8;32],binding:[u8;32],user:&str)->Result<Vec<u8>>{
    if user.is_empty()||user.len()>64||!user.is_ascii(){return Err(Error::Invalid("login identity length"));}
    let mut msg=b"ATOMDB-MLDSA65-LOGIN-V1\0".to_vec();
    msg.extend_from_slice(&database_id);
    msg.extend_from_slice(&nonce);
    msg.extend_from_slice(&binding);
    msg.push(user.len() as u8);msg.extend_from_slice(user.as_bytes());
    Ok(msg)
}
pub fn verify_login_challenge(public_key:&[u8],database_id:[u8;16],nonce:[u8;32],binding:[u8;32],user:&str,signature:&[u8])->Result<()>{
    if public_key.len()!=PUBLIC_KEY_BYTES||signature.len()!=SIGNATURE_BYTES{return Err(Error::Invalid("invalid login key/signature length"));}
    UnparsedPublicKey::new(&ML_DSA_65,public_key).verify(&login_message(database_id,nonce,binding,user)?,signature).map_err(|_|Error::Invalid("login proof not authenticated"))
}

// The request contains operation, DB id, configuration hash, hash of new
// public key, a length-delimited account name, and a fresh 32-byte nonce.
pub(crate) const ACCOUNT_KEY_REQUEST_MAGIC:&[u8;8]=b"ATOMKEY1";
pub const ACCOUNT_KEY_REQUEST_MAX:usize=8+1+16+32+32+1+64+32;
fn account_key_request_message(public:&[u8],request:&[u8])->Result<Vec<u8>>{
    let offset=8+1+16+32+32;
    if public.len()!=PUBLIC_KEY_BYTES||request.len()>ACCOUNT_KEY_REQUEST_MAX||request.len()<=offset||
        &request[..8]!=ACCOUNT_KEY_REQUEST_MAGIC||!(1..=3).contains(&request[8])||
        request[9..25]==[0;16]||request[57..89]!=*digest::digest(&digest::SHA256,public).as_ref(){
        return Err(Error::Invalid("invalid account key request or unexpected public key"));
    }
    let n=request[offset] as usize;
    if n==0||n>64||request.len()!=offset+1+n+32{return Err(Error::Invalid("invalid account key request length"));}
    let name=&request[offset+1..offset+1+n];
    if !name[0].is_ascii_alphanumeric()||!name.iter().all(|c|c.is_ascii_alphanumeric()||matches!(c,b'_'|b'-'|b'.')){
        return Err(Error::Invalid("invalid account key request identity"));
    }
    let mut msg=b"ATOMDB-ACCOUNT-KEY-OWNERSHIP-V1\0".to_vec();
    msg.extend_from_slice(request);Ok(msg)
}
pub(crate) fn verify_account_key_request(public:&[u8],request:&[u8],proof:&[u8])->Result<()>{
    if proof.len()!=SIGNATURE_BYTES{return Err(Error::Invalid("invalid account key proof length"));}
    UnparsedPublicKey::new(&ML_DSA_65,public).verify(&account_key_request_message(public,request)?,proof)
        .map_err(|_|Error::Invalid("account key proof not authenticated"))
}

fn topology_message(body:&[u8])->Result<Vec<u8>>{
    if body.is_empty()||body.len()>256*1024{return Err(Error::Invalid("topology body length"));}
    let mut msg=b"ATOMDB-MLDSA65-STATIC-TOPOLOGY-V1\0".to_vec();
    msg.extend_from_slice(body);Ok(msg)
}
pub(crate) fn verify_topology_body(public:&[u8],body:&[u8],signature:&[u8])->Result<()>{
    if public.len()!=PUBLIC_KEY_BYTES||signature.len()!=SIGNATURE_BYTES{return Err(Error::Invalid("topology key/signature length"));}
    UnparsedPublicKey::new(&ML_DSA_65,public).verify(&topology_message(body)?,signature)
        .map_err(|_|Error::Invalid("topology signature not authenticated"))
}


#[cfg(unix)]
const REPLICA_TARGET_MAGIC:&[u8;8]=b"ATPRPIN1";
#[cfg(unix)]
const REPLICA_TARGET_BODY_BYTES:usize=8+16+crate::pitr::PITR_CHECKPOINT_BYTES;
#[cfg(unix)]
pub const REPLICA_TARGET_BYTES:usize=REPLICA_TARGET_BODY_BYTES+SIGNATURE_BYTES;
#[cfg(unix)]
fn replica_target_body(policy:[u8;16],checkpoint:crate::pitr::PitrCheckpoint)->Result<[u8;REPLICA_TARGET_BODY_BYTES]>{
    if policy==[0;16]{return Err(Error::Invalid("replica policy identity must be nonzero"));}
    let cp=checkpoint.to_bytes();crate::pitr::PitrCheckpoint::from_bytes(&cp)?;
    let mut body=[0;REPLICA_TARGET_BODY_BYTES];
    body[..8].copy_from_slice(REPLICA_TARGET_MAGIC);
    body[8..24].copy_from_slice(&policy);
    body[24..].copy_from_slice(&cp);
    Ok(body)
}
#[cfg(unix)]
fn replica_target_message(body:&[u8])->Vec<u8>{
    let mut msg=b"ATOMDB-MLDSA65-REPLICA-CHECKPOINT-V1\0".to_vec();
    msg.extend_from_slice(body);msg
}
/// Reject untrusted policy, wrong archive/DB, a checkpoint below the
/// independently retained minimum, equal-generation fork or bad signature.
/// Signature verification does not authenticate data until native import.
#[cfg(unix)]
pub fn verify_replica_target(artifact:&[u8],trusted_public_key:&[u8],policy:[u8;16],
    floor:crate::pitr::PitrCheckpoint)->Result<crate::pitr::PitrCheckpoint>{
    if artifact.len()!=REPLICA_TARGET_BYTES||trusted_public_key.len()!=PUBLIC_KEY_BYTES||
        &artifact[..8]!=REPLICA_TARGET_MAGIC||artifact[8..24]!=policy||policy==[0;16]{
        return Err(Error::Invalid("replica checkpoint policy or artifact format"));
    }
    crate::pitr::PitrCheckpoint::from_bytes(&floor.to_bytes())?;
    let body=&artifact[..REPLICA_TARGET_BODY_BYTES];
    let cp=crate::pitr::PitrCheckpoint::from_bytes(&body[24..])?;
    if cp.archive_identity!=floor.archive_identity||cp.database_identity!=floor.database_identity||
        cp.generation<floor.generation||(cp.generation==floor.generation&&cp!=floor){
        return Err(Error::Invalid("replica checkpoint identity, rollback or fork"));
    }
    UnparsedPublicKey::new(&ML_DSA_65,trusted_public_key)
        .verify(&replica_target_message(body),&artifact[REPLICA_TARGET_BODY_BYTES..])
        .map_err(|_|Error::Invalid("replica checkpoint authority signature not authenticated"))?;
    Ok(cp)
}

#[cfg(unix)]
fn election_message(kind:u8,body:&[u8])->Result<Vec<u8>>{
    let domain:&[u8]=match kind{
        1=>b"ATOMDB-MLDSA65-ELECTION-MEMBERSHIP-V1\0",
        2=>b"ATOMDB-MLDSA65-ELECTION-REQUEST-V1\0",
        3=>b"ATOMDB-MLDSA65-ELECTION-VOTE-V1\0",
        4=>b"ATOMDB-MLDSA65-REPLICATED-ENTRY-V1\0",
        5=>b"ATOMDB-MLDSA65-DURABLE-APPEND-ACK-V1\0",
        6=>b"ATOMDB-MLDSA65-DURABLE-COMMIT-RECEIPT-V1\0",
        7=>b"ATOMDB-MLDSA65-INHERITED-ADOPTION-RECEIPT-V1\0",
        8=>b"ATOMDB-MLDSA65-COVERED-COMMIT-RECEIPT-V1\0",
        9=>b"ATOMDB-MLDSA65-HEARTBEAT-V1\0",
        10=>b"ATOMDB-MLDSA65-HEARTBEAT-RECEIPT-V1\0",
        _=>return Err(Error::Invalid("unknown election signature domain")),
    };
    if body.is_empty()||body.len()>32768{return Err(Error::Invalid("election signature body bound"));}
    let mut msg=Vec::with_capacity(domain.len()+body.len());msg.extend_from_slice(domain);msg.extend_from_slice(body);Ok(msg)
}
#[cfg(unix)]
pub(crate) fn verify_election_body(kind:u8,key:&[u8],body:&[u8],sig:&[u8])->Result<()>{
    if key.len()!=PUBLIC_KEY_BYTES||sig.len()!=SIGNATURE_BYTES{return Err(Error::Invalid("election signature/key length"));}
    UnparsedPublicKey::new(&ML_DSA_65,key).verify(&election_message(kind,body)?,sig)
        .map_err(|_|Error::Invalid("election signature not authenticated"))
}
