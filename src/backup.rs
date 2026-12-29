//! Versioned authenticated snapshots. The underlying .atomdb format is unchanged.
use crate::{Db, Error, Result, relational::RelDb};
use argon2::{Algorithm, Argon2, Block, Params, Version};
use chacha20poly1305::{XChaCha20Poly1305, KeyInit, XNonce, aead::AeadInPlace, Tag};
use std::{fs::{self, File}, io::{self, Read, Seek, SeekFrom, Write}, path::Path};
use tempfile::NamedTempFile;
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"ATOMBKP1";
const HEADER: usize = 52; // magic, mode, flags, reserved, salt, nonce prefix, committed length
const CHUNK: usize = 1024 * 1024;
const TAG: usize = 16;
const MAX_PW: usize = 1024;

#[derive(Clone, Copy, Debug)]
pub struct BackupReport {
    pub format_version: u32,
    pub database_bytes: u64,
    pub records: u64,
}

fn auth_error() -> Error { Error::Corrupt("backup authentication failed (wrong credentials or damaged archive)") }
fn derive(h: &[u8; HEADER], password: &[u8], key_file: Option<&[u8; 32]>) -> Result<XChaCha20Poly1305> {
    if password.is_empty() || password.len() > MAX_PW { return Err(Error::Invalid("password length must be 1..1024 bytes")); }
    if h[9] != u8::from(key_file.is_some()) { return Err(auth_error()); }
    // Parameters fixed by format v1; never accept attacker-controlled memory or work factors.
    let params = Params::new(65_536, 3, 1, Some(32)).map_err(|_| Error::Invalid("KDF parameters"))?;
    let count = params.block_count();
    let mut blocks = Zeroizing::new(Vec::new());
    blocks.try_reserve_exact(count).map_err(|_| Error::Invalid("insufficient KDF memory"))?;
    blocks.resize(count, Block::default());
    let kdf = Argon2::new_with_secret(key_file.map(|x| &x[..]).unwrap_or(&[]), Algorithm::Argon2id, Version::V0x13, params)
        .map_err(|_| Error::Invalid("KDF secret"))?;
    let mut key = Zeroizing::new([0u8; 32]);
    kdf.hash_password_into_with_memory(password, &h[12..28], &mut *key, &mut *blocks).map_err(|_| Error::Invalid("key derivation failed"))?;
    XChaCha20Poly1305::new_from_slice(&*key).map_err(|_| Error::Invalid("key size"))
}
fn header(mode: u8, key_file: Option<&[u8; 32]>, len: u64, encrypted_origin:bool) -> Result<[u8; HEADER]> {
    let mut h = [0u8; HEADER];
    h[..8].copy_from_slice(MAGIC);
    h[8] = mode;
    h[9] = u8::from(key_file.is_some());
    h[10] = u8::from(encrypted_origin);
    getrandom::getrandom(&mut h[12..44]).map_err(|_| Error::Invalid("secure randomness unavailable"))?;
    h[44..52].copy_from_slice(&len.to_le_bytes());
    Ok(h)
}
fn nonce_and_aad(h: &[u8; HEADER], index: u64, len: usize, last: bool) -> ([u8; 24], [u8; HEADER+13]) {
    let mut nonce = [0u8; 24];
    nonce[..16].copy_from_slice(&h[28..44]);
    nonce[16..].copy_from_slice(&index.to_le_bytes());
    let mut aad = [0u8; HEADER+13];
    aad[..HEADER].copy_from_slice(h);
    aad[HEADER..HEADER+8].copy_from_slice(&index.to_le_bytes());
    aad[HEADER+8..HEADER+12].copy_from_slice(&(len as u32).to_le_bytes());
    aad[HEADER+12] = u8::from(last);
    (nonce, aad)
}
pub(crate) fn parent_of(path: &Path) -> &Path { path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")) }
pub(crate) fn require_new(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(Error::Invalid("backup/restore destination already exists")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}
pub(crate) fn publish(tmp: tempfile::TempPath, path: &Path) -> Result<()> {
    tmp.persist_noclobber(path).map_err(|e| Error::Io(e.error))?;
    #[cfg(unix)]
    File::open(parent_of(path))?.sync_all()?;
    Ok(())
}
fn write_backup(db: &mut Db, records: u64, dest: &Path, password: &[u8], key_file: Option<&[u8; 32]>) -> Result<BackupReport> {
    let stats = db.stats()?;
    if db.file.pq_only(){return Err(Error::Invalid("PQ-only source requires explicit PQ-only fresh-DEK copy; password archive disabled"));}
    if stats.header_degraded { return Err(Error::Corrupt("backup requires healthy headers")); }
    require_new(dest)?;
    let h = header(stats.format_version as u8, key_file, stats.committed_bytes, stats.encrypted)?;
    let cipher = derive(&h, password, key_file)?;
    let mut tmp = NamedTempFile::new_in(parent_of(dest))?;
    tmp.write_all(&h)?;
    db.file.seek(SeekFrom::Start(0))?;
    let mut buffer = Zeroizing::new(vec![0u8; CHUNK]);
    let mut remaining = stats.committed_bytes;
    let mut index = 0u64;
    while remaining > 0 {
        let n = remaining.min(CHUNK as u64) as usize;
        db.file.read_exact(&mut buffer[..n])?;
        let (nonce, aad) = nonce_and_aad(&h, index, n, false);
        let tag = cipher.encrypt_in_place_detached(XNonce::from_slice(&nonce), &aad, &mut buffer[..n]).map_err(|_| auth_error())?;
        tmp.write_all(&buffer[..n])?;
        tmp.write_all(&tag)?;
        remaining -= n as u64;
        index = index.checked_add(1).ok_or(Error::Invalid("backup chunk count overflow"))?;
    }
    // Authenticated empty final chunk commits the stream including its total length.
    let (nonce, aad) = nonce_and_aad(&h, index, 0, true);
    let tag = cipher.encrypt_in_place_detached(XNonce::from_slice(&nonce), &aad, &mut []).map_err(|_| auth_error())?;
    tmp.write_all(&tag)?;
    tmp.as_file().sync_all()?;
    tmp.seek(SeekFrom::Start(0))?;
    if parse_header(tmp.as_file_mut())? != h { return Err(Error::Corrupt("written backup header mismatch")); }
    decode(tmp.as_file_mut(), &h, &cipher, io::sink())?;
    publish(tmp.into_temp_path(), dest)?;
    Ok(BackupReport { format_version: stats.format_version, database_bytes: stats.committed_bytes, records })
}
/// Back up an open raw database snapshot. The exclusive database lock is held throughout.
/// Only committed file bytes are copied; no plaintext backup or staging copy is created.
pub fn raw(db: &mut Db, dest: impl AsRef<Path>, password: &[u8], key_file: Option<&[u8; 32]>) -> Result<BackupReport> {
    let records = db.check()?;
    write_backup(db, records, dest.as_ref(), password, key_file)
}
/// Back up an open relational database, checking every table and row first.
pub fn relational(db: &mut RelDb, dest: impl AsRef<Path>, password: &[u8], key_file: Option<&[u8; 32]>) -> Result<BackupReport> {
    let (_, records) = db.check()?;
    write_backup(&mut db.db, records, dest.as_ref(), password, key_file)
}
fn parse_header(file: &mut File) -> Result<[u8; HEADER]> {
    let mut h = [0u8; HEADER];
    file.read_exact(&mut h)?;
    if &h[..8] != MAGIC || !matches!(h[8], 1 | 2 | 7) || h[9] > 1 || h[10] > 1 || h[11] != 0 { return Err(Error::Corrupt("unsupported backup header")); }
    let len = u64::from_le_bytes(h[44..52].try_into().unwrap());
    if len < crate::DATA_BASE { return Err(Error::Corrupt("invalid backup length")); }
    let tags = len.div_ceil(CHUNK as u64).checked_add(1).and_then(|x| x.checked_mul(TAG as u64)).ok_or(Error::Corrupt("backup length overflow"))?;
    let total = len.checked_add(tags).and_then(|x| x.checked_add(HEADER as u64)).ok_or(Error::Corrupt("backup length overflow"))?;
    if file.metadata()?.len() != total { return Err(Error::Corrupt("truncated backup or trailing bytes")); }
    Ok(h)
}
fn decode(file: &mut File, h: &[u8; HEADER], cipher: &XChaCha20Poly1305, mut out: impl Write) -> Result<()> {
    file.seek(SeekFrom::Start(HEADER as u64))?;
    let mut buffer = Zeroizing::new(vec![0u8; CHUNK]);
    let mut tag = [0u8; TAG];
    let mut remaining = u64::from_le_bytes(h[44..52].try_into().unwrap());
    let mut index = 0u64;
    while remaining > 0 {
        let n = remaining.min(CHUNK as u64) as usize;
        file.read_exact(&mut buffer[..n])?;
        file.read_exact(&mut tag)?;
        let (nonce, aad) = nonce_and_aad(h, index, n, false);
        cipher.decrypt_in_place_detached(XNonce::from_slice(&nonce), &aad, &mut buffer[..n], Tag::from_slice(&tag)).map_err(|_| auth_error())?;
        out.write_all(&buffer[..n])?;
        index = index.checked_add(1).ok_or(Error::Corrupt("backup chunk count overflow"))?;
        remaining -= n as u64;
    }
    file.read_exact(&mut tag)?;
    let (nonce, aad) = nonce_and_aad(h, index, 0, true);
    cipher.decrypt_in_place_detached(XNonce::from_slice(&nonce), &aad, &mut [], Tag::from_slice(&tag)).map_err(|_| auth_error())?;
    let mut byte = [0];
    if file.read(&mut byte)? != 0 { return Err(Error::Corrupt("backup trailing data")); }
    Ok(())
}
/// Verify archive authentication and completeness without materializing any plaintext file.
/// This does not parse the embedded database; restore also validates its structure.
pub fn verify(source: impl AsRef<Path>, password: &[u8], key_file: Option<&[u8;32]>) -> Result<(u32,u64)> {
    let mut file = File::open(source)?;
    let h = parse_header(&mut file)?;
    let cipher = derive(&h, password, key_file)?;
    decode(&mut file, &h, &cipher, io::sink())?;
    Ok((h[8] as u32, u64::from_le_bytes(h[44..52].try_into().unwrap())))
}
/// Verify every authenticated chunk before materializing an explicitly requested plaintext .atomdb restore.
/// The second pass authenticates again before writing each chunk. Validate database structure before
/// publication. No existing destination can be overwritten; plaintext staging is restricted by
/// tempfile permissions and removed on normal error. A process/power failure can leave staging files.
pub fn restore(source: impl AsRef<Path>, dest: impl AsRef<Path>, password: &[u8], key_file: Option<&[u8; 32]>) -> Result<BackupReport> {
    let dest = dest.as_ref();
    require_new(dest)?;
    crate::journal::ensure_no_pending(dest)?;
    crate::journal::ensure_no_association(dest)?;
    let mut file = File::open(source)?;
    let h = parse_header(&mut file)?;
    let cipher = derive(&h, password, key_file)?;
    decode(&mut file, &h, &cipher, io::sink())?;
    if h[10]==1 {return Err(Error::Invalid("encrypted-origin archive requires encrypted restore; refusing plaintext downgrade"));}
    let mut tmp = NamedTempFile::new_in(parent_of(dest))?;
    decode(&mut file, &h, &cipher, &mut tmp)?;
    tmp.as_file().sync_all()?;
    let path = tmp.into_temp_path();
    let (records, stats) = if h[8] == 1 {
        let mut db = Db::open(&path)?;
        (db.check()?, db.stats()?)
    } else {
        let mut db = if h[8]==7{RelDb::open_compact(&path)?}else{RelDb::open(&path)?};
        (db.check()?.1, db.stats()?)
    };
    if stats.header_degraded || stats.committed_bytes != stats.file_bytes || stats.file_bytes != u64::from_le_bytes(h[44..52].try_into().unwrap()) {
        return Err(Error::Corrupt("restored database header/length mismatch"));
    }
    publish(path, dest)?;
    Ok(BackupReport { format_version: stats.format_version, database_bytes: stats.file_bytes, records })
}

/// Restore a verified backup directly into the live authenticated page format.
/// Archive credentials and destination credentials may differ; no plaintext stage.
pub fn restore_encrypted(source:impl AsRef<Path>,dest:impl AsRef<Path>,archive_password:&[u8],archive_key:Option<&[u8;32]>,database_password:&[u8],database_key:Option<&[u8;32]>)->Result<BackupReport>{
    let dest=dest.as_ref();
    require_new(dest)?;
    crate::journal::ensure_no_pending(dest)?;
    crate::journal::ensure_no_association(dest)?;
    let mut file=File::open(source)?;
    let h=parse_header(&mut file)?;
    let cipher=derive(&h,archive_password,archive_key)?;
    decode(&mut file,&h,&cipher,io::sink())?;
    let (output,path)=NamedTempFile::new_in(parent_of(dest))?.into_parts();
    let mut writer=crate::encrypted_file::SnapshotWriter::new(output,h[8] as u32,database_password,database_key);
    decode(&mut file,&h,&cipher,&mut writer)?;
    let expected=u64::from_le_bytes(h[44..52].try_into().unwrap());
    writer.finish(expected)?;
    let report=crate::encryption::validate(&path,h[8] as u32,expected,database_password,database_key)?;
    publish(path,dest)?;
    Ok(report)
}
