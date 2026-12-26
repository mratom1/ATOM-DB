# UUID storage, query and SDK checkpoint

Linux cloud VM AMD EPYC 9V74, encrypted 4096-byte pages, tmpfs, Rust 1.90.0 locked release with server, LTO=false/codegen-units=8. Deterministic bijective synthetic 128-bit distinct values (not claimed random UUIDs), unique single-UUID exact hash index. 32 equivalent point queries at each scale, all exact; P95 sample nearest rank, ordinary warm cache. One run each. Full row/value and index verification. No physical disk or general workload claims.

| Exact rows | Insert s | Index build s | Scan P95 ms | Indexed P95 ms | Full check s | Before bytes | After bytes |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 100,000 | .040998 | 2.441032 | 38.991670 | .079109 | .372341 | 5,029,336 | 11,754,472 |
| 1,000,000 | .329609 | 27.452794 | 607.841176 | .132669 | 28.553063 | 50,057,968 | 117,383,776 |

Cumulative max child process RSS 67,252 KiB including KDF, setup, index, lookup and verify. Larger UUID secondary index payload costs storage; timing does not imply general application throughput. All exact queries and records checked.

Focused UUID 2, C ABI 5, actual relational TLS 8 tests passed; standalone compiled C client `cc -Wall -Wextra -Werror` dynamically linked native library and **C ABI smoke passed**, including old function rejecting UUID binds/results and v2 exact bytes. Strict canonical text, nil/max, invalid UUID text/typed mismatch, DEFAULT/CHECK, standalone unique/nonunique and composite exact index, covering/partial, ORDER/DISTINCT/GROUP/MIN/MAX, encrypted spill, backup/compaction/selected recovery, TLS fixed typed values and ACL actual checks. Prior exact DROP checkpoint executable (tree fd4f052b1724ba520977ba9bae2fa28186278dc3) created old table/new CLI read it and appended UUID table; old CLI UUID SELECT and catalog create reject unknown type with unchanged SHA-256 a671e6d1bf508996d10f760d14eedf97323b986a7ebd09447d469e266895bf9d; new CLI verifies legacy + UUID exact two tables/two rows. Final combined Linux suite **180 passed, 0 failed, 6 intentionally ignored crash helpers**; actual TLS 8/8 and forced UUID hash collision unit passed. Java/Dart/Android wrapper and smoke source updated; runtime not verified following cloud reset (official JDK download timed out). No latest Apple/Windows/mobile runtime claim.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --locked --release --features server -- --test-threads=1
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example uuid_bench -- 1000000
```
