//! Non-destructive, verified offline copy-compaction into a new file.
use crate::{Db, Error, Result};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(0);
#[derive(Debug, Clone, Copy)]
pub struct CompactReport {
    pub records: u64,
    pub source_bytes: u64,
    pub destination_bytes: u64,
}
struct OwnedTemp(PathBuf);
impl Drop for OwnedTemp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
/// Validate source, stream a new packed tree, verify every destination value against source,
/// and atomically publish a new pathname using a same-filesystem no-replace hard link.
/// Never mutates source or overwrites destination. Fails if hard links are unsupported.
/// On Unix synchronizes directory metadata; if publication sync fails, destination may exist.
pub fn copy_to_new(source: &mut Db, destination: impl AsRef<Path>) -> Result<CompactReport> {
    let dest = destination.as_ref();
    let stats = source.stats()?;
    if stats.encrypted { return Err(Error::Invalid("encrypted compaction not implemented; refusing plaintext downgrade")); }
    if stats.header_degraded {
        return Err(Error::Corrupt(
            "degraded source header; explicit recovery required",
        ));
    }
    match fs::symlink_metadata(dest) {
        Ok(_) => return Err(Error::Exists),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let expected = source.check()?;
    let (tmp, mut newdb) = loop {
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(
            ".atomdb-compact-{}-{serial}.tmp",
            std::process::id()
        ));
        match Db::create(&path, stats.page_size) {
            Ok(db) => break (OwnedTemp(path), db),
            Err(Error::Io(e)) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let mut tx = newdb.transaction()?;
    let n = tx.bulk_load_sorted(source.cursor()?)?;
    if n != expected {
        return Err(Error::Corrupt("compaction count mismatch"));
    }
    tx.commit()?;
    newdb.check()?;
    let mut a = source.cursor()?;
    let mut b = newdb.cursor()?;
    loop {
        match (a.next(), b.next()) {
            (None, None) => break,
            (Some(x), Some(y)) if x.as_ref().is_ok() && y.as_ref().is_ok() => {
                if x? != y? {
                    return Err(Error::Corrupt("compacted value mismatch"));
                }
            }
            (Some(Err(e)), _) | (_, Some(Err(e))) => return Err(e),
            _ => return Err(Error::Corrupt("compacted stream length mismatch")),
        }
    }
    drop(a);
    drop(b);
    let bytes = newdb.stats()?.file_bytes;
    drop(newdb);
    fs::hard_link(&tmp.0, dest)?; // Atomic no-replace; destination was never visible during building/checking.
    #[cfg(unix)]
    {
        fs::File::open(parent)?.sync_all()?;
    }
    drop(tmp); // Remove only our own temporary link; published destination remains.
    #[cfg(unix)]
    {
        fs::File::open(parent)?.sync_all()?;
    }
    Ok(CompactReport {
        records: n,
        source_bytes: stats.file_bytes,
        destination_bytes: bytes,
    })
}
