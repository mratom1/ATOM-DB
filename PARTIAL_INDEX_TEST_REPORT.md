# Partial numeric predicate index verification

Linux x86_64 cloud VM Rust1.90.0; exact parent tree 7c73b9c79a285f2e2a8161a4a982537b4e29fcc6. Locked offline dependencies, release LTO=false/codegen units8. Product remains unreleased 0.4.0. New ATCAT007 per-table descriptor only while partial index present.

Focused actual 1/1 unit (.05s): 100,000 seeded mixed ATCAT007 descriptor mutations with canonical valid decode/re-encode, deliberately valid-CRC partial unique index member redirected to an ineligible row; exact scan and full check reject. Four integration tests 4/4 (5.62s): conservative exact predicate implication and residual filters, full index coexistence/fallback, conditional UNIQUE allows ineligible duplicate values, eligibility update in/out and atomic rollback, NULL/nonmatching, signed-zero canonical predicate and blob/text exact bounds, encrypted full backup/restore/compaction/selected generation recovery. Real relational TLS 3/3 (14.44s) with already permitted single numeric equality using same-column proven partial predicate, fallback for different key, compound AST and DDL deny.

Two actual executable compatibility smoke: previous sorted-build binary creates ATCAT006 composite-bearing file, new binary checks it and adds partial ATCAT007; prior binary rel-check rejects catalog type, source SHA unchanged. New binary explicitly drops partial, prior binary checks canonical ATCAT006 and both original rows again. Older writers must not write ATCAT007-bearing files.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo run --release --locked --offline --features server --example partial_index_bench -- 100000
cargo run --release --locked --offline --features server --example partial_index_bench -- 1000000
```

## Actual partial/full comparison

AMD EPYC 7763 cloud VM, 9 exposed CPUs, approx 9.7GiB guest RAM, Linux 6.18.64, **tmpfs** not physical disk durability evidence. Encrypted 4KiB pages, one sorted commit, numeric unique key and Boolean active (10% eligible), build partial index first, full index second on same database, reopen and complete mapping integrity check. Actual 64 each: eligible partial lookup, full lookup for distinct ineligible key, and implied partial filter excluding that key; exact 192 queries. One sample each, ordinary cache, physical deltas include COW pages/catalog, not isolated packed-size metric.

| Rows | Eligible | Partial build s | Full build s | Partial delta bytes | Full delta bytes | Partial / full P95 µs |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
|100,000|10,000|0.161069|1.467291|653,488|6,518,336|186.520 / 106.811|
|1,000,000|100,000|2.148476|15.989533|6,518,336|65,224,720|268.134 / 461.717|

1M: ~90.0% lower partial index physical increment for this 10% eligible subset, build 7.44× faster than full. 100k build ~9.11× faster; partial P95 slower due to workload/cache/compound predicate differences (not equivalent query microbenchmark). Do not assume latency gain. Actual before bytes 4,446,160/44,201,392; after partial 5,099,648/50,719,728; after full 11,617,984/115,944,448. Insert .036667/.375154s, full integrity check .249968/2.647308s, wall3.040315/21.988497s. Python cumulative peak child RSS83,488/87,492KiB includes Argon2, insertion and both index builds. Actual plan PARTIAL UNIQUE B+ EQUALITY LOOKUP ix_partial. No billion-row, competitor, arbitrary predicate, new Windows/Android/Apple runtime or production claim.

## Final exact full regression

143 passed, 0 failed, six intentional crash-child helpers ignored. All four partial tests, semantic descriptor fuzz/corruption, exact planner, old storage/index, encrypted lifecycle, SQL analytics/join/sort, SDK FFI, transaction/security and actual TLS tests passed on exact final source.
