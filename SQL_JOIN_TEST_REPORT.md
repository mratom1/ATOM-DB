# Bounded indexed JOIN verification

Linux x86_64 cloud VM, Rust 1.90.0, exact parent tree dc942586a6c8fd2b3a7f6a1a450f21faae39ade3. No version or storage format change. Existing independent engine only. Release LTO disabled, 8 codegen units, locked offline. Actual baseline focused 4/4 join integration in 2.20s; existing relational TLS integration 3/3 in 15.44s, including explicit cross-table JOIN and EXPLAIN denial on remote surface. Actual encrypted duplicate reference, NULL, negative/missing, u64 max identifiers, Burmese UTF-8, typed binds, asc/limit, unsupported forms and atomic rollback. 8 x 3 MiB payloads across byte-budget rollover verify no drops, duplicate projection memory amplification rejected. Final bounded per-query right lookup cache adds explicit stale hits/misses regression across UPDATE/INSERT/DELETE.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo run --release --locked --offline --features server --example join_bench -- 100000
cargo run --release --locked --offline --features server --example join_bench -- 1000000
```

## Measured optimization

AMD EPYC 7763 virtualized CPU (9 processors exposed), Linux 6.18.64 x86_64, approximately 9.7 GiB guest RAM, VM storage. Ordinary cache behavior, no cold cache forcing, one sample per configuration. Encrypted 4096-byte pages, one sorted committed load, left u64 nullable reference and right Burmese text label; 1,024 right rows, deliberately NULL and absent left references. Stream all joined rows, compare each id, right id and exact UTF-8 text against independent reference; no collecting full results. First run used actual primary B+ lookups per eligible row. Measured bottleneck prompted bounded query-local memoization of exact fetched right rows/misses (max 1,024 entries and 8 MiB conservative accounting), discarded at statement end. Same workload and both configurations retain actual B+ lookup path.

| Left records | Exact verified matches | Baseline join+verify s | Cached join+verify s | Observed speedup | Physical bytes (both) |
| ---: | ---: | ---: | ---: | ---: | ---: |
|100,000|90,617|1.574720|0.278245|5.66×|4,251,768|
|1,000,000|906,178|17.236883|1.311762|13.14×|41,624,664|

Baseline insertion 0.036391/0.746703s; cached insertion 0.051159/0.474239s. Benchmark total wall baseline 2.328272/18.596206s, optimized 1.177452/2.978339s. Python cumulative peak child RSS baseline 67,228 KiB, optimized 67,216 KiB (includes Argon2, insertion and reads, not isolated query memory). No competitor comparison, no extrapolation to high-cardinality cache-miss workload, no full join optimizer or public server deployment claim. No new Windows, Android or Apple runtime testing.

## Final optimized full regression

123 passed, 0 failed, 6 intentional crash-child helpers ignored. Final join group 5/5 in 2.35s; relational TLS 3/3 in 19.82s including remote join denial. Full release compilation 3m04s; all earlier numerical, text, encryption, security, recovery, transactions, raw TLS and seeded tests passed. Baseline full run was deliberately interrupted after the measured optimization; only the complete optimized exact-source full run is claimed.
