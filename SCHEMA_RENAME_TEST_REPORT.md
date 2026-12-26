# Schema rename checkpoint — executed results

Linux cloud VM AMD EPYC 9V74, tmpfs, encrypted 4096-byte pages, Rust 1.90.0, release server feature, LTO=false and codegen-units=8. One timed rename transaction (table and column) per dataset, ordinary cache, no disk latency claim.

| Exact records checked | Before bytes | After bytes | Growth | Rename transaction |
|---:|---:|---:|---:|---:|
| 100,000 | 8,511,848 | 8,520,120 | 8,272 | 0.000097 s |
| 1,000,000 | 71,672,704 | 71,680,976 | 8,272 | 0.000313 s |

Same table ID, unchanged index descriptors, exact all row IDs and values and full index integrity. Cumulative max child process RSS 67,240 KiB including KDF, packed insertion, indexing, scan/check. Rename timing excludes dataset creation/index building/check. The fixed 8272-byte increase represents appended catalog pages in this fixture, not a general file-size guarantee.

Focused 2 schema tests and 6 actual relational TLS tests passed, including denied remote admin/writer DDL, existing reader access to renamed same ID, deny private table and failed retired-name reuse/restart. Pre-rename executable built from exact prior sources (tree 116990ddf6afc1d3423243981af4826c903db352). Previous engine created original table and value; new CLI renamed table/column, prior CLI CREATE under original name rejected unknown catalog descriptor with unchanged file SHA-256 5b571a6c7e82a365100c0b361aec9154d7d676126a948a9e9e6fd5da64e691d5; new CLI exact data and check (one table, one row). Backup/compaction/selected recovery, prior snapshot metadata, failed transaction and reserved id/name checks passed. Final combined Linux suite **168 passed, 0 failed, 6 intentionally ignored crash helpers**.

Reproduce:
```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --locked --release --features server -- --test-threads=1
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example schema_rename_bench -- 1000000
```

No current Windows, Android, macOS/iOS runtime claims.
