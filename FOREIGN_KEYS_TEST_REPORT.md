# Foreign key and packed numeric posting checkpoint (0.4.0, development)

Linux x86_64 cloud VM, AMD EPYC 9V74 80-Core Processor reported by guest; guest MemTotal 10,206,448 KiB; /tmp tmpfs approximately 4.9 GiB. Rust 1.90.0 offline locked, release, server feature, LTO=false, codegen-units=8. Synthetic encrypted 4 KiB page databases, 1025 parent records and child rows with pid = id % 1024. One timing sample at each checkpoint, ordinary cache; tmpfs not physical disk. No cross-machine product claim.

## Correctness and compatibility
- Initial focused foreign key unit, relational FK (2), actual TLS server (5) passed; first exact FK regression 163 passed, 0 failed, 6 intentional crash helpers ignored.
- Separate pre-FK executable built from verified prior source tree 64a3ef164b787d167c338b709213a8964fafd51f: create original data, read with new CLI, add child FK, attempt old CLI direct parent deletion and child SELECT. Both reject unsupported catalog type; SHA-256 unchanged across rejected operations: 530c99401a66b39bec06aa999caf47ae68319d978f38fdb54c430ed0c832d8bb. New engine rel-check exact 2 tables and 2 rows; parent ID 1 still referenced.
- Immediate validation, NULL/defaults, failed multirow atomic rollback, indexed and unindexed RESTRICT, metadata corruption and orphan rows, actual remote denial of dependency existence oracles, packed compaction, encrypted backup/restore/recovery. Additional memo scope/cap test in final suite.
- Final combined FK + packed numeric posting + memo regression: **164 passed, 0 failed, 6 intentionally ignored subprocess crash helpers**. All 5 actual relational TLS tests passed.

## Measurements
| Workload | Exact rows checked | Insert s | Numeric posting index build s | Reverse scan s | Reverse indexed s | Full check s | Physical file bytes |
|---|---:|---:|---:|---:|---:|---:|---:|
| Original numeric posting build, 100k | 100,000 | 3.344977 | 15.870738 | 0.036375 | 0.000134 | 0.276887 | 1,244,762,248 |
| Packed posting only, 100k | 100,000 | 3.242141 | 0.690151 | 0.035731 | 0.000127 | 0.268676 | 8,586,296 |
| Packed posting only, 1M | 1,000,000 | 28.466158 | 11.420624 | 0.245270 | 0.000129 | 34.846942 | 71,747,152 |
| Packed posting + scoped reference memo, 100k | 100,000 | 0.060889 | 0.593928 | 0.025218 | 0.000125 | 0.227230 | 8,586,296 |
| Packed posting + scoped reference memo, 1M | 1,000,000 | 0.345334 | 12.012545 | 0.222366 | 0.000126 | 34.074892 | 71,747,152 |

Original 1M build was stopped at 80% tmpfs usage (4,129,245,872-byte unfinished fixture), not a completed or passed baseline; generated fixture removed. Do not calculate 1M size or speed ratios against incomplete baseline. 100k physical file reduction ~99.31%. Final cumulative max child process RSS 67,164 KiB (includes KDF, insertion, build, verification). Final exact 1M reverse check sampled unreferenced parent 1024 and rolled back the test delete; semantic tests check rejection when referenced. Verified all child IDs/values and index integrity. Parent key distribution permits the per-operation bounded 4096-entry positive reference memo to hit frequently; no generalized speed claim for high cardinality or cold storage. Full 1M verification remains ~34s, a documented optimization target.

Reproduce:
```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --locked --release --features server -- --test-threads=1
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example foreign_keys_bench -- 100000
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example foreign_keys_bench -- 1000000
```

No new physical Android / Apple / Windows verification at this checkpoint. No production declaration or paid CI.
