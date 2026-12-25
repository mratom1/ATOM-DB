# External sort/DISTINCT verification (unreleased 0.4.0)

Linux x86_64 cloud VM with Rust1.90.0; exact parent tree abd807888c842b41990900048e017383d9c7c727. No product or storage format change; independent engine and existing audited XChaCha20-Poly1305 crate. Locked offline dependencies, release LTO=false and codegen-units=8.

Actual baseline focused security/unit 3/3 (0.13s): temporary file ciphertext excludes marker, distinct run identity, exact typed frames, wrong key, ciphertext tag modification, run substitution, sequence replay, final tag, truncation, authenticated final EOF, forced multi-pass exact sorting, cleanup after successful merge, cancellation and disk budget error, deterministic 100,000 typed codec mutations. SQL integration 3/3 (1.99s): actual encrypted 25,000 projected rows exceeding 4 MiB run threshold, exact streamed sort and distinct reference, SQL type/NULL/signed-zero/Unicode/typed bind/EXPLAIN/index path, rejected unsupported syntax and projection amplification, callback failure rolls back earlier INSERT in script. Prior relational TLS 3/3 (26.42s) includes new sort and EXPLAIN AST denial. Final measured optimization deduplicates only DISTINCT tuples in sorted runs and intermediate merges; adds forced multi-pass exact tuple pruning test.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo run --release --locked --offline --features server --example sort_bench -- 100000
cargo run --release --locked --offline --features server --example sort_bench -- 1000000
```

## Actual baseline and optimized benchmark

AMD EPYC 7763 virtualized CPU (9 processors exposed), Linux 6.18.64 x86_64, approx 9.7 GiB guest RAM, VM storage/OS temp area, ordinary cache conditions (no forced cold cache, single samples). Actual encrypted 4096-byte logical pages, single sorted durable load; numeric unique ordering key and 1024 repeated Burmese UTF-8 terms. Reopen, stream and compare every sorted row (ID, numeric, exact text) to independent reference; compare every distinct tuple to reference. Same dataset and query shape before/after pruning. Python parent created a private test TMPDIR and sampled actual spill run files/bytes every 20ms while child ran. The reported observed peaks cover both queries combined and are lower bounds on instantaneous actual peaks; no query-only attribution to DISTINCT. At child exit actual remaining run directories were zero in each case. No plaintext marker in encrypted run test.

| Records | Verified ordered / distinct | Baseline ORDER s | Optimized ORDER s (unchanged algorithm) | Baseline DISTINCT s | Optimized DISTINCT s | Observed DISTINCT speedup |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
|100,000|100,000 / 1,024|2.995659|2.133265|1.296252|0.179671|7.21×|
|1,000,000|1,000,000 / 1,024|40.405861|37.722752|39.913925|3.357826|11.89×|

| Records | Baseline peak sampled run files / bytes | Optimized peak sampled run files / bytes | DB bytes both |
| ---: | ---: | ---: | ---: |
|100,000|10 / 19,368,194|10 / 19,302,710|9,686,472|
|1,000,000|89 / 176,193,896|89 / 176,324,864|96,592,104|

Actual baseline insert .196844/1.513568s; optimized .074163/1.445856s. Total wall baseline 5.593631/83.190373s, optimized 2.937833/43.238127s. Python cumulative maximum child RSS 67,372 KiB in both configurations, includes KDF, insertion and query (not isolated query peak). ORDER BY unchanged algorithm; observed timing difference not attributed to optimization. Both workloads create and clean real encrypted spill files. No claim speedup for high-cardinality DISTINCT, cold-cache/other engines, billion-row sort, distributed sort or new platform runtime. Windows/Android/Apple latest source not yet verified.

## Security regression found and corrected

The first optimized full regression found a genuine directory permission mismatch: default tempfile 3.20 directory creation yielded 0755 on the Linux host; files were correctly 0600 and contents ciphertext, but metadata visibility exceeded intention. The assertion was kept, not relaxed. Corrected creation-time Unix Builder.permissions(0700), avoiding a post-creation chmod race. Windows inherits OS temporary ACL and is not newly validated. Exact corrected-source rerun and benchmarks recorded below.

Corrected-source focused four security tests **4/4** (0.05s), including unchanged Unix mode assertions and exact multi-pass DISTINCT pruning. The prior full regression was stopped by one genuine directory mode failure (28 passed, 1 failed, 2 intentionally ignored in its unit group); do not count that run as passing.

Exact corrected-source benchmark reran independently with sampling of every observed directory/file owner-only mode, concurrently with final full regression (host contention caveat):

| Records | Verified ordered / distinct | ORDER BY s | DISTINCT s | Observed sampled peak run files / bytes | Cleanup |
| ---: | ---: | ---: | ---: | ---: | --- |
|100,000|100,000 / 1,024|2.564548|0.201302|10 / 19,302,710|0 remaining|
|1,000,000|1,000,000 / 1,024|37.654684|5.306516|89 / 176,193,896|0 remaining|

Corrected source insertion .079627/1.014482s, wall 3.418282/45.601985s, cumulative maximum child RSS 67,376 KiB. All sampled Unix directory/file modes owner-only. Identical DB file sizes. On the corrected source, observed DISTINCT baseline-relative speedup 6.44× / 7.52×; pre-permission-fix dedup-only run above separately observed 7.21× / 11.89×. One sample each, ordinary cache and variable VM load, no general speed guarantee or ORDER BY optimization claim.

## Final exact full suite

130 passed, 0 failed, 6 intentional crash-child helpers ignored. Release compilation 5m16s on contended VM. Final 4/4 spill security unit tests in full suite, 3/3 SQL sort tests (2.35s), 3/3 relational TLS (15.07s) including remote denial. All preceding transaction, storage, index, encryption, recovery, rollback, journal, FFI, analytic, join, raw TLS and seeded properties passed. No hidden failed result; the earlier genuine permission regression is separately documented above and fixed.
