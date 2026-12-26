# JSON types and monotonic numeric unique build — actual tests and benchmark

Linux cloud VM AMD EPYC 9V74, 9.7 GiB guest RAM, Rust 1.90.0,
offline release with server, LTO=false/codegen-units=8, encrypted 4 KiB pages,
tmpfs (not physical disk). Synthetic JSON documents with unique integer field,
Myanmar text and exact long decimal lexeme. 32 exact point queries per dataset,
all stored JSON source bytes checked against generated inputs, complete row and
index integrity. Shared VM had focused tests/compilation overlapping parts of
this benchmark; timings are single observed samples, not isolated cold-cache
or durability measurements.

| Records | Insert s | Build s | Scan P95 ms | Index P95 ms | Integrity s | Before bytes | After bytes |
|---:|---:|---:|---:|---:|---:|---:|---:|
|100,000|.088083|2.550075|102.309404|.147732|.590704|11,862,008|18,587,144|
|1,000,000|1.399755|24.379147|1185.481593|1.720469|30.932847|118,632,848|185,958,656|

Peak cumulative process RSS 67,316 KiB; 1M all exact. Syntax parser tests
validate strict punctuation, valid Myanmar UTF-8, surrogate pairing,
high-precision number spellings, duplicate key preservation,
1 MiB/128-container limits; 20,000 seeded malformed-input cases exercise
panic-free validation. Independent Python JSON reference corpus (tools/json_reference.py) retained 5,000 generated valid inputs byte-for-byte and rejected all 5,000 trailing-garbage mutations. Exact bytes, SQL NULL versus JSON null, equality and
collision-safe unique/composite index, constraints, malformed typed binds,
encrypted sorting, compaction/backup/restore checked.

Monotonic ordered unique preflight + direct packed build on earlier temporal
workload:
| Records | Previous packed build s | Direct path build s | Physical final bytes | Scan P95 ms | Index P95 ms | Exact indexed range s |
|---:|---:|---:|---:|---:|---:|---:|
|100,000|.750167|.078067|8,925,448|51.021121|.333482|.000230|
|1,000,000|13.370712|1.205256|88,845,376|682.760390|.386562|.000352|

File sizes identical to packed predecessor; full record and index checks passed,
cumulative RSS 67,192 KiB. Source key monotonicity is checked before writing
any index page; unsorted keys fall back to authenticated bounded sort. Unique
test spans 8,192 rows and cross-batch duplicates in ascending and unsorted
covering paths, duplicate failure leaves generation unchanged. Not a claim of
the same speed on arbitrary unsorted data. Baselines from
TEMPORAL_TYPE_TEST_REPORT.md; measurements use the same synthetic workload but
ordinary scheduling variance.

Final full Linux regression: **201 passed, 0 failed, 6 intentional crash helper tests ignored**. Focused Linux tests: 8 native FFI, 2 JSON integration, 11 real relational TLS,
4 unique index = 25 passed, 0 failed. Actual separate dynamically linked C SDK
smoke with -Wall -Wextra -Werror passed. Updated Java/JNI/Dart wrapper code and
smoke source; newest wrapper runtimes not executed.

Exact preceding temporal executable created legacy timestamp database; current
CLI retained its negative-epoch timestamp and added JSON source
`{"x":12345678901234567890.00}`. Old executable correctly rejects unfamiliar
JSON type on read/catalog mutation; unchanged SHA-256
863c47ab652f2b35bf94971a886aa2e6d895bdb5dbab266752cafad39d8bae67.
Current CLI verified 2 tables / 2 records. No existing user data changed.

Reproduction:
```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --locked --release --features server -- --test-threads=1
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example json_bench -- 1000000
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example temporal_bench -- 1000000
```
