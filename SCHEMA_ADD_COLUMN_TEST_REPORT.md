# Executed ADD COLUMN migration benchmark and tests

Linux cloud VM AMD EPYC 9V74, 4096-byte encrypted pages, /tmp tmpfs, Rust 1.90.0, locked release with server feature LTO=false/codegen-units=8. Synthetic data unsigned value id%1024, existing nonunique numeric posting index; append constant unsigned 77 with NOT NULL and CHECK. Each run verifies exact record IDs and both values, existing index descriptors and full integrity. One timing sample per scale, ordinary warm cache, not physical disk latency.

| Records, exact | Before bytes | After bytes | COW growth | ADD COLUMN commit |
|---:|---:|---:|---:|---:|
| 100,000 | 8,511,848 | 13,648,760 | 5,136,912 | 0.079928 s |
| 1,000,000 | 71,672,704 | 122,946,696 | 51,273,992 | 0.735894 s |

Cumulative max child process RSS 67,184 KiB, including KDF, insertion, index, migration and full scan/check. The timer measures migration transaction, not setup or final verification. File grows while retaining old COW pages; compaction remains explicit.

Focused 3 ADD COLUMN + 2 rename + 6 actual relational TLS tests all passed. Tested typed/sparse defaults, explicit NULL, scalar CHECK, existing FK/index/covering/composite/fulltext/partial, new index, update, duplicate/bad types/reserved names, rollback, 16MiB row-limit failure, bounded multi-batch 8192-byte rows and max u64 ID, previous snapshots, encrypted backup/compaction/selected recovery, remote admin/writer DDL denial. Prior FK checkpoint CLI built from tree 116990ddf6afc1d3423243981af4826c903db352 created an old database, new CLI migrated it, prior CLI read n=77 and inserted a second row via sparse default, new CLI verified n=77 and exact 1 table/2 rows. No production or new OS claims. Final Linux suite **171 passed, 0 failed, 6 intentionally ignored subprocess crash helpers**.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --locked --release --features server -- --test-threads=1
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example schema_add_column_bench -- 1000000
```
