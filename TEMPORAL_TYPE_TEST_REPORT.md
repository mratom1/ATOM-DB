# Temporal types and packed unique indexes: executed development tests

Linux cloud VM AMD EPYC 9V74, 9.7 GiB guest RAM, Rust 1.90.0,
release with server feature, LTO=false/codegen-units=8.
Encrypted 4096-byte pages, synthetic sorted row IDs and increasing UTC
timestamps, date/time payloads, 32 exact point queries per dataset, exact
100-row range (two bounds), all row values and final index integrity checked.
Temporary files on tmpfs, ordinary cache; not a physical NVMe durability
benchmark. Single sample per configuration, latency has runtime variance.

Before packed unique build (same temporal type, same workload):
| Records | Insert s | Build s | Scan P95 ms | Index P95 ms | Range scan s | Range index s | Integrity s | Final bytes |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
|100,000|.033361|1.796473|93.742587|.542166|.046683|.000137|.203766|12,159,800|
|1,000,000|.614230|12.045130|869.191808|.245189|.403738|.000156|1.847546|121,362,608|

Complete latest regression: **194 passed, 0 failed, 6 intentional crash child
helpers ignored**. Includes 7 native Rust FFI tests and 10 actual relational
TLS tests; separate C SDK client dynamically linked and compiled with
-Wall -Wextra -Werror: C ABI smoke passed. All 3,652,059 Gregorian dates
round-trip and 100,000 seeded timestamp/offset cases, invalid syntax and
range checks, leap-year boundaries, negative epoch and equivalent offsets,
strict typed SQL and constraints, index uniqueness / partial/covering/composite,
intersected range plan and conflicting bounds, encrypted 60,000-row sorting,
backup, compaction and generation recovery all exercised.

Previous exact Decimal engine created legacy database. New CLI read its
0.1 decimal, added temporal table, and read 1969-12-31T23:59:59.999999Z.
Previous engine rejected unrecognized column type on read and catalog write
without changing file SHA-256
22aee9315a361919f1f638e151434944465466c826c1a2c352f7cf13ca09df10.
New engine verified 2 tables/2 rows. No existing user database modified.
Newest Java/Dart wrapper source updated; runtime revalidation not executed.

Reproduction:
```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --locked --release --features server -- --test-threads=1
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example temporal_bench -- 1000000
```

Final packed unique build:
| Records | Insert s | Build s | Scan P95 ms | Index P95 ms | Range scan s | Range index s | Integrity s | Final bytes |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
|100,000|.034767|.750167|57.519548|2.995063|.038911|.003136|.162228|8,925,448|
|1,000,000|.359204|13.370712|606.227152|.712504|.327630|.000165|1.498868|88,845,376|

Pre-index file 5,641,464 / 56,137,888 bytes in both configurations.
Packed file reduction 1M: 121,362,608 to 88,845,376 bytes (26.79%).
Full process peak RSS 67,172 / 67,240 KiB; 100k build faster, 1M build
slower (13.37 vs 12.05 s), not a blanket speed improvement. Point
and range latency still well under the full scan in this workload.
Optimization opportunity: monotonic source key fast path to avoid unnecessary
sorting/spilling, while preserving checked duplicate rejection and bounded RAM.
