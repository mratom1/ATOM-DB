# Actual covering numeric UNIQUE index verification

Linux x86_64 Rust1.90.0, exact parent tree 25065b9f5ef2efc94909447582d46072d21d596b. Locked offline release, LTO=false/codegen units8. Product version unreleased 0.4.0; ATCAT008 per-table descriptor only for covering files.

Actual focused 1/1 unit (.06s): 100,000 seeded new catalog mutations with valid canonical decode/re-encode, strict typed/truncated covering payload rejection, deliberately valid CRC but semantically forged INCLUDE payload rejected by exact integrity check. Three actual integration tests 3/3 (4.38s): exact typed covering projection and regular fallback, NULL/BLOB/Unicode/u64 max, same-key INCLUDE update, key change/delete/reuse, atomic rollback, oversized payload/duplicate projection rejection, encrypted backup/restore/compaction and selected-generation recovery. Real TLS 4/4 (16.01s) including actual authorized same-table covering query, unauthorized other-table and EXPLAIN denied, remote CREATE INCLUDE denied. Covering read is intentionally index-only (catalog/schema checked, no table row fetch); exact checker verifies payload against source table. Plain valid-CRC hostile forgery is not cryptographically protected.

Actual two executable compatibility smoke: old ATCAT007 partial file checked by new binary, adds ATCAT008 covering descriptor and correct Burmese index-only select, old rel-check rejects descriptor with source SHA unchanged; explicit DROP covering returns canonical ATCAT007 and old verifies both rows. Old writers unsupported for ATCAT008 even if initial open succeeds.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo run --release --locked --offline --features server --example covering_index_bench -- 100000
cargo run --release --locked --offline --features server --example covering_index_bench -- 1000000
```

## Actual same-query index-only comparison

AMD EPYC 7763 VM, 9 exposed CPUs, approx 9.7GiB guest RAM, Linux 6.18.64, **tmpfs** not physical disk/durability proof. Encrypted 4KiB pages, sorted insert, numeric unique key plus Myanmar TEXT, Boolean, and extra unprojected TEXT. Initially normal numeric unique index; reopen to reset engine cache, execute 128 seeded query IDs for SELECT id,n,word,active WHERE n=?, exact result. Add covering same numeric key INCLUDE(word,active); reopen similarly, same 128 queries and exact reference. Cache-counter delta actual logical page requests (hits + misses, not physical disk reads), catalog overhead included. Single samples, OS cache uncontrolled. Full integrity afterward validates every included mapping.

| Rows | Exact queries each | Full vs cover logical page requests | Full P50/P95 µs | Cover P50/P95 µs |
| ---: | ---: | ---: | ---: | ---: |
|100,000|128|768 / 384|55.615 / 291.528|40.756 / 93.296|
|1,000,000|128|768 / 512|77.917 / 964.231|58.750 / 468.860|

Actual plans UNIQUE B+ TREE LOOKUP ix_full and COVERING UNIQUE B+ INDEX-ONLY EQUALITY LOOKUP ix_cover. Logical page requests reduced 50%/33.33%; observed lookup latency lower, not generalized. Covering duplicates selected data, so larger file and write amplification tradeoff.

| Rows | Pre bytes | After full index | After additional covering index | Full / cover build s | Check s |
| ---: | ---: | ---: | ---: | ---: | ---: |
|100,000|14,860,608|21,378,944|35,763,952|2.234783 / 2.061712|.895442|
|1,000,000|153,263,576|218,488,296|367,065,824|22.069829 / 16.169113|9.639649|

Actual insert .100964/2.278147s, total wall6.634135/51.854040s, cumulative child peak RSS88,760/89,744KiB includes KDF, builds and tests. 1M additional covering physical increment 148,577,528 bytes. No new Windows/Android/Apple runtime, full optimizer, general schema migration, billion records or competitor claim.

## Final exact full regression

148 passed, 0 failed, six intentional crash-child helpers ignored. Final covering three integration tests in 6.04s and four relational TLS tests in 21.98s; semantic corruption and 100k ATCAT008 mutation unit passed. All prior index, sort, join, aggregate, security, recovery, transaction, storage, FFI and network tests passed.
