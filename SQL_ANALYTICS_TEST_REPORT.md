# Bounded SQL analytics verification

Linux x86_64 cloud VM, Rust 1.90.0, locked offline dependencies, release LTO disabled and 8 codegen units. Exact parent tree d24a43057b6b83966cb69d827c25a89d605f55a1. No external database engine, storage format or version change.

Actual focused tests:

- 4/4 analytics in 1.23 seconds: exact signed/unsigned/real aggregates, text extrema, NULL/empty/global/group semantics, overflow and invalid type rejection, typed prepared WHERE/HAVING/LIMIT, sorted group output, text index plan, high cardinality memory budget rejection (60,000 groups), oversized retained value rejection, and atomic script rollback.
- 3/3 existing relational TLS tests in 18.07 seconds, including explicit new aggregate/group AST denial. Existing legacy remote SELECT authorization still passes.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo run --release --locked --offline --features server --example analytics_bench -- 100000
cargo run --release --locked --offline --features server --example analytics_bench -- 1000000
```

## Benchmarks

AMD EPYC 7763 virtualized CPU (9 processors exposed), Linux 6.18.64 x86_64, 9.7 GiB guest RAM, ordinary VM storage, no forced cold-cache. Encrypted COW, 4096 logical byte pages, one sorted insertion commit, synthetic u64 group and i64 value columns, 64 groups. Reopen with exact credentials, execute one GROUP BY query with COUNT/SUM/AVG/MIN/MAX and one global streamed COUNT/SUM/MIN/MAX. Compare every aggregate to independent exact reference computed from input, all 64 groups and total record count. Single sample each, alongside compilation of the full regression suite; not an isolated throughput comparison.

| Records | Insert s | Group aggregate s | Global aggregate s | Physical bytes |
| ---: | ---: | ---: | ---: | ---: |
| 100,000 | 0.264532 | 0.049152 | 0.084501 | 5,153,416 |
| 1,000,000 | 3.098789 | 1.867041 | 1.491406 | 51,290,496 |

Both verified exact reference values and exited successfully. Python resource timing cumulative maximum child RSS over both processes 67,148 KiB including Argon2, insertion and queries (not query-only peak). Total wall times including KDF, setup, reference validation and cleanup: 4.787878s and 9.732703s. No competitor comparison, repeated/cold-cache runs, multi-billion record analytics, distributed analytics or OS platform runtime parity claimed. No new Windows/Android/Apple runtime verification.

## Final regression

118 passed, 0 failed, 6 intentional crash-child helpers ignored. Full release compilation 76 seconds. All earlier storage, prepared, index, raw/relational TLS, SDK FFI, security, recovery, snapshot and seeded property tests passed on exact final source.
