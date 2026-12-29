//! Opt-in exact encrypted ciphertext checkpoint. The caller stores the
//! anchor in an independently trusted, non-rollbackable location.
use crate::{Db, Error, Result};
use blake2::{Blake2b512,Digest};
use std::{io::{Read,Seek,SeekFrom},path::Path};

const MAGIC:&[u8;8]=b"ATANCH01";
pub const ANCHOR_BYTES:usize=112;
const PREFIX_BYTES:usize=48;
const DOMAIN:&[u8]=b"ATOM DB trusted exact ciphertext checkpoint v1\0";

/// Public, non-secret checkpoint bytes, trusted externally. The serialized
/// value is not a signature: replacing the anchor itself defeats protection.
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct RollbackAnchor{
    identity:[u8;16],
    mode:u32,
    page_size:u32,
    generation:u64,
    physical_bytes:u64,
    digest:[u8;64],
}
impl RollbackAnchor{
    pub fn generation(&self)->u64{self.generation}
    pub fn physical_bytes(&self)->u64{self.physical_bytes}
    pub fn identity(&self)->[u8;16]{self.identity}
    fn prefix(&self)->[u8;PREFIX_BYTES]{
        let mut b=[0;PREFIX_BYTES];
        b[..8].copy_from_slice(MAGIC);
        b[8..24].copy_from_slice(&self.identity);
        b[24..28].copy_from_slice(&self.mode.to_le_bytes());
        b[28..32].copy_from_slice(&self.page_size.to_le_bytes());
        b[32..40].copy_from_slice(&self.generation.to_le_bytes());
        b[40..48].copy_from_slice(&self.physical_bytes.to_le_bytes());
        b
    }
    pub fn to_bytes(&self)->[u8;ANCHOR_BYTES]{
        let mut out=[0;ANCHOR_BYTES];
        out[..PREFIX_BYTES].copy_from_slice(&self.prefix());
        out[PREFIX_BYTES..].copy_from_slice(&self.digest);
        out
    }
    pub fn from_bytes(b:&[u8])->Result<Self>{
        if b.len()!=ANCHOR_BYTES||&b[..8]!=MAGIC{return Err(Error::Invalid("invalid rollback anchor format"));}
        let a=Self{
            identity:b[8..24].try_into().unwrap(),
            mode:u32::from_le_bytes(b[24..28].try_into().unwrap()),
            page_size:u32::from_le_bytes(b[28..32].try_into().unwrap()),
            generation:u64::from_le_bytes(b[32..40].try_into().unwrap()),
            physical_bytes:u64::from_le_bytes(b[40..48].try_into().unwrap()),
            digest:b[48..112].try_into().unwrap(),
        };
        if !matches!(a.mode,1|2|7)||!crate::valid_page_size(a.page_size)||a.physical_bytes<12_368{
            return Err(Error::Invalid("invalid rollback anchor metadata"));
        }
        Ok(a)
    }
    pub fn to_hex(&self)->String{
        const HEX:&[u8;16]=b"0123456789abcdef";
        let mut s=String::with_capacity(ANCHOR_BYTES*2);
        for v in self.to_bytes(){s.push(HEX[(v>>4)as usize]as char);s.push(HEX[(v&15)as usize]as char);}
        s
    }
    pub fn from_hex(hex:&str)->Result<Self>{
        let hex=hex.trim().as_bytes();
        if hex.len()!=ANCHOR_BYTES*2{return Err(Error::Invalid("invalid rollback anchor hex length"));}
        let mut b=[0;ANCHOR_BYTES];
        let digit=|c:u8|match c{b'0'..=b'9'=>Some(c-b'0'),b'a'..=b'f'=>Some(c-b'a'+10),b'A'..=b'F'=>Some(c-b'A'+10),_=>None};
        for (i,p) in hex.chunks_exact(2).enumerate(){b[i]=(digit(p[0]).ok_or(Error::Invalid("invalid rollback anchor hex"))?<<4)|digit(p[1]).ok_or(Error::Invalid("invalid rollback anchor hex"))?;}
        Self::from_bytes(&b)
    }
    /// Read a bounded hex checkpoint from the trusted store's exported file.
    pub fn read_hex_file(path:impl AsRef<Path>)->Result<Self>{
        let mut text=String::new();
        std::fs::File::open(path)?.take(ANCHOR_BYTES as u64*2+3).read_to_string(&mut text)?;
        if text.len()>ANCHOR_BYTES*2+2{return Err(Error::Invalid("rollback anchor file too large"));}
        Self::from_hex(&text)
    }
}

fn metadata(db:&Db)->Result<RollbackAnchor>{
    db.usable()?;
    if db.header_degraded{return Err(Error::Corrupt("cannot anchor degraded database"));}
    let (identity,physical_bytes)=db.file.anchor_metadata(db.m.pages)?;
    Ok(RollbackAnchor{identity,mode:db.m.version,page_size:db.m.ps,generation:db.m.generation,physical_bytes,digest:[0;64]})
}

fn digest(db:&Db,a:&RollbackAnchor)->Result<[u8;64]>{
    let mut h=Blake2b512::new();
    h.update(DOMAIN);
    h.update(a.prefix());
    // Exact current physical ciphertext prefix, not an in-memory DB or
    // reconstructed plaintext. Excludes all uncommitted trailing frames.
    // Caller holds the existing exclusive file lock; no writable snapshot
    // or temporary plaintext is created.
    let mut file=db.file.raw();
    if file.metadata()?.len()<a.physical_bytes{return Err(Error::Corrupt("anchored ciphertext truncated"));}
    file.seek(SeekFrom::Start(0))?;
    let mut remaining=a.physical_bytes;
    let mut buf=vec![0u8;1024*1024];
    while remaining>0{
        let n=remaining.min(buf.len()as u64)as usize;
        file.read_exact(&mut buf[..n])?;
        h.update(&buf[..n]);remaining-=n as u64;
    }
    Ok(h.finalize().into())
}

/// Internal capture after raw/relational semantic integrity check.
pub(crate) fn capture_verified(db:&Db)->Result<RollbackAnchor>{
    let mut a=metadata(db)?;
    a.digest=digest(db,&a)?;
    Ok(a)
}

/// Exact matching, not merely a lower bound on the generation. Fail closed
/// if legitimate commits have happened but the external checkpoint has not
/// been updated. This detects same-generation authenticated frame replays too.
pub(crate) fn verify(db:&Db,expected:&RollbackAnchor)->Result<()>{
    let a=metadata(db)?;
    if a.prefix()!=expected.prefix(){return Err(Error::Corrupt("trusted rollback anchor identity/generation/length mismatch"));}
    if digest(db,&a)?!=expected.digest{return Err(Error::Corrupt("trusted rollback anchor ciphertext digest mismatch"));}
    Ok(())
}
