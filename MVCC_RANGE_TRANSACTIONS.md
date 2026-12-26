# Bounded primary-key range MVCC (development)

The native Rust in-process shared owner now has an opt-in exact range
read/compute/write path for raw u64 keys and relational primary IDs.
It extends the existing point read/write validation without changing
native disk formats, COW publication or journal/physical PITR behavior.
This is not general SQL predicate MVCC, parallel physical writers, cross-
process MVCC or automatic old-version reclamation.

## Rust usage

```rust
use atomdb::{Db, snapshot::{SharedDb, PointLimits, RangeLimits, PointCommit}};
let db = SharedDb::new(Db::open_encrypted("store.atomdb", b"example", None)?)?;
let mut tx = db.begin_ranges(PointLimits::default(), RangeLimits::default())?;
let observed = tx.read_range(100, 199)?; // inclusive, ordered, complete
if observed.is_empty() { tx.put(100, b"reserved")?; }
match tx.commit()? {
    PointCommit::Committed { generation } => println!("Committed {generation}"),
    PointCommit::Conflict => println!("Retry with fresh reads and recompute"),
}
# Ok::<(), atomdb::Error>(())
```

Use `SharedRelDb::begin_ranges` and `tx.read_range("table", low, high)`
for ordered typed `Row` values. Existing explicit-ID insert/update/delete,
point get, rollback and commit APIs are available on the same transaction.
Both range readers return a complete result or an error (never an
untracked prefix), merging all staged writes and deletes up to that read.
Calling a range read on a transaction opened with `begin_points` fails
closed; explicit range admission is required. Existing point and snapshot
APIs remain unchanged.

## Exact conflict validation

Every range observation records its original inclusive key interval, even
if empty. The transaction captures an immutable native COW root. When
generation has changed, commitment compares every old and current ordered
row key and exact stored value in every observed range while holding the
serialized native owner commit lock. This covers inserts into gaps and
empty ranges (phantoms), deletes, changed values (including changed
zero-length values), and overlapping intervals. No digest collision
assumption. Equal exact ranges permit unrelated writes in intervening
generations; point read/write checks remain in place for individual keys.
Relational validation also compares the captured stable table identity,
schema/constraints and index descriptors against the current catalog,
including empty ranges. DDL rename/drop/schema edits conflict, and
the final transaction reexecutes native FK, unique and other constraints.
Staged operations publish only after all validation succeeds. Ordinary
durability behavior of each underlying native transaction is preserved,
including opt-in Unix intent and physical recorded-time PITR.

Read-only transactions are also validated when explicitly committed;
snapshot reads not included in a transaction are not covered by this
guarantee. The API makes no claim about arbitrary SQL predicates or
external reads. Same-value intervening updates can serialize after the
other commit (the value observed is still identical).

## Bounded resource model

`RangeLimits` defaults to 16 complete interval descriptors, 16,384
cumulative base/staged row touches, 16 MiB cumulative encoded read bytes
per transaction. Configurable maximum 64 descriptors, 65,536 row touches,
64 MiB read bytes. Repeated/overlapping reads count toward the cumulative
budget each time; staged changes are conservatively charged even when
overwriting/removing values already scanned. A too-large read, invalid
bounds, error during materialization, or exhausted budget poisons staged
transaction; no partial result or earlier staged changes commit.

Range reads materialize bounded native data through existing ordered
batch traversal (max 256 rows and 16 MiB of values per batch). User
receives an owned result, no callback under owner lock. Commit compares
only batches of the already-bounded observed old interval, plus at most
one current batch detecting the first mismatch. The same owner reservation
cap reserves `PointLimits.max_write_bytes + RangeLimits.max_read_bytes`
up front; the public legacy field `PointOwnerLimits.max_reserved_write_bytes`
caps this combined budget. Reservations release on all exits. Ordinary
point transactions reserve only their existing write budget. These are
logical resource budgets rather than precise process heap/RSS limits:
transient batches/record decoding overhead, native cache, arbitrary caller-
retained results and other owners are excluded. Physical commits serialize.

## Verification

```sh
cargo test --locked --release --no-default-features --test mvcc_ranges -- --test-threads=2
cargo run --locked --release --no-default-features --example mvcc_ranges_bench -- 10000000
```

Tests cover real concurrent write skew/empty range phantoms, unrelated
mutations, raw and typed overlay, exact multi-batch records and u64
boundaries, aggregate admission, deterministic reference serial model,
relational schema/index behavior, constraint-preserving journaled
transactions and authenticated PITR recovery. See the evidence in
`MVCC_RANGE_TRANSACTIONS_TEST_REPORT.md`.

## Remaining limits

This API is native Rust only. General expression/index predicate tracing,
savepoint-specific read tracking, broader isolation APIs, multi-process
writer concurrency, physical version reclamation/GC, portable WAL and
distributed transactions/consensus are not yet implemented. No external
production readiness or security certification claims.
