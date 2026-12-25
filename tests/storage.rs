use atomdb::{Db, Error};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{Seek, SeekFrom, Write},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
static ID: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
            "atomdb-test-{}-{}.atomdb",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        )))
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
#[test]
fn crud_reopen_utf8_and_overflow() {
    let p = Temp::new();
    let text = "မြန်မာစာ စမ်းသပ်မှု";
    let large = vec![0x9c; 100_017];
    {
        let mut db = Db::create(&p.0, 4096).unwrap();
        let mut t = db.transaction().unwrap();
        t.insert(0, text.as_bytes()).unwrap();
        t.insert(u64::MAX, &large).unwrap();
        assert!(matches!(t.insert(0, b"no"), Err(Error::Exists)));
        assert!(matches!(t.update(1, b"no"), Err(Error::NotFound)));
        t.commit().unwrap();
    }
    let mut db = Db::open(&p.0).unwrap();
    assert_eq!(db.get(0).unwrap().unwrap(), text.as_bytes());
    assert_eq!(db.get(u64::MAX).unwrap().unwrap(), large);
    assert!(db.delete(0).unwrap());
    assert!(!db.delete(0).unwrap());
    db.put(u64::MAX, b"updated").unwrap();
    assert_eq!(db.check().unwrap(), 1);
    drop(db);
    let mut db = Db::open(&p.0).unwrap();
    assert_eq!(db.get(0).unwrap(), None);
    assert_eq!(db.get(u64::MAX).unwrap().unwrap(), b"updated");
}
#[test]
fn different_page_sizes() {
    for ps in [4096, 8192, 16384, 32768, 65536] {
        let p = Temp::new();
        let mut db = Db::create(&p.0, ps).unwrap();
        db.put(42, &vec![7; 70000]).unwrap();
        drop(db);
        let mut db = Db::open(&p.0).unwrap();
        assert_eq!(db.stats().unwrap().page_size, ps);
        assert_eq!(db.get(42).unwrap().unwrap(), vec![7; 70000]);
    }
}
#[test]
fn ordered_range_random_and_multiple_splits() {
    let p = Temp::new();
    let mut db = Db::create(&p.0, 4096).unwrap();
    let mut refmap = BTreeMap::new();
    let mut rng = 42u64;
    for step in 0..40 {
        let mut t = db.transaction().unwrap();
        for i in 0..100 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let k = rng % 10400;
            if i % 9 == 0 {
                assert_eq!(t.delete(k).unwrap(), refmap.remove(&k).is_some());
            } else {
                let v = vec![(step + i) as u8; (rng % 1000) as usize];
                t.put(k, &v).unwrap();
                refmap.insert(k, v);
            }
        }
        t.commit().unwrap();
    }
    drop(db);
    let mut db = Db::open(&p.0).unwrap();
    assert_eq!(db.check().unwrap(), refmap.len() as u64);
    let mut out = BTreeMap::new();
    db.scan(1000, 8000, |k, v| {
        out.insert(k, v.to_vec());
        Ok(true)
    })
    .unwrap();
    assert_eq!(
        out,
        refmap
            .range(1000..=8000)
            .map(|(k, v)| (*k, v.clone()))
            .collect()
    );
    for (k, v) in refmap {
        assert_eq!(db.get(k).unwrap(), Some(v));
    }
    let mut visited = 0;
    db.scan(0, u64::MAX, |_, _| {
        visited += 1;
        Ok(visited < 3)
    })
    .unwrap();
    assert_eq!(visited, 3);
}
#[test]
fn rollback_and_uncommitted_tail() {
    let p = Temp::new();
    let mut db = Db::create(&p.0, 4096).unwrap();
    db.put(1, b"before").unwrap();
    let generation = db.stats().unwrap().generation;
    {
        let mut t = db.transaction().unwrap();
        t.put(1, b"after").unwrap();
        t.put(2, &vec![5; 40000]).unwrap();
        assert_eq!(t.get(1).unwrap().unwrap(), b"after");
        t.rollback();
    }
    drop(db);
    let mut db = Db::open(&p.0).unwrap();
    assert_eq!(db.stats().unwrap().generation, generation);
    assert_eq!(db.get(1).unwrap().unwrap(), b"before");
    assert!(db.get(2).unwrap().is_none());
    db.put(3, b"next").unwrap();
    assert_eq!(db.check().unwrap(), 2);
}
#[test]
fn corrupt_current_root_is_not_silently_rolled_back() {
    let p = Temp::new();
    let mut db = Db::create(&p.0, 4096).unwrap();
    db.put(1, b"original").unwrap();
    db.put(1, b"committed").unwrap();
    let s = db.stats().unwrap();
    drop(db);
    let mut f = OpenOptions::new().write(true).open(&p.0).unwrap();
    f.seek(SeekFrom::Start(s.committed_bytes - 128)).unwrap();
    f.write_all(b"broken page").unwrap();
    f.sync_all().unwrap();
    assert!(matches!(Db::open(&p.0), Err(Error::Corrupt(_))));
}
#[test]
fn torn_alternate_header_recovers_prior_snapshot() {
    let p = Temp::new();
    let mut db = Db::create(&p.0, 4096).unwrap();
    db.put(1, b"first").unwrap();
    db.put(1, b"second").unwrap();
    drop(db);
    let mut f = OpenOptions::new().write(true).open(&p.0).unwrap();
    f.seek(SeekFrom::Start(50)).unwrap();
    f.write_all(b"simulated torn header").unwrap();
    f.sync_all().unwrap();
    let mut db = Db::open(&p.0).unwrap();
    assert_eq!(db.get(1).unwrap().unwrap(), b"first");
    assert_eq!(db.stats().unwrap().generation, 1);
    assert!(db.stats().unwrap().header_degraded);
    assert!(db.put(1, b"must not overwrite").is_err());
}
#[test]
fn committed_truncation_rejected_and_create_never_overwrites() {
    let p = Temp::new();
    let mut db = Db::create(&p.0, 4096).unwrap();
    db.put(1, b"x").unwrap();
    assert!(Db::create(&p.0, 4096).is_err());
    assert!(Db::open(&p.0).is_err());
    let bytes = db.stats().unwrap().committed_bytes;
    drop(db);
    let f = OpenOptions::new().write(true).open(&p.0).unwrap();
    f.set_len(bytes - 1).unwrap();
    assert!(matches!(Db::open(&p.0), Err(Error::Corrupt(_))));
}
#[test]
fn invalid_sizes_and_failed_transaction() {
    let p = Temp::new();
    assert!(Db::create(&p.0, 123).is_err());
    let mut db = Db::create(&p.0, 4096).unwrap();
    let mut t = db.transaction().unwrap();
    t.put(1, b"pending").unwrap();
    assert!(t.put(2, &vec![0; 16 * 1024 * 1024 + 1]).is_err());
    assert!(t.commit().is_err());
    assert_eq!(db.get(1).unwrap(), None);
}
#[test]
fn bulk_load_multilevel_and_subsequent_edit() {
    let p = Temp::new();
    let mut db = Db::create(&p.0, 4096).unwrap();
    let n = 20001u64;
    {
        let mut t = db.transaction().unwrap();
        assert_eq!(
            t.bulk_load_sorted(
                (0..n).map(|k| Ok((k, k.to_le_bytes().repeat((k % 9 + 1) as usize))))
            )
            .unwrap(),
            n
        );
        t.commit().unwrap();
    }
    drop(db);
    let mut db = Db::open(&p.0).unwrap();
    assert_eq!(db.check().unwrap(), n);
    for k in [0, 1, 44, 809, 15000, n - 1] {
        assert_eq!(
            db.get(k).unwrap().unwrap(),
            k.to_le_bytes().repeat((k % 9 + 1) as usize)
        );
    }
    db.put(n, b"after bulk").unwrap();
    assert!(db.delete(809).unwrap());
    assert_eq!(db.check().unwrap(), n);
    assert_eq!(db.get(n).unwrap().unwrap(), b"after bulk");
}
#[test]
fn bulk_unsorted_aborts() {
    let p = Temp::new();
    let mut db = Db::create(&p.0, 4096).unwrap();
    let mut t = db.transaction().unwrap();
    assert!(t.bulk_load_sorted([Ok((2, b"a")), Ok((1, b"b"))]).is_err());
    assert!(t.commit().is_err());
    assert_eq!(db.check().unwrap(), 0);
}
#[test]
#[ignore = "child process intentionally aborts"]
fn crash_writer() {
    let path = std::env::var_os("ATOMDB_CRASH_TEST").expect("only run from parent test");
    let mut db = Db::open(path).unwrap();
    db.configure_buffers(4096, 4096).unwrap();
    let mut t = db.transaction().unwrap();
    t.put(1, b"not committed").unwrap();
    t.put(2, &vec![42; 100000]).unwrap();
    std::process::abort();
}
#[test]
fn abrupt_process_exit_preserves_committed_data() {
    let p = Temp::new();
    {
        let mut db = Db::create(&p.0, 4096).unwrap();
        db.put(1, b"durable").unwrap();
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "crash_writer"])
        .env("ATOMDB_CRASH_TEST", &p.0)
        .status()
        .unwrap();
    assert!(!status.success());
    let mut db = Db::open(&p.0).unwrap();
    assert_eq!(db.get(1).unwrap().unwrap(), b"durable");
    assert_eq!(db.get(2).unwrap(), None);
    assert_eq!(db.check().unwrap(), 1);
}
#[test]
fn streaming_export_import_roundtrip_and_corruption() {
    let a = Temp::new();
    let b = Temp::new();
    let c = Temp::new();
    let d = Temp::new();
    let mut source = Db::create(&a.0, 4096).unwrap();
    source.put(5, b"").unwrap();
    source.put(9, "မြန်မာ".as_bytes()).unwrap();
    source.put(u64::MAX, &vec![55; 100000]).unwrap();
    let mut stream = Vec::new();
    assert_eq!(
        atomdb::record_stream::export(&mut source, &mut stream).unwrap(),
        3
    );
    let mut dst = Db::create(&b.0, 8192).unwrap();
    assert_eq!(
        atomdb::record_stream::import(&mut dst, stream.as_slice()).unwrap(),
        3
    );
    assert_eq!(dst.get(5).unwrap(), Some(vec![]));
    assert_eq!(dst.get(9).unwrap(), Some("မြန်မာ".as_bytes().to_vec()));
    assert_eq!(dst.get(u64::MAX).unwrap(), Some(vec![55; 100000]));
    assert_eq!(dst.check().unwrap(), 3);
    let end = stream.len() - 1;
    stream[end] ^= 1;
    let mut bad = Db::create(&c.0, 4096).unwrap();
    assert!(atomdb::record_stream::import(&mut bad, stream.as_slice()).is_err());
    assert_eq!(bad.check().unwrap(), 0);
    let mut trunc = Db::create(&d.0, 4096).unwrap();
    assert!(atomdb::record_stream::import(&mut trunc, &stream[..end]).is_err());
    assert_eq!(trunc.check().unwrap(), 0);
}
#[test]
fn tiny_dirty_budget_spills_and_rollback_isolated() {
    let p = Temp::new();
    let mut db = Db::create(&p.0, 4096).unwrap();
    db.configure_buffers(4096, 4096).unwrap();
    db.put(0, b"old").unwrap();
    let before = db.stats().unwrap();
    {
        let mut t = db.transaction().unwrap();
        for k in 0..500 {
            t.put(k, &k.to_le_bytes().repeat(10)).unwrap();
            assert!(t.buffered_pages() < 2);
        }
        assert_eq!(t.get(0).unwrap(), Some(vec![0; 80]));
        t.rollback();
    }
    assert_eq!(db.get(0).unwrap(), Some(b"old".to_vec()));
    assert!(db.get(499).unwrap().is_none());
    assert_eq!(db.stats().unwrap().generation, before.generation);
    assert_eq!(db.stats().unwrap().committed_bytes, before.committed_bytes);
    drop(db);
    let mut db = Db::open(&p.0).unwrap();
    db.configure_buffers(4096, 4096).unwrap();
    let mut t = db.transaction().unwrap();
    for k in 0..1000 {
        t.put(k, &k.to_le_bytes()).unwrap();
    }
    t.commit().unwrap();
    assert_eq!(db.check().unwrap(), 1000);
    assert_eq!(db.get(999).unwrap(), Some(999u64.to_le_bytes().to_vec()));
}
#[test]
fn cache_bounds_hits_and_no_stale_after_commits() {
    let p = Temp::new();
    let mut db = Db::create(&p.0, 4096).unwrap();
    db.configure_buffers(8192, 8192).unwrap();
    assert!(db.configure_buffers(65 * 1024 * 1024, 8192).is_err());
    db.put(0, b"one").unwrap();
    for _ in 0..5 {
        assert_eq!(db.get(0).unwrap(), Some(b"one".to_vec()));
    }
    assert!(db.stats().unwrap().cache_hits >= 4);
    assert!(db.stats().unwrap().cached_pages <= 2);
    db.put(0, b"two").unwrap();
    assert_eq!(db.get(0).unwrap(), Some(b"two".to_vec()));
    let mut t = db.transaction().unwrap();
    t.put(0, b"three").unwrap();
    assert_eq!(t.get(0).unwrap(), Some(b"three".to_vec()));
    t.rollback();
    assert_eq!(db.get(0).unwrap(), Some(b"two".to_vec()));
    db.configure_buffers(0, 8192).unwrap();
    assert_eq!(db.get(0).unwrap(), Some(b"two".to_vec()));
    assert_eq!(db.stats().unwrap().cached_pages, 0);
}
#[test]
fn batched_rewrites_materialize_once_and_preserve_previous_header() {
    let p = Temp::new();
    let mut db = Db::create(&p.0, 4096).unwrap();
    db.put(1, b"old").unwrap();
    let before = db.stats().unwrap();
    let mut t = db.transaction().unwrap();
    for k in 0..1000u64 {
        t.put(1, &k.to_le_bytes()).unwrap();
    }
    assert_eq!(t.buffered_pages(), 1);
    t.commit().unwrap();
    let after = db.stats().unwrap();
    assert_eq!(after.page_count, before.page_count + 1);
    assert_eq!(db.get(1).unwrap().unwrap(), 999u64.to_le_bytes());
    drop(db);
    let mut db = Db::open(&p.0).unwrap();
    assert_eq!(db.check().unwrap(), 1);
    assert_eq!(db.get(1).unwrap().unwrap(), 999u64.to_le_bytes());
}
#[test]
fn cache_cannot_hide_corruption_from_check() {
    let p = Temp::new();
    let mut db = Db::create(&p.0, 4096).unwrap();
    db.put(1, b"committed").unwrap();
    assert_eq!(db.get(1).unwrap().unwrap(), b"committed");
    let end = db.stats().unwrap().committed_bytes;
    let mut f = OpenOptions::new().write(true).open(&p.0).unwrap();
    f.seek(SeekFrom::Start(end - 200)).unwrap();
    #[cfg(not(windows))]
    {
        f.write_all(b"bad").unwrap();
        f.sync_all().unwrap();
        assert!(matches!(db.check(), Err(Error::Corrupt(_))));
    }
    #[cfg(windows)]
    {
        // The Windows mandatory byte-range lock blocks a second handle's write.
        assert_eq!(f.write_all(b"bad").unwrap_err().raw_os_error(), Some(33));
        assert_eq!(db.check().unwrap(), 1);
        drop(f);
        drop(db);
        let mut unlocked = OpenOptions::new().write(true).open(&p.0).unwrap();
        unlocked.seek(SeekFrom::Start(end - 200)).unwrap();
        unlocked.write_all(b"bad").unwrap();
        unlocked.sync_all().unwrap();
        drop(unlocked);
        assert!(matches!(Db::open(&p.0), Err(Error::Corrupt(_))));
    }
}
#[test]
fn compact_exact_copy_reclaims_obsolete_pages_and_preserves_source() {
    let a = Temp::new();
    let b = Temp::new();
    let mut src = Db::create(&a.0, 4096).unwrap();
    let mut refmap = BTreeMap::new();
    for round in 0..5 {
        let mut t = src.transaction().unwrap();
        for key in 0..300u64 {
            if round == 4 && key % 2 == 0 {
                t.delete(key).unwrap();
                refmap.remove(&key);
            } else {
                let value = if key % 7 == 0 {
                    vec![round as u8; 7000]
                } else {
                    vec![round as u8; 100]
                };
                t.put(key, &value).unwrap();
                refmap.insert(key, value);
            }
        }
        t.commit().unwrap();
    }
    drop(src);
    let before = fs::read(&a.0).unwrap();
    let mut src = Db::open(&a.0).unwrap();
    let r = atomdb::compact::copy_to_new(&mut src, &b.0).unwrap();
    assert_eq!(r.records, 150);
    assert!(r.destination_bytes < r.source_bytes);
    assert!(matches!(
        atomdb::compact::copy_to_new(&mut src, &b.0),
        Err(Error::Exists)
    ));
    drop(src);
    assert_eq!(fs::read(&a.0).unwrap(), before);
    let mut dst = Db::open(&b.0).unwrap();
    let out: BTreeMap<_, _> = dst.cursor().unwrap().map(Result::unwrap).collect();
    assert_eq!(out, refmap);
    assert_eq!(dst.check().unwrap(), 150);
}
#[test]
fn compact_empty_and_nonoverwriting_and_corrupt_source() {
    let a = Temp::new();
    let b = Temp::new();
    let c = Temp::new();
    let mut src = Db::create(&a.0, 4096).unwrap();
    assert_eq!(
        atomdb::compact::copy_to_new(&mut src, &b.0)
            .unwrap()
            .records,
        0
    );
    let original = fs::read(&b.0).unwrap();
    assert!(atomdb::compact::copy_to_new(&mut src, &b.0).is_err());
    assert_eq!(fs::read(&b.0).unwrap(), original);
    assert!(atomdb::compact::copy_to_new(&mut src, &a.0).is_err());
    src.put(1, &vec![7; 7000]).unwrap();
    let end = src.stats().unwrap().committed_bytes;
    // The last page is the root leaf, and the preceding page is a reachable blob.
    // Corrupt the blob only while unlocked, so open succeeds but full copy-check fails.
    drop(src);
    let mut f = OpenOptions::new().write(true).open(&a.0).unwrap();
    f.seek(SeekFrom::Start(end - 4096 - 100)).unwrap();
    f.write_all(b"bad").unwrap();
    f.sync_all().unwrap();
    drop(f);
    let mut src = Db::open(&a.0).unwrap();
    assert!(atomdb::compact::copy_to_new(&mut src, &c.0).is_err());
    assert!(!c.0.exists());
}
#[test]
fn cursor_matches_range_and_stops_at_snapshot_end() {
    let p = Temp::new();
    let mut db = Db::create(&p.0, 4096).unwrap();
    let mut tx = db.transaction().unwrap();
    tx.bulk_load_sorted((0..10000u64).map(|i| Ok((i, i.to_le_bytes()))))
        .unwrap();
    tx.commit().unwrap();
    let mut cursor = db.cursor().unwrap();
    for i in 0..10000u64 {
        assert_eq!(
            cursor.next().unwrap().unwrap(),
            (i, i.to_le_bytes().to_vec())
        );
    }
    assert!(cursor.next().is_none());
    assert!(cursor.next().is_none());
}
