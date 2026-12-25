# ATOM DB 0.4.0 — live encrypted backing verified test report
Base source tree 6197bec10e41d7afeb8a8096e958f7a6bc2b2f7b (user's private main 1c565bd checkpoint). Native v1/v2 file formats preserved. Opt-in ATOMENC1 added; not production certification.

## Executed regression
- Linux x86_64, Rust 1.90.0: `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline -- --test-threads=1`, final source including Windows fixture updates, exit 0, 45 passed, 0 failed, 3 intentional child-abort helpers ignored (parent tests invoke them successfully). Unit 5, backup 4, encrypted-live 7, prepared 4, relational 6, storage 19; encrypted suite 22.68s. An earlier 7/7 isolated run also passed before additional fail-closed downgrade guard.
- Windows x86_64-pc-windows-msvc, real Dell PC, Rust 1.99.0: `cargo test --release --locked --offline -- --test-threads=1` with release LTO=false and codegen-units=8, 45 passed, 0 failed, 3 intentional child-abort helpers ignored. Unit 4 (Linux-only Android flock shim test not compiled), backup 4, encrypted-live 8 (additional Windows mandatory lock direct-write rejection), prepared 4, relational 6, storage 19; encrypted suite 7.02s. The 11 new/modified source and test file SHA256 hashes were matched byte-for-byte against this frozen checkout. One benign unused OpenOptions test import warning. Windows test patch retains mandatory file-lock semantics rather than weakening engine locks.
- Encrypted tests exercise raw CRUD and overflow values, relational SQL at page sizes 8/16/32/64KiB (raw 4KiB), correct password/key and wrong/missing credential rejection, plaintext-open rejection, frame/header/nonce/tag/torn-header tampering, committed truncation, same-file header-slot swapping and independent-file data-page swapping, rollback and fresh nonce on reused page ID, process abort before commit, plaintext→encrypted migration, encrypted→new encrypted offline rekey, encrypted backup/restore and encrypted-origin plaintext-restore refusal. The direct Windows corruption fixtures close DB handles before deliberate writes, except tests that verify external locking rejection. No claims for adversarial same-position frame replay or whole-file rollback.
- Actual Linux CLI smoke with disposable credential files: create protected raw .atomdb (password + key file), put/get Myanmar UTF-8, stats (one record, 12,288 logical bytes, 16,504 physical bytes), encrypted backup, refuse plaintext restoration with no destination file, direct encrypted restore, check/get same UTF-8 value, create and migrate plaintext DB without removing it, read both source and encrypted destination, encrypted relational SQL CREATE/INSERT/SELECT Myanmar text and rel-check one table/one row. All expected checks passed.

## Paired synthetic performance
Reproduce (Rust 1.90 Linux): `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --release --locked --offline --example encrypted_bench -- 100000`; repeat with 1000000 or 10000000. Same independent engine, 64-byte values, ordered sequential u64 keys, one sorted bulk transaction, actual syncs enabled, 4096-byte pages, one writer, 10,000 deterministic random reads after reopen, full sequential verification of every record. Encrypted create/open timings include Argon2id; measured insert excludes creation. Host AMD EPYC 7763, 9 reported vCPUs, ~9.7GiB RAM, Linux 6.18.64 x86_64, /workspace ext4 virtual block device /dev/vdb. Physical storage media not exposed; OS cache not explicitly cold/flushed, single run per mode/size, mixed shared cloud activity, no production or peer database performance claim. Peak RAM/CPU utilization not measured separately.

| Records | Mode | Create s | Bulk insert s | Insert/s | Open s | Logical bytes | Physical bytes | P50 us | P95 us | P99 us | Max us | Full verify s |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
|100000|plain|0.000068|0.029618|3376346.87|0.000034|8953856|8953856|2.144|12.273|27.391|640.874|0.037033|
|100000|encrypted|0.417960|0.062074|1610977.17|0.449886|8953856|9045392|2.374|21.771|29.065|964.904|0.060807|
|1000000|plain|0.000047|0.367099|2724064.22|0.000084|89411584|89411584|8.045|16.371|131.677|2784.177|0.253275|
|1000000|encrypted|0.295808|0.747109|1338492.21|0.607309|89411584|90288840|15.960|88.477|289.104|7310.431|0.721652|
|10000000|plain|0.000046|8.392292|1191569.58|0.000099|893960192|893960192|10.329|102.633|395.657|10316.004|3.685054|
|10000000|encrypted|0.706611|14.854144|673212.81|0.418887|893960192|902694368|17.012|141.475|371.308|8383.553|6.709782|

Every record in each Linux workload (100k, 1M, 10M per mode) was independently read and byte-verified after insertion. No 100M/1B encrypted run performed here; 100M paired datasets would exceed available cloud workspace.

Windows paired benchmark performed on real Dell PC, Intel Core i7-12700H (14 cores/20 threads), 16GB RAM, Netac NVMe 1TB, Windows 11 Pro 10.0.26200, Rust 1.99.0. Same synthetic single sorted durable bulk transaction (4KiB pages, 64B value), warm OS cache not forced cold, one measured run per workload/mode. Exact full record verification passed.
| Records | Mode | Bulk insert s | P95 us | P99 us | Physical bytes | Create s | Open s |
|---:|---|---:|---:|---:|---:|---:|---:|
|100000|plain|0.047696|8.2|18.4|8953856|0.001311|0.006612|
|100000|encrypted|0.042062|14.5|27.9|9045392|0.103052|0.124843|
|1000000|plain|0.285630|15.0|36.2|89411584|0.001103|0.010814|
|1000000|encrypted|0.357162|21.8|42.9|90288840|0.108289|0.114818|
|10000000|plain|2.142393|23.7|46.5|893960192|0.001111|0.019761|
|10000000|encrypted|3.244914|32.1|56.0|902694368|0.113961|0.137614|
|100000000|plain|26.862727|279.1|495.1|8939425792|0.001282|0.013340|
|100000000|encrypted|29.929540|270.3|467.9|9026728968|0.106480|0.129638|

Windows 10M exact full-value verification: plaintext 1.804299s; encrypted 2.953859s. Insert throughput 4.667M/s plaintext versus 3.081M/s encrypted. Encrypted physical bytes ~0.98% larger. Both exact 10M records verified.

Windows 100M exact full-value verification: plaintext 20.472934s; encrypted 31.602914s. Insert throughput 3,722,630.22/s plaintext vs 3,341,180.63/s encrypted; same 64B values, one sorted durable bulk commit, 4KiB pages, 10,000 random reads, same hardware, OS cache not explicitly flushed, one run per mode. Lookup P50/max 46.3/1812.2us plaintext and 56.5/3570.1us encrypted. File storage overhead 87,303,176 bytes (~0.977%); every one of 100,000,000 values verified in each mode. All disposable DBs were removed by the benchmark's temporary directory lifetime. No measured billion-record result. Reproduce with `cargo run --release --locked --offline --example encrypted_bench -- 100000000` (set `CARGO_PROFILE_RELEASE_LTO=false` and `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8` to match).

Actual Windows CLI smoke (standalone built from exact tested source): create encrypted database using password and optional key-file fixture, put/get/check, backup, encrypted restore, get same value. All commands succeeded; plaintext marker absent from both DB files and archive.

These are synthetic results, not general speed guarantees; measured encryption overhead differs by hardware and workload. macOS and actual Android device live encryption, independent cryptographic review, full fault injection/real power-cut tests and anchored anti-replay remain open.

Measurement-media clarification: Linux benchmark examples use std::env::temp_dir() via tempfile, not a pathname explicitly pinned to /workspace. The ext4 /workspace description is host context, not proof of the actual temporary benchmark media; that earlier run did not separately record the temp filesystem. The current later Linux text benchmark confirms TMPDIR=/tmp on tmpfs. These prior Linux times are synthetic local-temp-file measurements, not evidence of NVMe or persistent disk durability. Windows physical NVMe results are separately reported.
