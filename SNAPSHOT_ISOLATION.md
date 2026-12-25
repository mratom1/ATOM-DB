# In-process shared COW snapshot isolation (ATOM DB 0.4.0)

Real independent raw/relational storage snapshot API. No format change or
new storage engine. Existing copy-on-write commit preserves pages from
every already committed root; immutable snapshots capture the committed
catalog/root, generation and page boundary, not a whole in-memory database.

## Rust API

    use atomdb::{Db, snapshot::SharedDb};
    let db = SharedDb::new(Db::create("new.atomdb", 4096)?)?;
    db.put(1, b"before")?;
    let snapshot = db.snapshot()?;
    db.write(|tx| { tx.put(1, b"after")?; Ok(()) })?;
    assert_eq!(snapshot.get(1)?.unwrap(), b"before");
    assert_eq!(db.get(1)?.unwrap(), b"after");

SharedDb consumes Db and owns Arc<Mutex<Db>>. SharedRelDb consumes RelDb.
Clone the owner to share among threads. Snapshot captures metadata at an
already committed generation, clones an Arc to keep the exclusive OS lock
and backing alive until all owners/snapshots are dropped. No writable
replacement of the underlying file while snapshots live. Old values remain
visible following subsequent writes/deletes; relational snapshot captures
catalog/schema/secondary index metadata and values. Raw full u64 keys
retained. Healthy source headers required, fail on poisoned/invalid state.

- SharedDb.write closure receives one existing Tx, serializes writer through
  commit. Successful closure commits; error drops transaction (rollback).
  Writer can read own uncommitted changes via Tx APIs. Concurrent calls from
  separate threads serialize, so read-modify-write within a transaction does
  not lose updates. No uncommitted writes published to snapshots.
- SharedRelDb.write receives RelTx. SharedRelDb.sql and prepared use existing
  atomic SQL scripts and typed parameter statements under exclusive mutex.
  Callback error before transaction resolution cancels; final commit/rollback
  notification outcome ignored because already resolved. Do not wait for
  another shared-store operation during callbacks under lock.
- RawSnapshot.get and RelSnapshot.get are repeatable reads of captured root.
  RawSnapshot.scan and RelSnapshot.scan use bounded batches (<=256 rows and
  <=16 MiB total raw value bytes per batch; core may temporarily allocate
  one additional value plus bounded traversal/cache). User callbacks run
  after releasing owner lock, so another thread or callback itself can
  commit without blocking the remaining old rows. No unbounded result list.
  Each subsequent batch seeks strictly past prior last ID, handles u64::MAX
  without wrapping, false callback cooperatively stops. Each reader owns
  its bounded batch; no global aggregate memory quota yet.
- RelSnapshot.lookup_unique, scan_posting_range and scan_text_eq use captured
  table, catalog and index roots. Existing numeric and text equality semantics
  apply. Indexed scan is bounded streaming but callback holds the owner lock
  for that operation (writer will wait). Unlike table/raw scan, these callbacks
  cannot interleave writers; do not re-enter shared stores in them.
- Lock-held callback reentry is rejected on current thread, including another
  SharedDb/SharedRelDb, to prevent self/cross-owner lock-cycle deadlocks.
  Across threads, operations serialize by mutex. Panicked writer poisons
  owner; fail closed, drop all clones and reopen previous durable state.
- Anchor capture/verify exposed as serialized per-call operations. They do not
  provide automatic cross-system external trust advance; application must
  coordinate policy so no other writer can intervene while trusted checkpoint
  being advanced. See ROLLBACK_ANCHOR.md.

## Guarantees and limitations

This implements in-process immutable read snapshots across serialized
committed writer transactions, with actual concurrent client threads and
writer interleaving during batched scans. It does NOT claim simultaneous
physical file I/O, lock-free readers, independent parallel writers,
multi-process shared reads, general SQL MVCC transaction manager or a
network/distributed isolation protocol. Existing file handle and physical
cache/I/O are mutex serialized; long operations may hold the lock.
A read-only snapshot is not an independently writable transaction; no
write-skew conflict detection is needed because write closures serialize.

Already committed pages never reused in place in the current COW format.
Retention is lightweight metadata plus owning Arc; old pages stay in file
even after snapshot drop. No background reclamation, oldest-reader horizon
tracking, vacuum or online in-place compaction in this slice. Existing
non-destructive copy-compaction creates independent file and is not made
available through SharedDb wrappers. Reopening original database releases
lock only after all Arc owners drop. No long-lived snapshot restart after
process exit; only current committed state or explicit existing recovery
mechanism persists. No new WAL, savepoints, deadlock detector, full SQL
isolation levels, native ABI/Dart/JNI snapshot API or server.

See SNAPSHOT_TEST_REPORT.md for actual threaded tests and synthetic
encrypted benchmark with old/new exact values.
