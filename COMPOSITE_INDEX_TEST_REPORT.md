# Composite hash equality verification

Linux x86_64 cloud VM, Rust 1.90.0, locked offline release LTO=false / codegen-units 8. Exact parent tree db22a2d1898b2821bd529f9b982a9662f30a4f84. New ATCAT006 per-table descriptor; no product version bump, no external database engine.

Actual focused unit 1/1 (1.96s): deliberately forced test-only 8-bit tuple routing collision; exact unique/nonunique lookup, collision false positives excluded, same-hash updates and exact UNIQUE rollback, encrypted packed copy exact. Three actual integration tests 3/3 (5.58s): all scalar types including UTF-8/blob/signed zero, full u64 IDs, typed prepared conjunctions, residual predicates/conflicting duplicates, NULL semantics, unique ambiguity-resistant tuple framing, failed creation/atomic DML, single-column index coexistence, reopen/drop/rebuild, exact encrypted backup/restore/compaction/selected-generation recovery. Existing relational TLS 3/3 (17.86s) including deliberate remote AND/EXPLAIN denial. Additional semantic corruption descriptor test (invalid duplicate/out-of-range components, valid-CRC bucket redirected to nonexistent row) and seeded 100k ATCAT006 descriptor mutations are in the final full suite.

Actual two-executable compatibility smoke: older exact external-sort CLI created relational DB with numeric/text indexes; new CLI checked both rows, added composite UNIQUE index and selected expected ID 2 by full equality conjunction. Older CLI rel-check rejected unknown ATCAT006 with catalog type error; source SHA256 unchanged. New CLI explicitly dropped composite, older CLI checked same canonical legacy descriptor and both rows again. Do not run older writers against composite-bearing files; this is not an old-writer migration claim.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo run --release --locked --offline --features server --example composite_index_bench -- 100000
cargo run --release --locked --offline --features server --example composite_index_bench -- 1000000
```

## Actual benchmark

AMD EPYC 7763 cloud x86_64, 9 processors exposed, approx 9.7 GiB guest RAM, Linux 6.18.64, **tmpfs** temp storage (not physical disk/durability evidence). Encrypted 4KiB pages, sorted committed insertion, synthetic Myanmar UTF-8 word (1,024 recurring labels) plus unsigned sequence, unique exact two-column combinations. One sample per size, ordinary cache, build composite UNIQUE hash route, reopen and full integrity check, compare 32 seeded composite SQL prepared queries against direct forced scan and exact reference ID. Both sizes verified every mapping.

| Rows | Insert s | Index build s | Full check s | Scan P50/P95 µs | Composite P50/P95 µs | Pre physical bytes | Indexed physical bytes |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
|100,000|0.139534|5.505158|0.682718|30,893.476 / 178,325.192|104.606 / 1,580.449|8,503,576|13,309,608|
|1,000,000|1.529894|118.674541|39.527200|353,666.453 / 695,566.036|230.022 / 995.239|84,771,416|2,867,964,400|

Actual total wall 9.215382s/172.824703s, cumulative maximum child RSS 77,708/84,044 KiB (includes Argon2, insertion/index/check/queries, not isolated peak). Plan COMPOSITE HASH B+ EQUALITY LOOKUP ix_tuple. Serious measured COW random hash build amplification at 1M (~33.8× file size vs pre-index), index builder optimization required; not a production-ready build performance claim. No billion-row/comparative DB, cold cache or new Windows/Android/Apple runtime verification.

## Final exact full suite

136 passed, 0 failed, six intentional crash-child helpers ignored. Release compilation 3m11s. All new forced composite collision, descriptor semantic corruption, 100,000 ATCAT006 mutation and three lifecycle tests passed; final composite integration 3/3 in 5.53s, relational TLS 3/3 in 14.61s. Earlier storage/index/SQL/crypto/transaction/backup/recovery/SDK/TLS/sort tests all passed on exact source.
