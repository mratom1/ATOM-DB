//! Signed static raw partition ownership. This is not consensus, replication,
//! failover, distributed transactions, or a dynamic ownership election protocol.
//! Explicitly enroll a native encrypted raw DB to one independently trusted
//! complete topology; the Unix durable association denies ordinary modern open.
use crate::{Error,Result,pq_identity::{self,OwnerSigningKey,SIGNATURE_BYTES}};
use blake2::{Blake2b512,Digest};
use std::collections::BTreeSet;

const MAGIC:&[u8;8]=b"ATOTOP01";
const HEADER:usize=8+32+8+4;
const ENTRY:usize=8+8+16+64;
const BINDING_MAGIC:&[u8;8]=b"ATOSHD01";
const BINDING_BYTES:usize=8+32+8+64+ENTRY;
pub const MAX_PARTITIONS:usize=1024;
pub const MAX_TOPOLOGY_BYTES:usize=HEADER+ENTRY*MAX_PARTITIONS+SIGNATURE_BYTES;

#[derive(Clone,Debug,Eq,PartialEq)]
pub struct Partition{
    pub first:u64,
    pub last:u64,
    pub database_identity:[u8;16],
    pub leaf_der_blake2b512:[u8;64],
}
impl Partition{
    pub fn owns(&self,key:u64)->bool{self.first<=key&&key<=self.last}
}
#[derive(Clone,Debug,Eq,PartialEq)]
pub struct Topology{cluster:[u8;32],epoch:u64,partitions:Vec<Partition>}
impl Topology{
    /// Full immutable RF=1 unsigned domain. Canonical sort and strict identity
    /// and leaf uniqueness. Addresses/CA paths remain separately configured.
    pub fn new(cluster:[u8;32],epoch:u64,mut partitions:Vec<Partition>)->Result<Self>{
        if cluster==[0;32]||epoch==0||partitions.is_empty()||partitions.len()>MAX_PARTITIONS{
            return Err(Error::Invalid("topology cluster/epoch/partition count"));
        }
        partitions.sort_unstable_by_key(|p|p.first);
        let mut expected=Some(0u64);let mut ids=BTreeSet::new();let mut pins=BTreeSet::new();
        for p in &partitions{
            if expected!=Some(p.first)||p.last<p.first{
                return Err(Error::Invalid("topology must cover full u64 domain without overlap or gaps"));
            }
            if p.database_identity==[0;16]||!ids.insert(p.database_identity)||p.leaf_der_blake2b512==[0;64]||!pins.insert(p.leaf_der_blake2b512){
                return Err(Error::Invalid("topology duplicate or zero identity/certificate pin"));
            }
            expected=p.last.checked_add(1);
        }
        if expected.is_some(){return Err(Error::Invalid("topology missing final range"));}
        Ok(Self{cluster,epoch,partitions})
    }
    pub fn cluster(&self)->[u8;32]{self.cluster}
    pub fn epoch(&self)->u64{self.epoch}
    pub fn partitions(&self)->&[Partition]{&self.partitions}
    pub fn assignment(&self,id:[u8;16])->Result<&Partition>{
        self.partitions.iter().find(|p|p.database_identity==id).ok_or(Error::Invalid("local database absent from signed topology"))
    }
    fn body(&self)->Vec<u8>{
        let mut b=Vec::with_capacity(HEADER+self.partitions.len()*ENTRY);
        b.extend_from_slice(MAGIC);b.extend_from_slice(&self.cluster);b.extend_from_slice(&self.epoch.to_be_bytes());b.extend_from_slice(&(self.partitions.len()as u32).to_be_bytes());
        for p in &self.partitions{
            b.extend_from_slice(&p.first.to_be_bytes());b.extend_from_slice(&p.last.to_be_bytes());b.extend_from_slice(&p.database_identity);b.extend_from_slice(&p.leaf_der_blake2b512);
        }
        b
    }
    fn parse(b:&[u8])->Result<Self>{
        if b.len()<HEADER||&b[..8]!=MAGIC{return Err(Error::Invalid("topology header"));}
        let n=u32::from_be_bytes(b[48..52].try_into().unwrap())as usize;
        if n==0||n>MAX_PARTITIONS||b.len()!=HEADER+n*ENTRY{return Err(Error::Invalid("topology body length/count"));}
        let mut partitions=Vec::with_capacity(n);
        for e in b[HEADER..].chunks_exact(ENTRY){
            partitions.push(Partition{first:u64::from_be_bytes(e[..8].try_into().unwrap()),last:u64::from_be_bytes(e[8..16].try_into().unwrap()),database_identity:e[16..32].try_into().unwrap(),leaf_der_blake2b512:e[32..96].try_into().unwrap()});
        }
        let t=Self::new(b[8..40].try_into().unwrap(),u64::from_be_bytes(b[40..48].try_into().unwrap()),partitions)?;
        if t.body()!=b{return Err(Error::Invalid("noncanonical topology ordering"));}
        Ok(t)
    }
    pub fn sign(&self,signer:&OwnerSigningKey)->Result<Vec<u8>>{
        let mut b=self.body();let signature=signer.sign_topology_body(&b)?;b.extend_from_slice(&signature);Ok(b)
    }
    /// Digest of exact signed artifact, not an untrusted self-asserted value.
    pub fn artifact_digest(signed:&[u8])->[u8;64]{Blake2b512::digest(signed).into()}
}
/// Only construct via exact externally pinned signed topology verification.
#[derive(Clone,Debug)]
pub struct VerifiedTopology{topology:Topology,digest:[u8;64]}
impl VerifiedTopology{
    pub fn verify(signed:&[u8],trusted_public_key:&[u8],expected_cluster:[u8;32],expected_epoch:u64,expected_digest:[u8;64])->Result<Self>{
        if signed.len()<HEADER+ENTRY+SIGNATURE_BYTES||signed.len()>MAX_TOPOLOGY_BYTES||expected_digest==[0;64]{
            return Err(Error::Invalid("signed topology size or missing independent digest"));
        }
        let actual=Topology::artifact_digest(signed);
        if actual!=expected_digest{return Err(Error::Invalid("signed topology exact pin mismatch"));}
        let prefix=signed.len()-SIGNATURE_BYTES;let body=&signed[..prefix];
        let topology=Topology::parse(body)?;
        if topology.cluster!=expected_cluster||topology.epoch!=expected_epoch{return Err(Error::Invalid("signed topology cluster/epoch mismatch"));}
        pq_identity::verify_topology_body(trusted_public_key,body,&signed[prefix..])?;
        Ok(Self{topology,digest:actual})
    }
    pub fn topology(&self)->&Topology{&self.topology}
    pub fn digest(&self)->[u8;64]{self.digest}
    /// Exact authenticated binding expected from a server after AUTH3.
    /// A TLS-authenticated node's self-report is not remote attestation.
    pub(crate) fn binding_bytes(&self,id:[u8;16])->Result<Vec<u8>>{
        Ok(binding_bytes(self.topology.cluster,self.topology.epoch,self.digest,self.topology.assignment(id)?))
    }
    /// Ensure all client-side ranges/identities and leaf pins exactly match
    /// the independently verified assignment before creating any sockets.
    pub fn validate_route_map(&self,map:&crate::distributed::ShardMap)->Result<()>{
        if map.shards().len()!=self.topology.partitions.len(){return Err(Error::Invalid("router topology count mismatch"));}
        for (a,b) in self.topology.partitions.iter().zip(map.shards()){
            if a.first!=b.first||a.last!=b.last||a.database_identity!=b.database_id||a.leaf_der_blake2b512!=b.leaf_der_blake2b512{
                return Err(Error::Invalid("router map differs from authenticated topology"));
            }
        }
        Ok(())
    }
}

