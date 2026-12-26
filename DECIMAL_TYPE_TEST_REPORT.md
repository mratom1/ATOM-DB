# Exact decimal development checkpoint — measured and executed tests

Linux cloud VM AMD EPYC 9V74, Rust 1.90.0, offline release with server, LTO=false/codegen-units=8, encrypted 4096-byte pages, tmpfs not physical drive. Synthetic distinct exact values id + .01, one unique equality hash index, 32 equivalent point queries per dataset, exact range count, exact SUM and AVG compared against independent closed-form integer coefficient, exact all rows/index verification. One final sample per scale, ordinary cache.

| Exact rows | Insert s | Build s | Scan P95 ms | Index P95 ms | Range scan s | Exact SUM+AVG s | Full check s | After bytes |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
|100,000|.028671|1.846931|37.042536|.159090|.038199|.034045|.381644|11,878,552|
|1,000,000|.473696|27.143755|603.029533|.308073|.351271|.428621|27.204644|118,616,304|

Before index 5,153,416/51,290,496 bytes, cumulative process peak RSS 67,332 KiB including KDF and all work. Earlier pre-aggregate-change 1M measured scan682.387479ms/index.199190ms, final repeat .308073ms; no generic latency claim. Exact SUM for 1M values is 499999510000, AVG 499999.51 (reference formula). Repeating averages and unrepresentable precision explicitly rejected.

Actual focused C ABI6, TLS9, Decimal SQL/lifecycle2 tests passed in pre-arithmetic implementation; standalone C client recompiled with -Wall -Wextra -Werror and dynamically linked, **C ABI smoke passed** after aggregate work. Exact arithmetic unit and existing analytics focused tests passed after adding decimal accumulator. Seeded 100k exact comparator cases matched independent zero-padded digit reference; canonical malformed wire, signed extremes, wide intermediate cancellation, exact terminating and rejected repeating AVG tests. Encrypted sort spill 60k values, existing index/cover/composite/partial, SQL DEFAULT/CHECK/range, typed bind rejection, backup/compact/explicit selected recovery. Prior exact UUID source (tree 6684bedfbc9e07f8c1221fb8855bce045287339a) executable created legacy UUID, new CLI read it and added decimal table; previous CLI decimal read/catalog create rejected unknown type and preserved SHA-256 3c4fa9d81ac7781be9ddc66942d99b8f0e53405bd2e4a24c4ce0602568b9da26; new CLI exact 12345678901234567890.123456789, integrity 2 tables/2 records. Final combined Linux suite **188 passed, 0 failed, 6 intentional crash helpers**, including actual TLS9/9, exact arithmetic, canonical comparator and forced decimal hash collision. Updated Java/Dart wrappers and smoke source, newest wrapper runtime not tested.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --locked --release --features server -- --test-threads=1
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example decimal_bench -- 1000000
```
