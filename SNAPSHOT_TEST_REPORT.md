# Shared immutable snapshot verification (ATOM DB 0.4.0)

Base exact private main 47585d0a533a151a949905ceb8021bc6dfcb3fde,
tree 5bdae79e708cb2e9af1ba47020b07e979ef2254e. No storage format,
dependency, C ABI or product version bump. Linux Rust 1.90 x86_64.

- cargo check --locked --offline: pass.
- CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8
  cargo test --release --locked --offline --test snapshot -- --test-threads=1:
  final 5 passed, zero failed, 2.81s. Initial 4 passed before adding panic
  recovery and final transaction callback test.
- Actual encrypted raw snapshot with 2,001 old entries including u64::MAX:
  scanner callback signals concurrent writer, waits for committed update,
  delete and insert transaction. All original rows exact across later
  batches, current 1,502 rows exact expected key operations, generation
  increment, old u64::MAX value retained. OS lock remains held after dropping
  explicit owner until last snapshot dropped, then reopen passes.
- Four writer threads each perform 50 transactional read-modify-write
  increments, four reader threads each read old snapshot 200 times behind
  start barrier; final counter 200 without lost increments, old value stays
  zero. Callback error rolls back, nested lock reentry rejected.
- Encrypted relational old schema/catalog and all three index types retained:
  unique numeric lookup, nonunique numeric postings and text exact Myanmar
  equality return old row membership after concurrent mutation and DROP
  INDEX operations plus creating a new table. Current catalog and updated
  records checked, old table count preserved, old index callback reentry
  rejected, final SQL event error cannot undo committed mutation.
- Two 10 MiB raw values exercise batch byte boundary and progression; exact
  records including u64::MAX, cancel after one, inverted range returns none.
- Actual writer thread panic after staging uncommitted update: shared mutex
  poisoned, current and old snapshot reads rejected, drop/reopen real
  encrypted file returns prior committed value and integrity passes.
- Windows/Android exact new source not executed (PC C: disk exhausted).
  Prior verified cross-platform engine checkpoints do not establish runtime
  testing of new shared snapshot API. Apple not verified.

## Actual encrypted snapshot benchmark

Linux x86_64 AMD EPYC 7763 virtual machine, 9 visible CPUs ~9.7GiB RAM,
Rust1.90 release no-LTO/8 units, 4KiB pages, 64-byte values, TMPDIR=/tmp
memory-backed tmpfs (not physical durable storage or power-loss proof).
Single sorted bulk initial commit; reader's first callback explicitly
signals writer and waits for durable writer transaction containing 1,000
updates, 1,000 deletes, one insert; then continues old snapshot in bounded
batches. All initial and current values independently checked exactly;
new full integrity check also passed. Old scan time includes writer wait.
One run each, OS cache not forced cold.

| Initial | Old exact | New exact | Writer commit s | Old scan incl writer s | New scan s | Physical bytes before | Physical bytes after |
|---:|---:|---:|---:|---:|---:|---:|---:|
|100000|100000|99001|0.010113|0.091945|0.075526|9045392|9243920|
|1000000|1000000|999001|0.010378|0.940737|0.972031|90288840|90487368|

Old generation 1, new generation 2. Bounded 256 rows and 16 MiB per batch;
snapshots retain pages already kept by COW, no automatic reclaim. Physical
growth 198,528 bytes in both specific sampled transactions. Not a workload
generalization or independent peak RAM measurement.

Reproduce: CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8
cargo run --release --locked --offline --example snapshot_bench -- 1000000
Full Linux release locked offline regression: 82 passed, zero failed, four intentional crash helpers ignored (exercised by parent tests); snapshot integration 5 passed in 2.16s. All preexisting storage, crypto, index, recovery, ABI and external anchor tests passed.