fn binding_bytes(cluster:[u8;32],epoch:u64,digest:[u8;64],partition:&Partition)->Vec<u8>{
    let mut b=Vec::with_capacity(BINDING_BYTES);
    b.extend_from_slice(BINDING_MAGIC);b.extend_from_slice(&cluster);b.extend_from_slice(&epoch.to_be_bytes());b.extend_from_slice(&digest);
    b.extend_from_slice(&partition.first.to_be_bytes());b.extend_from_slice(&partition.last.to_be_bytes());
    b.extend_from_slice(&partition.database_identity);b.extend_from_slice(&partition.leaf_der_blake2b512);b
}

/// Durable association and dedicated source opening; Unix only, requires
/// private files, exclusive normal native lock, directory fsync and exact
/// external signed manifest. There is no detach/reassign or automatic migration.
#[cfg(unix)]
mod ownership{
    use super::*;
    use crate::{Db,VERSION,encrypted_file::Backing};
    use std::{fs::{self,File,OpenOptions},io::{Read,Write},path::Path,os::unix::fs::{MetadataExt,PermissionsExt}};
    use zeroize::Zeroizing;
    const MARKER_BODY:usize=BINDING_BYTES;
    const MARKER_LEN:usize=32+24+MARKER_BODY+16;
    #[derive(Clone,Debug,Eq,PartialEq)]
    pub struct Ownership{pub cluster:[u8;32],pub epoch:u64,pub digest:[u8;64],pub partition:Partition}
    impl Ownership{
        fn body(&self)->Vec<u8>{
            binding_bytes(self.cluster,self.epoch,self.digest,&self.partition)
        }
    }
    fn private_source(db:&Db)->Result<()>{
        let m=db.file.raw().metadata()?;
        if !m.is_file()||m.nlink()!=1||m.permissions().mode()&0o077!=0{return Err(Error::Invalid("partition source must be private single-link regular file"));}
        Ok(())
    }
    fn ownership(db:&mut Db,topology:&VerifiedTopology)->Result<Ownership>{
        private_source(db)?;
        let identity=db.capture_rollback_anchor()?.identity();
        let partition=topology.topology.assignment(identity)?.clone();
        let denied=|_:u64,_:&[u8]|Err(Error::Invalid("partition source contains key outside owned range"));
        if partition.first>0{db.scan(0,partition.first-1,denied)?;}
        if partition.last<u64::MAX{db.scan(partition.last+1,u64::MAX,denied)?;}
        Ok(Ownership{cluster:topology.topology.cluster,epoch:topology.topology.epoch,digest:topology.digest,partition})
    }
    fn read_marker(storage:&Backing,path:&Path,expected:&Ownership)->Result<()>{
        let m=fs::symlink_metadata(path)?;
        if !m.is_file()||m.file_type().is_symlink()||m.nlink()!=1||m.permissions().mode()&0o077!=0{return Err(Error::Invalid("partition marker must be private single-link regular file"));}
        let mut f=OpenOptions::new().read(true).open(path)?;let opened=f.metadata()?;
        if (m.dev(),m.ino())!=(opened.dev(),opened.ino())||opened.nlink()!=1||opened.permissions().mode()&0o077!=0||opened.len()!=MARKER_LEN as u64{
            return Err(Error::Corrupt("partition marker changed or invalid length"));
        }
        let mut bytes=Zeroizing::new(vec![0u8;MARKER_LEN]);f.read_exact(&mut bytes)?;
        if f.read(&mut [0u8;1])?!=0{return Err(Error::Corrupt("partition marker trailing data"));}
        let body=storage.open_journal(&bytes,MARKER_BODY)?;
        if body.as_slice()!=expected.body(){return Err(Error::Invalid("partition association does not match exact verified topology"));}
        Ok(())
    }
    fn write_marker(storage:&Backing,path:&Path,expected:&Ownership)->Result<()>{
        crate::backup::require_new(path)?;
        let parent=crate::backup::parent_of(path);
        let bytes=storage.seal_journal(&expected.body())?;
        let mut tmp=tempfile::NamedTempFile::new_in(parent)?;
        tmp.write_all(&bytes)?;tmp.as_file().sync_all()?;
        read_marker(storage,tmp.path(),expected)?;
        tmp.persist_noclobber(path).map_err(|e|e.error)?;
        File::open(parent)?.sync_all()?;Ok(())
    }
    /// One-time explicit association. The existing source is never rewritten.
    /// If publication is uncertain, use dedicated open to authenticate; do not
    /// delete the marker. Such sources cannot use PITR or managed mode yet.
    pub fn enroll(source:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>,topology:&VerifiedTopology)->Result<Ownership>{
        let source=source.as_ref();let mut db=Db::open_encrypted(source,password,key)?;
        let expected=ownership(&mut db,topology)?;
        let marker=crate::journal::shard_association_path(source)?;
        write_marker(&db.file,&marker,&expected)?;
        Ok(expected)
    }
    /// Dedicated open, only exposed to the restricted raw server. Caller may
    /// not obtain an unrestricted DB owner through this path.
    pub(crate) fn open_associated(source:&Path,password:&[u8],key:Option<&[u8;32]>,topology:&VerifiedTopology)->Result<(Db,Ownership)>{
        let backing=Backing::open_encrypted(source,VERSION,password,key)?;
        crate::journal::ensure_no_pending(source)?;
        crate::journal::ensure_no_pitr_association(source)?;
        let marker=crate::journal::shard_association_path(source)?;
        let mut db=Db::open_on(backing,VERSION)?;
        let expected=ownership(&mut db,topology)?;
        read_marker(&db.file,&marker,&expected)?;
        File::open(crate::backup::parent_of(&marker))?.sync_all()?;
        Ok((db,expected))
    }
    /// Verify existing association and assigned storage while holding the
    /// native lock; returns only public ownership metadata, no data handle.
    pub fn inspect_associated(source:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>,topology:&VerifiedTopology)->Result<Ownership>{
        let (_db,expected)=open_associated(source.as_ref(),password,key,topology)?;Ok(expected)
    }
}
#[cfg(unix)]
pub use ownership::{Ownership,enroll,inspect_associated};
#[cfg(unix)]
pub(crate) use ownership::open_associated;
