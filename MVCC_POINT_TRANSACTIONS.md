# Bounded point-key optimistic MVCC transactions

ATOM DB 0.4.0, development. The native append-only COW engine already retains old roots and gives immutable in-process read snapshots. Previously any later committed database generation invalidated an optimistic write, including disjoint keys. This opt-in Rust API adds **exact point read/write-set validation**. It is not general SQL MVCC, multi-process parallel writers, fine-grained predicate locking, or physical old-page reclamation.

## Use from Rust

`src/mvcc_points.rs` is re-exported by `src/snapshot.rs`.

```rust
use atomdb::{Db, snapshot::{SharedDb, PointLimits, PointCommit}};
let shared = SharedDb::new(Db::open_encrypted("store.atomdb", b"example", None)?)?;
let mut tx = shared.begin_points(PointLimits::default())?;
let value = tx.get(42)?; // captured version, including absence
tx.put(42, b"new value")?;
match tx.commit()? {
    PointCommit::Committed { generation } => println!("Committed generation {generation}"),
    PointCommit::Conflict => println!("Retry from a fresh snapshot and recompute"),
}
# Ok::<(), atomdb::Error>(())
```

For relational explicit primary keys, construct `SharedRelDb` from a native `RelDb` (including Unix encrypted journaled relational mode). `begin_points` returns `RelPointTransaction`, with `get(table,id)`, `insert(table,Row)`, `update(table,Row)`, `delete(table,id)`, `commit` and `rollback`. Read-your-writes shows staged statements, including delete then insert. Ordered DML replay preserves FK/unique ordering; every statement is executed and constrained again inside a single native transaction. If any operation fails, the whole transaction is rolled back, except ordinary native I/O uncertain-commit semantics still require reopen/verification. Never blindly retry uncertain writes.

## Guarantees and boundaries

- Each begin captures the immutable native COW catalog/root and holds the shared owner alive. Computation and staging can happen independently on multiple threads; physical commits still serialize under the owner mutex and current native durability mode.
- Each unique read key (including missing records), and each blind write key, is observed. If generation changed, commit compares exact original snapshot bytes with the current committed bytes for **every** observed key. No hash collision assumption. Value-returning reads do not expose untracked snapshot predicates. A changed observed byte value yields `Conflict` before staging any physical mutation. Equal current values may be serialized after intervening non-observable changes. Disjoint writes may commit based on the same captured generation.
- Relational scope validates stable table identity, schema, constraints, foreign-key metadata, and index definitions (ignoring mutable roots/counts/statistics and explicit-ID auto-sequence high-water). Schema drop/rename/alter or changed referenced-by metadata rejects stale operations. Native FK/UNIQUE/CHECK enforcement occurs at actual commit against current state. Validation uses exact wire bytes, including signed-zero representation. Different constraint failure is an actual error, not a false success/conflict.
- Staged writes and read-set sizes are bounded per transaction, default 1,024 unique points, 2,048 staged mutations and 32 MiB logical write bytes; configurable ceilings 4,096 / 8,192 / 64 MiB. Intermediate relational ordered operations count towards byte budget. Staged buffers zeroize on drop. Aggregate admission is shared by every clone of one owner: default up to 32 active point transactions and 256 MiB reserved logical write budget, configurable via `new_with_point_budget(db, PointOwnerLimits { ... })`; reservation is acquired before snapshot and released on commit/conflict/error/rollback/drop. A failed operation poisons the staged transaction; commit cannot publish earlier mutations. In addition to staged budget, bounded native page/cache, catalog descriptors, temporary record copies and caller-owned data exist. This is not a global process-memory cap; independent owners, regular snapshots, native buffers, temporary and caller-owned data are outside it.
- The original begin_points API does not expose range/predicate reads; the optional begin_ranges/read_range API now supports bounded primary-key intervals (see MVCC_RANGE_TRANSACTIONS.md). Arbitrary predicates, index lookup, SQL, generated IDs, schema DDL and multi-database transactions are not exposed. Existing whole-generation `commit_if_current` is the conservative path for tracked range/predicate reads; do not mix new point transactions with external reads that cannot be validated. There is no serializable claim for decisions based on data read outside this transaction. Explicit IDs only; constraints and foreign-key dependencies run at commit.
- Reads/commits share one process-owned handle; no writer parallel disk I/O, no cross-process MVCC, no automatic GC or reclamation while snapshots retain old COW pages. Native file compatibility unchanged. Rust SDK only for this new point API; other SDKs currently use prior shared/native SQL modes.

## Reproducible verification

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 CARGO_BUILD_JOBS=2 \
cargo test --offline --locked --release --no-default-features --test mvcc_points -- --test-threads=2 --nocapture
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 CARGO_BUILD_JOBS=2 \
cargo run --offline --locked --release --no-default-features --example mvcc_points_bench -- 100000
```

Initial six focused release tests passed (0 failed): eight threads staged disjoint key writes from the same snapshot, all committed; write skew, absence, blind overwrite and budget conflicts blocked; four contending incrementers committed exactly 200 increments with 17 actual conflicts/retries; relational unique constraint atomic rollback, schema change and max-u64 read-your-writes; journaled FK ordering and durable reopen. Final expanded regression includes 4 simultaneous journaled relational writers and deterministic reference model.

## Measured benchmark (actual)

Linux x86_64 shared VM, Intel Xeon Platinum 8573C, 9 available CPUs, ext4, ~9.7 GiB machine memory. 4,096-byte native pages, 100,000 encrypted 64-byte raw records per fresh independent database. Eight workers / 100 synchronized waves / 16 disjoint records per worker. Each wave intentionally starts at one shared generation. Exact full 100k values and integrity after reopen verified for both paths. No retries in this specific workload, identical commit durability mode and storage. This workload measures avoidable conflict rate, not general throughput or a claim over external engines.

| Mode | Attempts | Commits | Conflict | Rows updated | Update stage seconds | Complete verify seconds | Physical bytes |
|---|---:|---:|---:|---:|---:|---:|---:|
| Whole generation | 800 | 100 | 700 | 1,600 | 0.423894 | 0.140525 | 10,410,272 |
| Fine-grained point | 800 | 800 | 0 | 12,800 | 0.767282 | 0.132071 | 19,985,112 |

The point mode committed eight times as many actual transactions in this purposely disjoint workload, not eight times faster; it wrote more pages and took longer in total. Full old-version reclamation, broader logical WAL and distributed consistency are separate gates.

Final expanded focused server-pq release regression: **8 passed, 0 failed, 0 ignored, 5.15s**. Actual four simultaneous journaled relational writers with distinct primary IDs and persistent unique index, all 200 rows and indexed results verified after close/reopen; deterministic 64-wave reference model checks observed-key conflict outcomes and exact data after each wave; contending four-thread increments exact 200 with 16 observed retries. Staged data buffers now zeroized. Full current repository regression is separate.

Current full-suite execution of `tests/mvcc_points.rs`: **9/9 passed, 0 failed, 3.48s**, including aggregate owner reservation rejection and release across failure, rollback, drop and successful commit (cloned owners share aggregate budget). No native storage format change.
