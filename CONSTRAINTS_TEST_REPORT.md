# Persistent typed DEFAULT/CHECK checkpoint verification

Based on exact published full-text tree 41aa6145a298af13e5fbdbf4329ece139113173f. Product version remains 0.4.0. Independent Rust engine, no existing database substrate.

## Executed tests

Rust 1.90.0 Linux x86_64, release, locked/offline, optional server enabled, LTO off and codegen units 8:

```sh
cargo test --release --locked --offline --features server --lib constraints -- --test-threads=1
cargo test --release --locked --offline --features server --test constraints --test ffi --test relational_tls_server -- --test-threads=1
cargo test --release --locked --offline --features server -- --test-threads=1
```

Focused exact unit 1/1 (canonical descriptor, every truncation, 100,000 seeded mutations, nested wrapper rejected, valid-CRC semantic row corruption detected by read and check); three integration tests passed (typed defaults including Myanmar and BLOB, numeric and Boolean checks, explicit/null/default distinction, column-list and typed prepared insert, invalid schema/column/row/expression bounds, mixed batch rollback, direct Rust dense/sparse and sorted bulk, snapshot, indexed updates, reopened constraints, encrypted full backup/restore/compaction/explicit recovery); native C ABI 4/4 passed, including atomic CHECK rejection and correct default output. A previous intermediate concurrent compile linked an outdated library before sparse API addition and failed to compile the new test; exact rebuilt candidate passes that test.

Actual old executable compatibility: previous full-text CLI creates/queries unconstrained ATCAT009 table, new CLI reads and inserts, previous CLI verifies 2 rows. New creates constrained ATCAT010 table with DEFAULT 7, verifies 2 tables/3 rows, SELECT returns 7. Prior CLI rejects catalog type and database SHA-256 unchanged. Old writers must not open constrained descriptors.

## Reproducible paired benchmark

```sh
cargo build --release --locked --offline --features server --example constraints_bench
target/release/examples/constraints_bench 100000
target/release/examples/constraints_bench 1000000
```

Encrypted 4 KiB pages, sorted bulk one transaction, same typed unsigned ID/number, Myanmar text and Boolean rows with and without three CHECK constraints plus one typed default; reopen and verify all mappings via full integrity check and exact sequential per-row independent reference. Linux sandbox AMD EPYC 7763, nine visible CPUs, ~9.7 GiB reported memory, tmpfs temporary files, no forced cold cache. Initial exact comparison under concurrent compilation confirmed 100k and 1M exact rows each and identical file sizes, but timings varied drastically due competing CPU load; do not interpret those timings as CHECK overhead.


Final repeat after compiler and regression suite completed, same exact binary, two repetitions (host not isolated from all external load):

| Rows | Repeat | Without CHECK insert / verify+scan (s) | With CHECK insert / verify+scan (s) | Physical bytes each |
|---:|---:|---:|---:|---:|
|100,000|1|0.071485 / 0.201092|0.076721 / 0.142804|7,428,216|
|1,000,000|1|0.849251 / 1.474118|1.109205 / 1.154900|75,374,424|
|100,000|2|0.068488 / 0.122553|0.092877 / 0.134657|7,428,216|
|1,000,000|2|0.650839 / 1.132193|0.761493 / 1.501101|75,374,424|

All eight exact database runs checked every row and value, identical physical page counts for these fixtures. CHECK introduced measurable insertion overhead in both 1M paired repeats (~17% to 31%), while verification timings vary; this is not a statistically controlled physical-disk result or an assertion that checks make scans faster.

## Final regression and continuation

**158 passed, zero failed, six deliberate subprocess crash-helper ignores**, full release with server feature, including all four actual TLS tests. Full codegen took 5m23s on this host; actual tests ran to completion. No new Windows, Android, macOS or iOS runtime result claimed.

Paused at user's direction after this fully verified checkpoint. Next (not started): persistent typed unsigned child-column foreign keys referencing parent primary ID, immediate existence checks and RESTRICT delete, nullable semantics, bounded scan/index reverse verification, cross-table integrity and lifecycle. Remote DML must first authorize referenced parent and referencing child reads as applicable to avoid unauthorized existence disclosing constraint errors. No cascade/deferred/self-FK claims until implemented and tested. Then schema migrations/types and remaining master-spec phases in CURRENT_FEATURE_MATRIX.md.
