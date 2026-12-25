//! Lossless bounded logical export/import; immutable source, new destination only.
use crate::{Db, Error, MAX_VALUE, Result, crc_update};
use std::io::{Read, Write};
const MAGIC: &[u8; 8] = b"ATOMEX01";
fn checksum(parts: &[&[u8]]) -> u32 {
    let mut c = !0u32;
    for part in parts {
        c = crc_update(c, part);
    }
    !c
}
/// Write a versioned plaintext record stream, in ascending key order. No encryption.
/// Caller controls output file, flush and durability; a partial stream will not import.
pub fn export(db: &mut Db, mut w: impl Write) -> Result<u64> {
    if db.stats()?.encrypted {return Err(Error::Invalid("plaintext export of encrypted database disabled"));}
    let count = db.check()?;
    let header = count.to_le_bytes();
    w.write_all(MAGIC)?;
    w.write_all(&header)?;
    w.write_all(&checksum(&[MAGIC, &header]).to_le_bytes())?;
    let mut n = 0u64;
    db.scan(0, u64::MAX, |k, v| {
        let key = k.to_le_bytes();
        let len = (v.len() as u32).to_le_bytes();
        w.write_all(&key)?;
        w.write_all(&len)?;
        w.write_all(&checksum(&[&key, &len, v]).to_le_bytes())?;
        w.write_all(v)?;
        n += 1;
        Ok(true)
    })?;
    if n != count {
        return Err(Error::Corrupt("export count mismatch"));
    }
    w.flush()?;
    Ok(n)
}
/// Import into an empty database using one atomic sorted bulk transaction. Rejects truncated,
/// malformed, out-of-order, duplicate, checksum-invalid and trailing data. The destination
/// file remains logically empty on any pre-commit error. No existing destination is replaced.
pub fn import(db: &mut Db, mut r: impl Read) -> Result<u64> {
    let mut h = [0u8; 20];
    r.read_exact(&mut h)?;
    if &h[..8] != MAGIC
        || checksum(&[&h[..16]]) != u32::from_le_bytes(h[16..20].try_into().unwrap())
    {
        return Err(Error::Corrupt("stream header"));
    }
    let count = u64::from_le_bytes(h[8..16].try_into().unwrap());
    let mut tx = db.transaction()?;
    let n = tx.bulk_load_sorted((0..count).map(|_| {
        let mut b = [0u8; 16];
        r.read_exact(&mut b)?;
        let k = u64::from_le_bytes(b[..8].try_into().unwrap());
        let len = u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize;
        if len > MAX_VALUE {
            return Err(Error::Corrupt("stream value length"));
        }
        let mut v = vec![0; len];
        r.read_exact(&mut v)?;
        if checksum(&[&b[..12], &v]) != u32::from_le_bytes(b[12..16].try_into().unwrap()) {
            return Err(Error::Corrupt("stream record checksum"));
        }
        Ok((k, v))
    }))?;
    let mut extra = [0u8; 1];
    if r.read(&mut extra)? != 0 {
        return Err(Error::Corrupt("stream trailing bytes"));
    }
    if n != count {
        return Err(Error::Corrupt("stream count"));
    }
    tx.commit()?;
    Ok(n)
}
