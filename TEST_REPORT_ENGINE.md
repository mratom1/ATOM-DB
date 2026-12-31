# Engine and SQL verification reports

Historical reports below retain their actual versions and measured/tested outcomes. The stable 0.4.2 [release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2) used exact source `616673b` and all 13 release workflows / 36 jobs passed; see [current feature matrix](CURRENT_FEATURE_MATRIX.md). The historical reports below retain their actual original version/scope; these release gates are not a universal production claim.

Consolidated from the original engineering documents. Detailed evidence, commands and historic scope remain below; current release status is in [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md) and [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md).

## Contents

- [Auto Id Test Report](#doc-auto-id-test-report)
- [Composite Index Test Report](#doc-composite-index-test-report)
- [Constraints Test Report](#doc-constraints-test-report)
- [Covering Index Test Report](#doc-covering-index-test-report)
- [Decimal Type Test Report](#doc-decimal-type-test-report)
- [Foreign Keys Test Report](#doc-foreign-keys-test-report)
- [Fulltext Index Test Report](#doc-fulltext-index-test-report)
- [Hash Index Bulk Build Test Report](#doc-hash-index-bulk-build-test-report)
- [Json Type Test Report](#doc-json-type-test-report)
- [Nonunique Index Test Report](#doc-nonunique-index-test-report)
- [Partial Index Test Report](#doc-partial-index-test-report)
- [Repository Audit](#doc-repository-audit)
- [Savepoint Test Report](#doc-savepoint-test-report)
- [Schema Add Column Test Report](#doc-schema-add-column-test-report)
- [Schema Drop Test Report](#doc-schema-drop-test-report)
- [Schema Rename Test Report](#doc-schema-rename-test-report)
- [Sql Analytics Test Report](#doc-sql-analytics-test-report)
- [Sql External Sort Test Report](#doc-sql-external-sort-test-report)
- [Sql Join Test Report](#doc-sql-join-test-report)
- [Temporal Type Test Report](#doc-temporal-type-test-report)
- [Text Index Test Report](#doc-text-index-test-report)
- [Unique Index Test Report](#doc-unique-index-test-report)
- [Uuid Type Test Report](#doc-uuid-type-test-report)


---

<a id="doc-auto-id-test-report"></a>
## Auto Id Test Report

### Durable auto ID development checkpoint: actual measurements

Linux cloud VM AMD EPYC 9V74, Rust 1.90.0, offline release with optional
server, LTO=false/codegen-units=8; encrypted 4 KiB pages on tmpfs. No physical
drive durability or general throughput claim. Synthetic single unsigned
8-byte value, generated primary key; all assigned IDs/values and full
integrity verified. Two modes: native sorted generated bulk in one durable
transaction on an empty nonindexed row tree; SQL automatic ID INSERT in
1,000-row prepared statement transactions. Distinct durability batch
workloads, not a fair SQL-vs-native database comparison.

| Mode | Exact rows | Insert s | Full row + integrity s | DB bytes |
|---|---:|---:|---:|---:|
|Native sorted generated bulk|100,000|.036026|.057723|4,222,816|
|SQL 1,000-row transactions|100,000|1.001872|.069051|9,947,040|
|Native sorted generated bulk|1,000,000|.342438|.482926|41,972,088|
|SQL 1,000-row transactions|1,000,000|11.516691|.773413|99,867,816|

Cumulative process peak RSS 69,148 KiB (100k workload), 74,240 KiB (1M).
Reopened every dataset, deleted largest assigned ID, inserted again and
checked the next ID was exactly 100001 / 1000001 with data integrity intact.

Focused regression: 4 passed, 0 failed. Covers opt-in/ordinary tables,
DEFAULT/omitted primary IDs, explicit high IDs, duplicate/constraint rollback,
indexed writes, rename and column addition, delete and sequence persistence,
u64::MAX exhaustion, native explicit and generated bulk,
FK checks/atomicity, encrypted reopen/compaction/backup/restore/recovery.
Separate semantic watermark corruption test passed: truncated descriptor
rejected, lowered watermark with real valid checksummed data detected both by
integrity check and lookup; auto write fails rather than silently repairing
corrupted sequence. The generated bulk initially rejected an emptied row tree
with an empty physical root; fixed by checking no reachable rows, clearing
the root only in transactional metadata and preserving old snapshots.
All corrected focused tests passed. The first expanded TLS regression fixture expected a single-table serialized ACL and failed when the new test intentionally configured two; corrected the fixture assertion to require both sorted names. Actual TLS generated IDs, atomic rollback and permissions test then passed. Final full Linux rerun: **207 passed, 0 failed, 6 intentional crash helpers ignored**; all 12 relational TLS tests passed.

Exact preceding JSON CLI created legacy JSON table and current CLI retained
`{"x":12345678901234567890.00}`, added auto table, deleted ID2 and generated
ID3. Prior engine rejected new catalog read/write and left the file SHA-256
8d69514cf004abd5236869b9044b4660c1729ab1c060e781e112a5f73ae6b343 unchanged.
New engine verified 2 tables, 3 records. Separate dynamically linked native
C smoke compiled with -Wall -Wextra -Werror and verified generated ID3:
C ABI smoke passed. No user database modified.

Reproduction:
```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --locked --release --features server -- --test-threads=1
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example auto_id_bench -- 1000000
```


---

<a id="doc-composite-index-test-report"></a>
## Composite Index Test Report

### Composite hash equality verification

Linux x86_64 cloud VM, Rust 1.90.0, locked offline release LTO=false / codegen-units 8. Exact parent tree db22a2d1898b2821bd529f9b982a9662f30a4f84. New ATCAT006 per-table descriptor; no product version bump, no external database engine.

Actual focused unit 1/1 (1.96s): deliberately forced test-only 8-bit tuple routing collision; exact unique/nonunique lookup, collision false positives excluded, same-hash updates and exact UNIQUE rollback, encrypted packed copy exact. Three actual integration tests 3/3 (5.58s): all scalar types including UTF-8/blob/signed zero, full u64 IDs, typed prepared conjunctions, residual predicates/conflicting duplicates, NULL semantics, unique ambiguity-resistant tuple framing, failed creation/atomic DML, single-column index coexistence, reopen/drop/rebuild, exact encrypted backup/restore/compaction/selected-generation recovery. Existing relational TLS 3/3 (17.86s) including deliberate remote AND/EXPLAIN denial. Additional semantic corruption descriptor test (invalid duplicate/out-of-range components, valid-CRC bucket redirected to nonexistent row) and seeded 100k ATCAT006 descriptor mutations are in the final full suite.

Actual two-executable compatibility smoke: older exact external-sort CLI created relational DB with numeric/text indexes; new CLI checked both rows, added composite UNIQUE index and selected expected ID 2 by full equality conjunction. Older CLI rel-check rejected unknown ATCAT006 with catalog type error; source SHA256 unchanged. New CLI explicitly dropped composite, older CLI checked same canonical legacy descriptor and both rows again. Do not run older writers against composite-bearing files; this is not an old-writer migration claim.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo run --release --locked --offline --features server --example composite_index_bench -- 100000
cargo run --release --locked --offline --features server --example composite_index_bench -- 1000000
```

#### Actual benchmark

AMD EPYC 7763 cloud x86_64, 9 processors exposed, approx 9.7 GiB guest RAM, Linux 6.18.64, **tmpfs** temp storage (not physical disk/durability evidence). Encrypted 4KiB pages, sorted committed insertion, synthetic Myanmar UTF-8 word (1,024 recurring labels) plus unsigned sequence, unique exact two-column combinations. One sample per size, ordinary cache, build composite UNIQUE hash route, reopen and full integrity check, compare 32 seeded composite SQL prepared queries against direct forced scan and exact reference ID. Both sizes verified every mapping.

| Rows | Insert s | Index build s | Full check s | Scan P50/P95 µs | Composite P50/P95 µs | Pre physical bytes | Indexed physical bytes |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
|100,000|0.139534|5.505158|0.682718|30,893.476 / 178,325.192|104.606 / 1,580.449|8,503,576|13,309,608|
|1,000,000|1.529894|118.674541|39.527200|353,666.453 / 695,566.036|230.022 / 995.239|84,771,416|2,867,964,400|

Actual total wall 9.215382s/172.824703s, cumulative maximum child RSS 77,708/84,044 KiB (includes Argon2, insertion/index/check/queries, not isolated peak). Plan COMPOSITE HASH B+ EQUALITY LOOKUP ix_tuple. Serious measured COW random hash build amplification at 1M (~33.8× file size vs pre-index), index builder optimization required; not a production-ready build performance claim. No billion-row/comparative DB, cold cache or new Windows/Android/Apple runtime verification.

#### Final exact full suite

136 passed, 0 failed, six intentional crash-child helpers ignored. Release compilation 3m11s. All new forced composite collision, descriptor semantic corruption, 100,000 ATCAT006 mutation and three lifecycle tests passed; final composite integration 3/3 in 5.53s, relational TLS 3/3 in 14.61s. Earlier storage/index/SQL/crypto/transaction/backup/recovery/SDK/TLS/sort tests all passed on exact source.


---

<a id="doc-constraints-test-report"></a>
## Constraints Test Report

### Persistent typed DEFAULT/CHECK checkpoint verification

Based on exact published full-text tree 41aa6145a298af13e5fbdbf4329ece139113173f. Product version remains 0.4.0. Independent Rust engine, no existing database substrate.

#### Executed tests

Rust 1.90.0 Linux x86_64, release, locked/offline, optional server enabled, LTO off and codegen units 8:

```sh
cargo test --release --locked --offline --features server --lib constraints -- --test-threads=1
cargo test --release --locked --offline --features server --test constraints --test ffi --test relational_tls_server -- --test-threads=1
cargo test --release --locked --offline --features server -- --test-threads=1
```

Focused exact unit 1/1 (canonical descriptor, every truncation, 100,000 seeded mutations, nested wrapper rejected, valid-CRC semantic row corruption detected by read and check); three integration tests passed (typed defaults including Myanmar and BLOB, numeric and Boolean checks, explicit/null/default distinction, column-list and typed prepared insert, invalid schema/column/row/expression bounds, mixed batch rollback, direct Rust dense/sparse and sorted bulk, snapshot, indexed updates, reopened constraints, encrypted full backup/restore/compaction/explicit recovery); native C ABI 4/4 passed, including atomic CHECK rejection and correct default output. A previous intermediate concurrent compile linked an outdated library before sparse API addition and failed to compile the new test; exact rebuilt candidate passes that test.

Actual old executable compatibility: previous full-text CLI creates/queries unconstrained ATCAT009 table, new CLI reads and inserts, previous CLI verifies 2 rows. New creates constrained ATCAT010 table with DEFAULT 7, verifies 2 tables/3 rows, SELECT returns 7. Prior CLI rejects catalog type and database SHA-256 unchanged. Old writers must not open constrained descriptors.

#### Reproducible paired benchmark

```sh
cargo build --release --locked --offline --features server --example constraints_bench
target/release/examples/constraints_bench 100000
target/release/examples/constraints_bench 1000000
```

Encrypted 4 KiB pages, sorted bulk one transaction, same typed unsigned ID/number, Myanmar text and Boolean rows with and without three CHECK constraints plus one typed default; reopen and verify all mappings via full integrity check and exact sequential per-row independent reference. Linux sandbox AMD EPYC 7763, nine visible CPUs, ~9.7 GiB reported memory, tmpfs temporary files, no forced cold cache. Initial exact comparison under concurrent compilation confirmed 100k and 1M exact rows each and identical file sizes, but timings varied drastically due competing CPU load; do not interpret those timings as CHECK overhead.


Final repeat after compiler and regression suite completed, same exact binary, two repetitions (host not isolated from all external load):

| Rows | Repeat | Without CHECK insert / verify+scan (s) | With CHECK insert / verify+scan (s) | Physical bytes each |
|---:|---:|---:|---:|---:|
|100,000|1|0.071485 / 0.201092|0.076721 / 0.142804|7,428,216|
|1,000,000|1|0.849251 / 1.474118|1.109205 / 1.154900|75,374,424|
|100,000|2|0.068488 / 0.122553|0.092877 / 0.134657|7,428,216|
|1,000,000|2|0.650839 / 1.132193|0.761493 / 1.501101|75,374,424|

All eight exact database runs checked every row and value, identical physical page counts for these fixtures. CHECK introduced measurable insertion overhead in both 1M paired repeats (~17% to 31%), while verification timings vary; this is not a statistically controlled physical-disk result or an assertion that checks make scans faster.

#### Final regression and continuation

**158 passed, zero failed, six deliberate subprocess crash-helper ignores**, full release with server feature, including all four actual TLS tests. Full codegen took 5m23s on this host; actual tests ran to completion. No new Windows, Android, macOS or iOS runtime result claimed.

Paused at user's direction after this fully verified checkpoint. Next (not started): persistent typed unsigned child-column foreign keys referencing parent primary ID, immediate existence checks and RESTRICT delete, nullable semantics, bounded scan/index reverse verification, cross-table integrity and lifecycle. Remote DML must first authorize referenced parent and referencing child reads as applicable to avoid unauthorized existence disclosing constraint errors. No cascade/deferred/self-FK claims until implemented and tested. Then schema migrations/types and remaining master-spec phases in CURRENT_FEATURE_MATRIX.md.


---

<a id="doc-covering-index-test-report"></a>
## Covering Index Test Report

### Actual covering numeric UNIQUE index verification

Linux x86_64 Rust1.90.0, exact parent tree 25065b9f5ef2efc94909447582d46072d21d596b. Locked offline release, LTO=false/codegen units8. Product version unreleased 0.4.0; ATCAT008 per-table descriptor only for covering files.

Actual focused 1/1 unit (.06s): 100,000 seeded new catalog mutations with valid canonical decode/re-encode, strict typed/truncated covering payload rejection, deliberately valid CRC but semantically forged INCLUDE payload rejected by exact integrity check. Three actual integration tests 3/3 (4.38s): exact typed covering projection and regular fallback, NULL/BLOB/Unicode/u64 max, same-key INCLUDE update, key change/delete/reuse, atomic rollback, oversized payload/duplicate projection rejection, encrypted backup/restore/compaction and selected-generation recovery. Real TLS 4/4 (16.01s) including actual authorized same-table covering query, unauthorized other-table and EXPLAIN denied, remote CREATE INCLUDE denied. Covering read is intentionally index-only (catalog/schema checked, no table row fetch); exact checker verifies payload against source table. Plain valid-CRC hostile forgery is not cryptographically protected.

Actual two executable compatibility smoke: old ATCAT007 partial file checked by new binary, adds ATCAT008 covering descriptor and correct Burmese index-only select, old rel-check rejects descriptor with source SHA unchanged; explicit DROP covering returns canonical ATCAT007 and old verifies both rows. Old writers unsupported for ATCAT008 even if initial open succeeds.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo run --release --locked --offline --features server --example covering_index_bench -- 100000
cargo run --release --locked --offline --features server --example covering_index_bench -- 1000000
```

#### Actual same-query index-only comparison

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

#### Final exact full regression

148 passed, 0 failed, six intentional crash-child helpers ignored. Final covering three integration tests in 6.04s and four relational TLS tests in 21.98s; semantic corruption and 100k ATCAT008 mutation unit passed. All prior index, sort, join, aggregate, security, recovery, transaction, storage, FFI and network tests passed.


---

<a id="doc-decimal-type-test-report"></a>
## Decimal Type Test Report

### Exact decimal development checkpoint — measured and executed tests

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


---

<a id="doc-foreign-keys-test-report"></a>
## Foreign Keys Test Report

### Foreign key and packed numeric posting checkpoint (0.4.0, development)

Linux x86_64 cloud VM, AMD EPYC 9V74 80-Core Processor reported by guest; guest MemTotal 10,206,448 KiB; /tmp tmpfs approximately 4.9 GiB. Rust 1.90.0 offline locked, release, server feature, LTO=false, codegen-units=8. Synthetic encrypted 4 KiB page databases, 1025 parent records and child rows with pid = id % 1024. One timing sample at each checkpoint, ordinary cache; tmpfs not physical disk. No cross-machine product claim.

#### Correctness and compatibility
- Initial focused foreign key unit, relational FK (2), actual TLS server (5) passed; first exact FK regression 163 passed, 0 failed, 6 intentional crash helpers ignored.
- Separate pre-FK executable built from verified prior source tree 64a3ef164b787d167c338b709213a8964fafd51f: create original data, read with new CLI, add child FK, attempt old CLI direct parent deletion and child SELECT. Both reject unsupported catalog type; SHA-256 unchanged across rejected operations: 530c99401a66b39bec06aa999caf47ae68319d978f38fdb54c430ed0c832d8bb. New engine rel-check exact 2 tables and 2 rows; parent ID 1 still referenced.
- Immediate validation, NULL/defaults, failed multirow atomic rollback, indexed and unindexed RESTRICT, metadata corruption and orphan rows, actual remote denial of dependency existence oracles, packed compaction, encrypted backup/restore/recovery. Additional memo scope/cap test in final suite.
- Final combined FK + packed numeric posting + memo regression: **164 passed, 0 failed, 6 intentionally ignored subprocess crash helpers**. All 5 actual relational TLS tests passed.

#### Measurements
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


---

<a id="doc-fulltext-index-test-report"></a>
## Fulltext Index Test Report

### Persistent full-text index verification — ATOM DB 0.4.0

Candidate based on the published covering index tree ffcc8a857b69bcf73967e2ea0bc3215b08491479. Independent Rust engine; no external database. Product version unchanged.

#### Focused tests and compatibility

Rust 1.90.0 Linux x86_64 release, offline locked dependencies, server feature enabled; LTO disabled, codegen units 8. Focused unit 2/2 passed, integration 3/3 passed, actual TLS 4/4 passed. Unit tests force routing collisions (8-bit hash only in unit fixtures, production uses 64 bits), verify exact membership and change/delete under identical route, malformed catalog mutations and corrupt bucket rejection, Unicode delimiters and resource limits. Integration tests cover Myanmar text, composed/decomposed Unicode, emoji, duplicate tokens, NULL, UINT64_MAX row ID, typed parameters, conjunctions, aggregation and DISTINCT, exact-text index coexistence, update/delete/rebuild/drop, invalid token rollback, encrypted full backup/restore/compaction/explicit recovery and bounded 1024-token pair batch rollover. TLS verifies the new MATCH/EXPLAIN/DDL remain denied.

Actual covering binary compatibility fixture: previous engine creates a committed exact-text indexed database; new binary opens and validates, creates full-text index and returns exact Myanmar row; prior binary rejects ATCAT009 with catalog-type error; SHA-256 is unchanged by failed prior read. Explicit new DROP INDEX restores canonical previous descriptor; prior binary validates 1 table/1 row and retrieves exact text.

```sh
cargo test --release --locked --offline --features server --lib fulltext -- --test-threads=1
cargo test --release --locked --offline --features server --test fulltext_index --test relational_tls_server -- --test-threads=1
cargo test --release --locked --offline --features server -- --test-threads=1
```

#### Reproducible encrypted comparison

```sh
cargo build --release --locked --offline --example fulltext_index_bench
target/release/examples/fulltext_index_bench 100000
target/release/examples/fulltext_index_bench 1000000
```

Synthetic 4 KiB authenticated pages, encrypted file, one sorted bulk transaction, each row contains a repeated Myanmar token, unique term and one of 128 category tokens. 16 identical selective prepared queries before/after actual index (nearest-rank P50/P95), all row IDs exact. Hot Myanmar posting streamed by direct API; all IDs checked in order; full integrity checks all row/index mappings. Reopen before indexed sample; no forced cold cache. Linux sandbox AMD EPYC 7763, 9 visible CPU entries, ~9.7 GiB RAM, temporary file on tmpfs, concurrent release compilation. Single run; not controlled physical-disk latency, durability, sustained/concurrent workload, or comparative production benchmark.

| Rows | Insert | Build | Full integrity check | Hot exact streaming | Physical pre → indexed bytes | Unindexed P50/P95 | Indexed P50/P95 |
|---:|---:|---:|---:|---:|---:|---:|---:|
|100,000|0.077059 s|14.526598 s|1.652138 s|0.547549 s|7,850,088 → 28,017,224|200140.585 / 499973.291 µs|103.775 / 215.916 µs|
|1,000,000|0.800047 s|148.652264 s|55.673923 s|7.575453 s|79,717,224 → 287,294,792|2525995.477 / 6859949.187 µs|116.989 / 1050.082 µs|

Actual plan: TABLE SCAN → FULLTEXT TOKEN HASH B+ POSTING LOOKUP ix. Source size amplification includes three distinct tokens/postings per row. Large hot results must still stream/decode matching rows; this benchmark does not imply constant-cost huge result sets. No claim of linguistic tokenization, ranking, production deployment, billion rows or other OS validation for this candidate.

The 1M full-text build and bidirectional integrity check are substantial measured bottlenecks (148.65s / 55.67s); the 287.3 MB indexed file is 3.60× original physical size. Optimize these further using measured profiling; no claim of an efficient ordered vocabulary/phrase search or index build at billion scale.

#### Final exact release suite

153 passed, zero failed, six intentional crash-child helper tests ignored; 38 unit tests (36 pass/2 intentional ignores), full integration and TLS network fixtures all successful. No new claims for Windows, Android, macOS/iOS after the historical platform checkpoints.


---

<a id="doc-hash-index-bulk-build-test-report"></a>
## Hash Index Bulk Build Test Report

### Sorted encrypted hash-index build verification (unreleased 0.4.0)

Exact verified parent composite tree 4a888fb9d94024e5ae8208580f18b51784021ad5. Linux x86_64 Rust1.90 locked offline, release LTO=false/codegen units8. Current source retains ATCAT005/006 format; independent Rust engine, existing XChaCha20-Poly1305 sorter. No product version bump.

Actual focused 8/8: 2 new sorted-build tests (5.68s), 3 composite lifecycle (11.40s), 3 text lifecycle (3.12s). New encrypted 30k source exceeds 4MiB pair run, 9k hot identical references span 1024-ID chunks; exact every hot text/composite row, integrity, delete/update/reindex and reopen. Actual failed 25k encrypted UNIQUE index with duplicate tuple: committed generation unchanged, no published index descriptor, every committed row exact after reopen, every byte of previous committed physical image unchanged. A failed build may leave unreachable tail bytes under existing append-only COW semantics; no whole-file equality claim for arbitrary write failure. Existing forced collision, malformed descriptor, secure sort tamper, backup/compaction/recovery and SQL tests also rerun in full.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo run --release --locked --offline --features server --example composite_index_bench -- 100000
cargo run --release --locked --offline --features server --example composite_index_bench -- 1000000
cargo run --release --locked --offline --features server --example text_index_bench -- 100000
```

#### Measured same-workload optimization

AMD EPYC 7763 Linux 6.18.64 x86_64 VM, 9 exposed CPUs, ~9.7GiB RAM, tmpfs (not physical disk/durability evidence), 4096-byte encrypted pages, ordinary cache, single samples. Same composite benchmark source/data, sorted insert of synthetic UTF-8 label with 1,024 recurring values plus unsigned group ordinal, unique pair. Full mapping check after reopen, 32 seeded SQL prepared exact lookup vs forced-scan/reference validation. Python parent independently sampled actual encrypted temporary run directory/files every 20ms, owner-only mode assertions and zero leftover run dirs on completion. Reported spill peaks are sampled lower bounds. Exact all mappings and queries passed.

| Records | Baseline build s | Sorted build s | Baseline indexed bytes | Sorted indexed bytes | Pre-index bytes both |
| ---: | ---: | ---: | ---: | ---: | ---: |
|100,000|5.505158|2.701622|13,309,608|15,228,712|8,503,576|
|1,000,000|118.674541|45.506474|2,867,964,400|152,097,224|84,771,416|

1M immediate indexed physical file 94.70% smaller (18.86× lower), build 2.61× faster. At 100k build 2.04× faster but file about 14.4% larger; do not claim universal file-size improvement. Exact 1M lookup P50/P95 176.061/289.744µs vs baseline 230.022/995.239µs; 100k P50/P95 123.391/198.122µs vs baseline 104.606/1580.449µs; variable cache/load, not isolated latency superiority proof. 1M forced scan P50/P95 226,764.122/550,608.023µs, 100k 34,707.611/60,884.385µs. Full check 100k .546887s, 1M41.990602s (baseline .682718/39.527200s), not uniformly faster. Insert .089347/.886263s, total wall4.954098/98.193422s. Actual observed peak temporary runs5/47, bytes4,000,225/46,946,904, zero cleanup remnants. Cumulative child peak RSS83,740/86,836KiB, includes Argon2, index, insertion and verification, not isolated build peak.

Shared exact UTF-8 text index 100k additional benchmark: 100k verified mappings, 64 exact queries, build3.207031s/check.808557s, pre14,347,744→indexed21,072,880→packed17,730,992 B, verified compaction2.603832s. Earlier text baseline build2.722440s/indexed19,120,688 B (different sample; small-scale regression). Sorted text hash P95 476.525µs vs forced scan177,482.992µs, total wall12.854480s, actual 5 runs/4,000,225B sampled temporary peak, zero leftovers. This is not a universal build speedup, no physical-disk comparative or billion-row proof. No new Windows/Android/Apple runtime validation.

#### Final full regression

138 passed, 0 failed, six intentional crash-child helpers ignored on exact final source. Final sorted-build tests, all previous forced collision/descriptor fuzz, composite/text/unique/nonunique, encrypted lifecycle, transaction, snapshot, SQL sorting/join/analytics, native FFI and TLS regression tests passed. No source format change.


---

<a id="doc-json-type-test-report"></a>
## Json Type Test Report

### JSON types and monotonic numeric unique build — actual tests and benchmark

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
TEST_REPORT_ENGINE.md; measurements use the same synthetic workload but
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


---

<a id="doc-nonunique-index-test-report"></a>
## Nonunique Index Test Report

### ATOM DB 0.4.0 nonunique numeric posting-tree index verification
Base published main aef13b513aab2bf17a90067e457fb79b9803c7ca, tree 2c2e07fe16f473d3183b2126acef98bc2035ac80. No version bump. ATCAT002/003 descriptors remain readable; ATCAT004 adds mixed/nonunique catalog metadata for two-level persistent B+ index trees inside independent ATOM DB storage.

#### Executed test evidence
- Linux x86_64 Rust 1.90.0 isolated final nonunique integration command CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --test nonunique_index -- --test-threads=1: 3 passed, zero failed, 4.76s. Tests exercise 5,001 repeated-value posting rows (full u64::MAX row ID), signed extrema and NULL, range/equality/COUNT/LIMIT/typed prepared queries, EXPLAIN actual posting path and explicit ORDER BY id scan fallback, mixed unique+nonunique descriptors, update/delete/drop/rebuild and unique conflict rollback, exact encrypted backup/restore/packed compaction/explicit historical recovery preserving every membership.
- Linux full frozen source CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline -- --test-threads=1: 65 passed, 0 failed, 3 intentional crash-child helpers ignored (successful parent tests invoke them). Unit 9, backup 4, compaction 4, live encryption 7, recovery 6, nonunique integration 3 (4.62s), prepared 4, relational 6, storage 19, unique 3.
- Windows exact frozen candidate on physical Dell PC x86_64-pc-windows-msvc Rust 1.99.0, same locked offline profile flags: 65 passed, zero failed, 3 child helpers ignored. Unit 8, backup 4, compaction 4, live encryption 8 (mandatory-lock test), recovery 6, nonunique 3 (1.56s), prepared 4, relational 6, storage 19, unique 3. All five changed/new code/test/example SHA256 hashes matched byte-for-byte.
- New unit tests deliberately change a valid-CRC posting descriptor count, and tamper an authenticated encrypted posting B+ page. Full index check, complete posting query and (encrypted corruption) compaction fail closed without publishing. Earlier unique index and corruption tests remain applicable.
- Linux actual CLI smoke: CREATE INDEX on two duplicate value rows including Myanmar text; EXPLAIN genuine NONUNIQUE B+ POSTING TREE LOOKUP and RANGE; both duplicate rows returned. UPDATE moves posting; DELETE removes row, exact remaining IDs, REINDEX, rel-check two visible rows, DROP then EXPLAIN TABLE SCAN and rel-check two records. Entire smoke exited successfully.

#### Skewed encrypted benchmark
Command: CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --release --locked --offline --example nonunique_index_bench -- 100000

Linux cloud AMD EPYC 7763, 9 reported vCPUs, 9.7GiB RAM, Linux 6.18.64 x86_64, ext4 virtual /dev/vdb (physical media not exposed). Same ATOM DB encrypted table and workload, 4KiB pages, 100,000 rows, 48-byte payloads, 80% hot single distinct value, 20% across 128 other numeric values. Actual durable sorted initial load and separate index-build commit; reopen and full integrity validation; 32 deterministic selective equality queries compare exact ordered full row IDs against forced full table scans (all matches enumerated), and hot group fully streamed/checked. Independent encrypted packed compaction with source/destination checks and exact membership comparison, reopen and check all rows. Random test credentials generated in memory, disposable encrypted sample. One measured run, warm/mixed OS cache not forced cold, no peak RSS/CPU or billion-record performance guarantee.

| Host | Rows | Hot posting | Exact selective matches | Insert s | Index build s | Integrity check s | Hot stream s | Table scan P50/P95 us | Posting P50/P95 us | Compaction s |
|---|---:|---:|---:|---:|---:|---:|---:|---|---|---:|
| Linux | 100000 | 80000 | 5001 | 0.116527 | 4.464847 | 0.247258 | 0.119943 | 64372.535 / 136088.896 | 2428.861 / 6233.075 | 2.236081 |
| Windows | 100000 | 80000 | 5001 | 0.068006 | 1.585824 | 0.150281 | 0.106868 | 37524.7 / 90356 | 1059.4 / 2332.4 | 1.436273 |

Linux physical encrypted sizes (bytes): pre-index 9,686,472; immediately after COW index build 170,738,176 (includes substantial obsolete tree pages); after packed encrypted copy 12,197,024. Exact all 100,000 records/integrity and all 80,000 hot members verified. EXPLAIN output: NONUNIQUE B+ POSTING TREE LOOKUP ix_group. No universal speed guarantee, broad/hot queries can have different cost. Windows physical Dell PC Intel Core i7-12700H 14c/20t, 16GB RAM, Netac NVMe 1TB, Windows 11 Pro 10.0.26200, Rust 1.99.0, identical workload and physical sizes; 100k all verified, 80k hot posting streamed, 32 selective comparisons (5,001 exact matches), same actual plan. Index build allocation is bounded but write amplification optimization remains necessary; packed copy shows actual reachable storage, source unchanged.

#### Remaining limits
Other key/index types, composite/text/hash/partial/covering/full-text/vector, advanced planner/joins, complete SQL, WAL/MVCC/concurrency, server/distribution and optimizer remain pending. Old unique-only reader rejects ATCAT004 per-table descriptor, not globally at native v2 open; do not use old binary to write it. Bound row-ID batches and packed parent descriptor state do not imply strict process RSS. No Android/macOS device tests, independent security review or large-scale billion-record posting benchmark. See SQL_DETAILS.md.

Measurement-media clarification: Linux benchmark examples use std::env::temp_dir() via tempfile, not a pathname explicitly pinned to /workspace. The ext4 /workspace description is host context, not proof of the actual temporary benchmark media; that earlier run did not separately record the temp filesystem. The current later Linux text benchmark confirms TMPDIR=/tmp on tmpfs. These prior Linux times are synthetic local-temp-file measurements, not evidence of NVMe or persistent disk durability. Windows physical NVMe results are separately reported.


---

<a id="doc-partial-index-test-report"></a>
## Partial Index Test Report

### Partial numeric predicate index verification

Linux x86_64 cloud VM Rust1.90.0; exact parent tree 7c73b9c79a285f2e2a8161a4a982537b4e29fcc6. Locked offline dependencies, release LTO=false/codegen units8. Product remains unreleased 0.4.0. New ATCAT007 per-table descriptor only while partial index present.

Focused actual 1/1 unit (.05s): 100,000 seeded mixed ATCAT007 descriptor mutations with canonical valid decode/re-encode, deliberately valid-CRC partial unique index member redirected to an ineligible row; exact scan and full check reject. Four integration tests 4/4 (5.62s): conservative exact predicate implication and residual filters, full index coexistence/fallback, conditional UNIQUE allows ineligible duplicate values, eligibility update in/out and atomic rollback, NULL/nonmatching, signed-zero canonical predicate and blob/text exact bounds, encrypted full backup/restore/compaction/selected generation recovery. Real relational TLS 3/3 (14.44s) with already permitted single numeric equality using same-column proven partial predicate, fallback for different key, compound AST and DDL deny.

Two actual executable compatibility smoke: previous sorted-build binary creates ATCAT006 composite-bearing file, new binary checks it and adds partial ATCAT007; prior binary rel-check rejects catalog type, source SHA unchanged. New binary explicitly drops partial, prior binary checks canonical ATCAT006 and both original rows again. Older writers must not write ATCAT007-bearing files.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo run --release --locked --offline --features server --example partial_index_bench -- 100000
cargo run --release --locked --offline --features server --example partial_index_bench -- 1000000
```

#### Actual partial/full comparison

AMD EPYC 7763 cloud VM, 9 exposed CPUs, approx 9.7GiB guest RAM, Linux 6.18.64, **tmpfs** not physical disk durability evidence. Encrypted 4KiB pages, one sorted commit, numeric unique key and Boolean active (10% eligible), build partial index first, full index second on same database, reopen and complete mapping integrity check. Actual 64 each: eligible partial lookup, full lookup for distinct ineligible key, and implied partial filter excluding that key; exact 192 queries. One sample each, ordinary cache, physical deltas include COW pages/catalog, not isolated packed-size metric.

| Rows | Eligible | Partial build s | Full build s | Partial delta bytes | Full delta bytes | Partial / full P95 µs |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
|100,000|10,000|0.161069|1.467291|653,488|6,518,336|186.520 / 106.811|
|1,000,000|100,000|2.148476|15.989533|6,518,336|65,224,720|268.134 / 461.717|

1M: ~90.0% lower partial index physical increment for this 10% eligible subset, build 7.44× faster than full. 100k build ~9.11× faster; partial P95 slower due to workload/cache/compound predicate differences (not equivalent query microbenchmark). Do not assume latency gain. Actual before bytes 4,446,160/44,201,392; after partial 5,099,648/50,719,728; after full 11,617,984/115,944,448. Insert .036667/.375154s, full integrity check .249968/2.647308s, wall3.040315/21.988497s. Python cumulative peak child RSS83,488/87,492KiB includes Argon2, insertion and both index builds. Actual plan PARTIAL UNIQUE B+ EQUALITY LOOKUP ix_partial. No billion-row, competitor, arbitrary predicate, new Windows/Android/Apple runtime or production claim.

#### Final exact full regression

143 passed, 0 failed, six intentional crash-child helpers ignored. All four partial tests, semantic descriptor fuzz/corruption, exact planner, old storage/index, encrypted lifecycle, SQL analytics/join/sort, SDK FFI, transaction/security and actual TLS tests passed on exact final source.


---

<a id="doc-repository-audit"></a>
## Repository Audit

### ATOM DB 0.4.0 repository audit — development continuation

This audit covers all master-spec subsystems, separates implementation from verification, and supersedes outdated status statements. This is not a production release or independent security certification. Existing .atomdb versions, encryption formats, user data and offline operation are preserved. No external DB engine is used for storage.

| Subsystem | Source and entry points | Executed evidence / remaining scope |
|---|---|---|
| Independent data/storage | src/lib.rs, src/relational.rs, src/record_stream.rs, src/compact.rs; CLI src/main.rs | STORAGE_FORMAT.md, BENCHMARKS.md, tests/storage.rs, tests/relational.rs. Slotted COW B+ tree, checked u64, bounded cache, overflow, typed catalog; no automatic page reclamation, streaming objects beyond 16 MiB, fixed-record specialization. |
| ACID and crash recovery | src/journal.rs, src/pitr.rs, src/lib.rs, src/relational.rs, src/snapshot.rs, src/mvcc_points.rs, src/recovery.rs; rel-journal-* and new snapshot commit_if_current | TEST_REPORT_SECURITY.md, TEST_REPORT_SECURITY.md, tests/savepoints.rs, tests/snapshot.rs. Authenticated Unix intent COW publication, crash child process fixtures, atomic multi-statement local/remote, immutable old snapshot, conservative generation commit and fine-grained validated explicit point and bounded primary-key range transactions. Authenticated physical COW page redo archives and explicit generation and recorded-time restore; full logical WAL/continuous PITR, predicate MVCC, parallel physical writers, old-version GC, multiprocess concurrency and cross-platform journal durability not finished. |
| Key security / lifecycle | src/encryption.rs, src/encrypted_file.rs, src/rotatable_envelope.rs, src/rotation.rs, src/managed_rotation.rs, src/compact.rs, src/rollback_anchor.rs, src/backup.rs | TEST_REPORT_SECURITY.md, TEST_REPORT_SECURITY.md, TEST_REPORT_SECURITY.md. At-rest XChaCha20-Poly1305, Argon2id, optional external key, online KEK rewrap; actual fresh-DEK encrypted copy with exact logical verification and new physical identity. Managed Unix identity-preserving fresh-DEK cutover under shared handle and explicit pending-intent recovery now implemented; nonblocking rotation, secure hardware stores/erasure, external monotonic service remain incomplete. |
| Account keys and remote auth | src/server.rs, src/pq_identity.rs, src/account_lifecycle.rs, src/account_reload.rs, src/account_activation.rs, src/bin/atomdb-server.rs | TEST_REPORT_SECURITY.md; SECURITY_DETAILS.md. State-bound new-key proof, staged rotate/recover/revoke/add, trusted local live reload with drained old commands and session epoch invalidation; optional Unix authenticated durable activation history rejects retired-key/config replay against independent ancestor checkpoint. Remote role mutation and hardware-backed trust remain pending. |
| PQ transport/certificates | src/pq_tls_policy.rs, src/server.rs, src/ffi.rs; strict config/connect, CLI strict flag, Python strict selector | SECURITY_DETAILS.md and tests/pq_certificate_policy.rs. Explicit no-fallback strict hybrid TLS plus restricted ML-DSA-65 X.509 and handshake signature profile; classical-PKI hybrid retained only under old profile. CRL/OCSP, automated renewal and independent crypto review remain. |
| SQL and indexes | src/sql.rs, src/sql_analytics.rs, src/sql_join.rs, src/sql_sort.rs, src/relational.rs, src/fulltext.rs, src/constraints.rs, src/foreign_keys.rs | SQL_COMPATIBILITY.md and named tests/benchmarks for persistent index, aggregate, join, external sort, typed values, FK and schema evolution. New atomic remote batch expanded read operators authorized by persistent table ID; DDL denied remotely. Broader SQL aliases, expressions, ordered composite, generalized cost planner, distributed execution and richer schema evolution remain. |
| Hostile inputs / fuzz / fault injection | src/lib.rs, src/fuzz_regression.rs, fuzz/, tests/hostile_files.rs, tests/property_model.rs | See coverage report and earlier TEST_REPORT_SECURITY.md. Coverage-feedback instrumentation, CRC-valid malformed page cases, traversal budget. No exhaustive corpus or hardware power failure proof; independently trusted storage and process controls required. |
| Developer integration | include/atomdb.h, src/ffi.rs, sdk/{python,go,node,dotnet,android,dart,c}, examples/developer, tools/qa, tools/package_linux_sdk.py | TEST_REPORT_SDK.md is previous verified Linux package. New batch Python/C, strict PQ cert Python/C and migration examples verified separately. Latest cross-OS native packages, extended typed/async API and Java/Dart remote wrappers pending; Windows and Android earlier tests not evidence for this exact code. |
| Admin UI | studio/lib, studio/test; Flutter | TEST_REPORT_SDK.md records real Windows branded UI and 4 tests. Remote management, full permissions/backup/migration administration, Android/macOS/Linux/iOS runtime/installer pending. |
| Migration | tools/migration/sqlite_to_atomdb.py, tools/migration/records.py, record schema and fixtures | TEST_REPORT_SDK.md and tools/migration/RECORD_MIGRATION_TEST_REPORT.md. CSV/JSONL single-table typed import/export exact verification; direct PostgreSQL/MySQL/MongoDB/Parquet and multitable typed migration pending. |
| Deployment and distributed | src/bin/atomdb-server.rs, deploy/Dockerfile, .github/workflows | Existing verified loopback Linux native server; Docker recipe added, Docker/Podman absent on this host, no container runtime result. Independent native raw TLS static range router, read-only health probe and Unix signed static server-enforced partition ownership verified; no production cloud deployment, relational sharding, replication, consensus, cluster management, or distributed transactions. |
| Scale | benchmarks/, examples/journal_scale.rs, BENCHMARKS.md and per-subsystem reports | Earlier actual 100M dataset, authenticated-journal 100k/1M/10M/100M exact verification executed; see BENCHMARKS.md and benchmarks/journal-scale-linux-20261226.json. Billion-record and equivalent cross-engine cold-cache/mixed workloads not verified. Shared virtual host limits conclusions. |

Additional explicit boundaries: neither encryption nor public/private keys make offline copy of historical ciphertext impervious to compromise; authorized readers can copy visible data. Strict account proof validates an account, while certificate policy validates the server. Old AUTH3 stores, old backups and external anchors require separate trusted custody and revocation policy.

#### Current executed verification

**Full Linux release regression: 242 passed, zero failed, seven intentional crash-child helpers ignored.** Exact command: `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 CARGO_BUILD_JOBS=2 cargo test --offline --locked --release --features server-pq -- --test-threads=1`; exit 0, transcript in qa_reports/linux-hardening-test.txt. Actual crash-parent tests did run; ignored child entry points are intentionally exercised by parents. Current embedded-only and classical server build checks exit 0. Version remains 0.4.0.

Focused executed verification on Linux x86_64 (Rust 1.90, AWS-LC, native disposable encrypted databases):
- `cargo test --offline --locked --release --features server-pq --test relational_tls_server explicit_remote_batch_atomic_prepared_acl_and_budget -- --nocapture`: 1 passed, 0 failed; 12.30s. Atomic prepared multi-statement, ACL preflight, duplicate/late budget rollback, new query operators.
- `cargo test --offline --locked --release --features server-pq --test snapshot -- --nocapture --test-threads=1`: 7 passed, 0 failed; 7.94s. Four concurrent optimistic clients committed exactly 200 increments (8 conflicts observed on this run), stale callback rejected and encrypted reopen exact; journaled relational write skew rejected, failed closure rolled back. Intentional panic fixture verified poisoning/reopen.
- `cargo test --offline --locked --release --features server-pq --test account_lifecycle -- --test-threads=1`: 2 passed, 0 failed; 36.00s. Actual CLI and TLS lifecycle/old credential rejection, preserved ACL, no-clobber and last-admin protection.
- `cargo test --offline --locked --release --features server-pq --test pq_certificate_policy -- --test-threads=1`: 2 passed, 0 failed; 23.04s. Real ML-DSA-65 root/intermediate/leaf, raw/relational strict connection and owner login, C ABI, signature/wrong-key/mixed-chain/wrong-host rejection. Explicit legacy compatibility verified. Python and CLI actual smoke also passed.
- Hardened LLVM feedback-directed campaign: 20,000 balanced inputs, 2,391 distinct instrumented edges, zero crashes, 19.475s. Earlier 5,000 inputs also passed. Direct instrumented hostile-file regressions 5/5. See TEST_REPORT_SECURITY.md. Not exhaustive.
- `ATOMDB_NATIVE_LIBRARY=... python3 tools/migration/test_records.py`: 8/8 against previous verified SDK and again 8/8 against final hardened native library (10.652s). 100k native encrypted CSV/JSONL migration exact verification; 37.107s import, 19.851s CSV export (see detailed scope in report).
- `cargo check --offline --locked --features server-pq --lib --bins --tests`, classical `--features server --lib --bins`, embedded `--no-default-features --lib --bins`: passed at focused checkpoint.
 Final hardened release library SHA-256: `6e0bb46ecb847b4a94407f1c131eb27733fd60a0e65b38d0fff2f0bf6de3e18a`.
- `python3 tools/qa/sdk_remote_e2e.py --library target/release/deps/libatomdb.so --languages python go node dotnet backend` (explicit toolchain flags as documented): Python atomic batch + rollback/strict hybrid, Go remote test, Node remote, C# remote and actual HTTP backend POST/GET/PATCH/DELETE all passed.
- Actual local native C ABI smoke, Go unit integration, Node embedded, C# embedded, Java JNI `-Xcheck:jni`, and Dart 3.11 analyzer/real embedded example all passed with final hardened native library. These are Linux x64 runtime results, not Android/Windows/macOS package/runtime proof. The exact hardened code also passed an actual Windows x64 MSVC embedded release cargo check (12.50s, no default features); C: initially critically full, then recovered; full Windows embedded library and CLI linked and 68 actual runtime tests passed, plus dynamic C ABI, CLI, and 13 Python migration tests after portability correction. Windows remote/PQ server and authenticated journal durability pending. See TEST_REPORT_SDK.md.

New hardened Linux developer SDK also staged successfully with native release binaries, Python wheel, npm tarball, NuGet and Java JAR. Fresh wheel/npm/NuGet consumer installs without native path override each passed encrypted Myanmar text CRUD. See TEST_REPORT_SDK.md.

The previous Linux developer SDK was built and actually installed, not just source; its prerelease is https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.0-dev-20261226. That artifact does not contain this continuation until a new verified build is packaged.

Scale: 100,000,000 encrypted 64-byte raw records committed with authenticated intent journal, 1,000 updated, all 100M exact after reopen. Bulk commit 284.463366s; 10k indexed lookups P95 1.776ms; complete verify 152.643366s; 9,035,145,728 physical bytes; peak child RSS 76,284 KiB; wall 442.77s. Shared VM with concurrent activity, no controlled cold cache or comparative claim.

#### Managed data-key and durable account activation continuation

New actual native source: `src/managed_rotation.rs`, `src/account_reload.rs`, `src/account_activation.rs`, and integrated CLI/server, FFI and Python. See TEST_REPORT_SECURITY.md and TEST_REPORT_SECURITY.md for targeted runtime/fault evidence and limitations. Managed fresh DEK is a verified quiesced live copy/cutover; older epoch remains recoverable, stable database identity and independent new DEK. Account activation history is durable Unix local control, not remote role administration; independently held exact ancestor checkpoint required to detect rollback/forks. Both features tested together with four concurrent remote clients and exact 202 rows across two rekeys, CLI and actual strict PQ TLS; current Linux C/Python managed native and installed wheel succeeded. Current Linux CSV/JSONL migration 8/8, SQLite 5/5. Latest Windows embedded native 49/0/2 and Python 13/13, C DLL/CLI and installed wheel verified, no managed or remote support. Scale and asset hashes in the linked reports.

Current embedded-only `cargo check --offline --locked --no-default-features --lib --bins` passed (15.25s); classical server `cargo check --offline --locked --features server --lib --bins` passed (12.89s, one unused-mut cfg warning); server-pq release build passed. Current four-language native remote SDK and actual HTTP backend E2E passed. Fresh Linux pip/npm/NuGet consumers independently opened the bundled native implementation. See TEST_REPORT_SDK.md.

Final current checkpoint: `253 native Linux release tests passed; 0 failed; 10 intentional child helpers ignored` (actual parent crash tests executed), `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 CARGO_BUILD_JOBS=2 cargo test --offline --locked --release --features server-pq -- --test-threads=2`, exit 0. Transcript qa_reports/linux-managed-durable-test.txt. New 50,000-input coverage-feedback campaign exited 0, 2,448 reached guards, zero crashes (54.721s), same bounded seven targets; see TEST_REPORT_SECURITY.md. Not a security certification.

#### Generation PITR, point concurrency and shard routing continuation

Native source paths: src/pitr.rs + src/lib.rs commit hook/journal.rs source association; new CLI src/pitr_cli.rs, server local checkpoint controls; src/mvcc_points.rs child of snapshot.rs; src/distributed.rs and strict TLS leaf pre-auth pin in src/server.rs. Executed real native CLI and strict PQ server PITR tests (tools/qa/pitr_cli_e2e.py and pitr_server_e2e.py), exact historical/current recovery after 40 commits from four simultaneous remote clients, durable AUTH3 account controls and restart, guarded association rejects ordinary reopen and path alias output. Targeted point 9/9 in current final regression, including aggregate owner admission test; 100k records, 800/800 disjoint commits vs 100/800 baseline; see DISTRIBUTED_DETAILS.md. Real strict pin-enabled distributed 4/4 and two separate process developer example exact native placement and reopen, wrong pin denied before password, stopped target explicit unavailable/no fallback. See TEST_REPORT_DISTRIBUTED.md. Android actual API36 emulator JNI prior release exact commit native encrypted CRUD/Unicode/wrong credential/reopen actual APK verified (TEST_REPORT_SDK.md), latest runtime and Apple pending. No production-ready assertion; full logical WAL, predicate MVCC/reclamation, portable server-side topology enforcement and consensus/replication, production OS packages/independent audit remain open.

Final current integration checkpoint: **271 Linux release native tests passed, zero failed, 12 intentional child fixture helpers ignored**, real parent process-abort tests ran. Command `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 CARGO_BUILD_JOBS=2 cargo test --offline --locked --release --features server-pq -- --test-threads=2` exit 0; qa_reports/linux-pitr-mvcc-distributed-full.txt. 50k actual current coverage-guided inputs, 2,443 reached guards, zero crashes; current native build and existing SDK integration plus earlier mentioned guards verified. Native release binary SHA-256 CLI 8ace311b062635790e8834e73036559a22c90209d8ab01e7274150ae18b1c664; server d3f78f4a9148e24172ed6eae7a15ab59c223142d73fa9905ca06378b9cf8d3ab; libatomdb.so 91c97ae5464d7d21acb4a8835bd2498d78fdf9060ac5ed576e0a5200e4faee54; current distributed client b68fac012e91546955514a43e936a8e3886c75ef07f20dc1a78317ef0f0a0cb2. Full current Windows/Android compile blocked by desktop disconnected; prior exact verified Windows embedded and Android x86_64 runtime/ARM64 crossbuild remain prior scoped evidence. Native storage format and version unchanged; not production certified.

#### Signed static topology continuation

Native raw RF=1 signed static ownership is now implemented in `src/topology.rs`,
`src/server.rs`, and `src/distributed.rs`; see [DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-signed-static-topology)
for its exact trust model, actual CLI and Rust integration, evidence and
remaining gates. Unix ownership only; not replication, quorum consensus,
failover, dynamic rebalancing, distributed SQL or transactions.

#### Authenticated recorded-time physical PITR

New v2 archives authenticate a bounded Unix millisecond observation in every
segment header, enforce a nondecreasing timeline and allow exact native
generation restore selected by recorded time under one archive lock. Old v1
archives remain generation-only and writable without conversion. See
[DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-recorded-time-pitr) for API, CLI and limitations.
This is still physical COW redo, not a complete logical WAL or independently
trusted timing service.

#### Exact bounded primary-key range MVCC

Native Rust `begin_ranges/read_range` validates original inclusive raw and
relational primary-key intervals, including empty gaps, exact row bytes,
read-your-writes, and stable table descriptors before staged publication.
See [DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-mvcc-range-transactions). General SQL
predicate MVCC, old-version GC and distributed transactions remain open.

#### Authenticated incremental replica archive shipping

Native Unix primary archives now export bounded encrypted bundles to an
independent enrolled read-only replica archive, authenticated against exact
trusted predecessor/target checkpoints. Live trusted-local server export,
independent restore and crash-prefix resumption supported; see
[DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-replica-archive-shipping). Strict-PQ explicit network pull and independently signed-target automatic follower are implemented. Automatic separate verifying authority publication now requires native chain verification before signing; cross-host signed artifact delivery and external floor trust remain operator-controlled; this replica path alone supplies no election, replicated-log consensus or writable promotion. No full distributed production claim.


---

<a id="doc-savepoint-test-report"></a>
## Savepoint Test Report

### Relational savepoint verification (development)
Linux x86_64, Rust 1.90 release, server-pq. Four focused native tests passed, zero failed:
- Nested SQL savepoints restore row/table catalog, index semantics and uncommitted automatic-ID allocator state; successful partial rollback may reuse IDs not committed, while committed ID policy is unchanged.
- Journaled deliberate rollback retains successful changes, while a duplicate key error still aborts the entire script; no sidecar remains after successful commit.
- Named shadowing and release, bounded 64-savepoint stack, 65th checkpoint causes full atomic script failure with committed generation unchanged.
- Direct Rust RelTx checkpoint and rollback of large encrypted overflow-page BLOB writes, then append replacement rows and reopen; exact bytes and native integrity check pass.
Also the real relational journal subprocess crash fixture now deliberately discards changes inside a savepoint before journaled transaction publication. Its final intended data, indexes, counts and new-file recovery are verified under crash-before-intent, after-intent and after-header states. No source overwrite. Scope is local bounded atomic transaction; no remote multi-statement session or recovery after semantic transaction error.

Full Linux release server-pq regression: 228 passed, zero failed, seven intentional crash-child helpers ignored. Classical server cargo check and five Python migration regression tests also passed.


---

<a id="doc-schema-add-column-test-report"></a>
## Schema Add Column Test Report

### Executed ADD COLUMN migration benchmark and tests

Linux cloud VM AMD EPYC 9V74, 4096-byte encrypted pages, /tmp tmpfs, Rust 1.90.0, locked release with server feature LTO=false/codegen-units=8. Synthetic data unsigned value id%1024, existing nonunique numeric posting index; append constant unsigned 77 with NOT NULL and CHECK. Each run verifies exact record IDs and both values, existing index descriptors and full integrity. One timing sample per scale, ordinary warm cache, not physical disk latency.

| Records, exact | Before bytes | After bytes | COW growth | ADD COLUMN commit |
|---:|---:|---:|---:|---:|
| 100,000 | 8,511,848 | 13,648,760 | 5,136,912 | 0.079928 s |
| 1,000,000 | 71,672,704 | 122,946,696 | 51,273,992 | 0.735894 s |

Cumulative max child process RSS 67,184 KiB, including KDF, insertion, index, migration and full scan/check. The timer measures migration transaction, not setup or final verification. File grows while retaining old COW pages; compaction remains explicit.

Focused 3 ADD COLUMN + 2 rename + 6 actual relational TLS tests all passed. Tested typed/sparse defaults, explicit NULL, scalar CHECK, existing FK/index/covering/composite/fulltext/partial, new index, update, duplicate/bad types/reserved names, rollback, 16MiB row-limit failure, bounded multi-batch 8192-byte rows and max u64 ID, previous snapshots, encrypted backup/compaction/selected recovery, remote admin/writer DDL denial. Prior FK checkpoint CLI built from tree 116990ddf6afc1d3423243981af4826c903db352 created an old database, new CLI migrated it, prior CLI read n=77 and inserted a second row via sparse default, new CLI verified n=77 and exact 1 table/2 rows. No production or new OS claims. Final Linux suite **171 passed, 0 failed, 6 intentionally ignored subprocess crash helpers**.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --locked --release --features server -- --test-threads=1
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example schema_add_column_bench -- 1000000
```


---

<a id="doc-schema-drop-test-report"></a>
## Schema Drop Test Report

### DROP TABLE identity-safety checkpoint

Linux cloud VM AMD EPYC 9V74, Rust 1.90.0, locked release server, LTO=false/codegen-units=8, encrypted 4096-byte pages, tmpfs, ordinary warm cache. One sample per scale; synthetic numeric posting-indexed discard table and one retained record in different table. Full pre-drop exact engine integrity; post-drop retained row exact plus history/ID verification after compaction. Explicitly no deletion of any user data.

| Dropped rows | Retained rows | Before bytes | After logical drop | Compacted bytes | DROP commit | Compaction |
|---:|---:|---:|---:|---:|---:|---:|
| 100,000 | 1 | 8,524,256 | 8,528,392 | 20,640 | 0.000249s | 0.385422s |
| 1,000,000 | 1 | 71,685,112 | 71,689,248 | 20,640 | 0.000115s | 0.818999s |

Cumulative max child process RSS 73,496 KiB incl creation, index, full verify, drop, compact and check. DROP measures only metadata transaction; reclaim is a distinct safe no-overwrite compaction and remaining data/history retain bytes. No physical media secure erase or durability-latency claim; old snapshots and source remain available until explicitly retired.

Focused schema DROP tests2 + actual TLS7 passed. Multiple parent edges, reject parent even empty child, reserved current/retired name, highest ID monotonic across drop-all, marker-only logical counts, prior snapshot and rollback, encrypted backup/restore/compaction and selected recovery. Live existing ACL principal denied replacement table, remote admin/writer DROP denied, old persisted ACL restart refuses missing table name. Prior exact ADD COLUMN checkpoint tree b9bff5b423553eefc40dc430bc912b19646c94ae executable created old fixture, new CLI dropped explicit synthetic table; prior CLI re-create reserved name and mutate remaining table both rejected catalog type, unchanged SHA-256 34f33b950deeb60377ee1edfee227c2b5af243ed7041c7414acfbe5362dcec1f. New CLI retained row remained exact and check 1 table/1 record. Final combined suite **175 passed, 0 failed, 6 intentionally ignored crash helpers**; actual TLS 7/7. History descriptor corruption and retirement-cap tests also passed. The legacy regression previously asserted DROP unsupported; updated the expectation to reject CASCADE and verify the newly supported RESTRICT behavior.

Reproduce:
```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --locked --release --features server -- --test-threads=1
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example schema_drop_bench -- 1000000
```

No current Windows, Android, macOS/iOS runtime claims.


---

<a id="doc-schema-rename-test-report"></a>
## Schema Rename Test Report

### Schema rename checkpoint — executed results

Linux cloud VM AMD EPYC 9V74, tmpfs, encrypted 4096-byte pages, Rust 1.90.0, release server feature, LTO=false and codegen-units=8. One timed rename transaction (table and column) per dataset, ordinary cache, no disk latency claim.

| Exact records checked | Before bytes | After bytes | Growth | Rename transaction |
|---:|---:|---:|---:|---:|
| 100,000 | 8,511,848 | 8,520,120 | 8,272 | 0.000097 s |
| 1,000,000 | 71,672,704 | 71,680,976 | 8,272 | 0.000313 s |

Same table ID, unchanged index descriptors, exact all row IDs and values and full index integrity. Cumulative max child process RSS 67,240 KiB including KDF, packed insertion, indexing, scan/check. Rename timing excludes dataset creation/index building/check. The fixed 8272-byte increase represents appended catalog pages in this fixture, not a general file-size guarantee.

Focused 2 schema tests and 6 actual relational TLS tests passed, including denied remote admin/writer DDL, existing reader access to renamed same ID, deny private table and failed retired-name reuse/restart. Pre-rename executable built from exact prior sources (tree 116990ddf6afc1d3423243981af4826c903db352). Previous engine created original table and value; new CLI renamed table/column, prior CLI CREATE under original name rejected unknown catalog descriptor with unchanged file SHA-256 5b571a6c7e82a365100c0b361aec9154d7d676126a948a9e9e6fd5da64e691d5; new CLI exact data and check (one table, one row). Backup/compaction/selected recovery, prior snapshot metadata, failed transaction and reserved id/name checks passed. Final combined Linux suite **168 passed, 0 failed, 6 intentionally ignored crash helpers**.

Reproduce:
```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --locked --release --features server -- --test-threads=1
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example schema_rename_bench -- 1000000
```

No current Windows, Android, macOS/iOS runtime claims.


---

<a id="doc-sql-analytics-test-report"></a>
## Sql Analytics Test Report

### Bounded SQL analytics verification

Linux x86_64 cloud VM, Rust 1.90.0, locked offline dependencies, release LTO disabled and 8 codegen units. Exact parent tree d24a43057b6b83966cb69d827c25a89d605f55a1. No external database engine, storage format or version change.

Actual focused tests:

- 4/4 analytics in 1.23 seconds: exact signed/unsigned/real aggregates, text extrema, NULL/empty/global/group semantics, overflow and invalid type rejection, typed prepared WHERE/HAVING/LIMIT, sorted group output, text index plan, high cardinality memory budget rejection (60,000 groups), oversized retained value rejection, and atomic script rollback.
- 3/3 existing relational TLS tests in 18.07 seconds, including explicit new aggregate/group AST denial. Existing legacy remote SELECT authorization still passes.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo run --release --locked --offline --features server --example analytics_bench -- 100000
cargo run --release --locked --offline --features server --example analytics_bench -- 1000000
```

#### Benchmarks

AMD EPYC 7763 virtualized CPU (9 processors exposed), Linux 6.18.64 x86_64, 9.7 GiB guest RAM, ordinary VM storage, no forced cold-cache. Encrypted COW, 4096 logical byte pages, one sorted insertion commit, synthetic u64 group and i64 value columns, 64 groups. Reopen with exact credentials, execute one GROUP BY query with COUNT/SUM/AVG/MIN/MAX and one global streamed COUNT/SUM/MIN/MAX. Compare every aggregate to independent exact reference computed from input, all 64 groups and total record count. Single sample each, alongside compilation of the full regression suite; not an isolated throughput comparison.

| Records | Insert s | Group aggregate s | Global aggregate s | Physical bytes |
| ---: | ---: | ---: | ---: | ---: |
| 100,000 | 0.264532 | 0.049152 | 0.084501 | 5,153,416 |
| 1,000,000 | 3.098789 | 1.867041 | 1.491406 | 51,290,496 |

Both verified exact reference values and exited successfully. Python resource timing cumulative maximum child RSS over both processes 67,148 KiB including Argon2, insertion and queries (not query-only peak). Total wall times including KDF, setup, reference validation and cleanup: 4.787878s and 9.732703s. No competitor comparison, repeated/cold-cache runs, multi-billion record analytics, distributed analytics or OS platform runtime parity claimed. No new Windows/Android/Apple runtime verification.

#### Final regression

118 passed, 0 failed, 6 intentional crash-child helpers ignored. Full release compilation 76 seconds. All earlier storage, prepared, index, raw/relational TLS, SDK FFI, security, recovery, snapshot and seeded property tests passed on exact final source.


---

<a id="doc-sql-external-sort-test-report"></a>
## Sql External Sort Test Report

### External sort/DISTINCT verification (unreleased 0.4.0)

Linux x86_64 cloud VM with Rust1.90.0; exact parent tree abd807888c842b41990900048e017383d9c7c727. No product or storage format change; independent engine and existing audited XChaCha20-Poly1305 crate. Locked offline dependencies, release LTO=false and codegen-units=8.

Actual baseline focused security/unit 3/3 (0.13s): temporary file ciphertext excludes marker, distinct run identity, exact typed frames, wrong key, ciphertext tag modification, run substitution, sequence replay, final tag, truncation, authenticated final EOF, forced multi-pass exact sorting, cleanup after successful merge, cancellation and disk budget error, deterministic 100,000 typed codec mutations. SQL integration 3/3 (1.99s): actual encrypted 25,000 projected rows exceeding 4 MiB run threshold, exact streamed sort and distinct reference, SQL type/NULL/signed-zero/Unicode/typed bind/EXPLAIN/index path, rejected unsupported syntax and projection amplification, callback failure rolls back earlier INSERT in script. Prior relational TLS 3/3 (26.42s) includes new sort and EXPLAIN AST denial. Final measured optimization deduplicates only DISTINCT tuples in sorted runs and intermediate merges; adds forced multi-pass exact tuple pruning test.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo run --release --locked --offline --features server --example sort_bench -- 100000
cargo run --release --locked --offline --features server --example sort_bench -- 1000000
```

#### Actual baseline and optimized benchmark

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

#### Security regression found and corrected

The first optimized full regression found a genuine directory permission mismatch: default tempfile 3.20 directory creation yielded 0755 on the Linux host; files were correctly 0600 and contents ciphertext, but metadata visibility exceeded intention. The assertion was kept, not relaxed. Corrected creation-time Unix Builder.permissions(0700), avoiding a post-creation chmod race. Windows inherits OS temporary ACL and is not newly validated. Exact corrected-source rerun and benchmarks recorded below.

Corrected-source focused four security tests **4/4** (0.05s), including unchanged Unix mode assertions and exact multi-pass DISTINCT pruning. The prior full regression was stopped by one genuine directory mode failure (28 passed, 1 failed, 2 intentionally ignored in its unit group); do not count that run as passing.

Exact corrected-source benchmark reran independently with sampling of every observed directory/file owner-only mode, concurrently with final full regression (host contention caveat):

| Records | Verified ordered / distinct | ORDER BY s | DISTINCT s | Observed sampled peak run files / bytes | Cleanup |
| ---: | ---: | ---: | ---: | ---: | --- |
|100,000|100,000 / 1,024|2.564548|0.201302|10 / 19,302,710|0 remaining|
|1,000,000|1,000,000 / 1,024|37.654684|5.306516|89 / 176,193,896|0 remaining|

Corrected source insertion .079627/1.014482s, wall 3.418282/45.601985s, cumulative maximum child RSS 67,376 KiB. All sampled Unix directory/file modes owner-only. Identical DB file sizes. On the corrected source, observed DISTINCT baseline-relative speedup 6.44× / 7.52×; pre-permission-fix dedup-only run above separately observed 7.21× / 11.89×. One sample each, ordinary cache and variable VM load, no general speed guarantee or ORDER BY optimization claim.

#### Final exact full suite

130 passed, 0 failed, 6 intentional crash-child helpers ignored. Release compilation 5m16s on contended VM. Final 4/4 spill security unit tests in full suite, 3/3 SQL sort tests (2.35s), 3/3 relational TLS (15.07s) including remote denial. All preceding transaction, storage, index, encryption, recovery, rollback, journal, FFI, analytic, join, raw TLS and seeded properties passed. No hidden failed result; the earlier genuine permission regression is separately documented above and fixed.


---

<a id="doc-sql-join-test-report"></a>
## Sql Join Test Report

### Bounded indexed JOIN verification

Linux x86_64 cloud VM, Rust 1.90.0, exact parent tree dc942586a6c8fd2b3a7f6a1a450f21faae39ade3. No version or storage format change. Existing independent engine only. Release LTO disabled, 8 codegen units, locked offline. Actual baseline focused 4/4 join integration in 2.20s; existing relational TLS integration 3/3 in 15.44s, including explicit cross-table JOIN and EXPLAIN denial on remote surface. Actual encrypted duplicate reference, NULL, negative/missing, u64 max identifiers, Burmese UTF-8, typed binds, asc/limit, unsupported forms and atomic rollback. 8 x 3 MiB payloads across byte-budget rollover verify no drops, duplicate projection memory amplification rejected. Final bounded per-query right lookup cache adds explicit stale hits/misses regression across UPDATE/INSERT/DELETE.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo run --release --locked --offline --features server --example join_bench -- 100000
cargo run --release --locked --offline --features server --example join_bench -- 1000000
```

#### Measured optimization

AMD EPYC 7763 virtualized CPU (9 processors exposed), Linux 6.18.64 x86_64, approximately 9.7 GiB guest RAM, VM storage. Ordinary cache behavior, no cold cache forcing, one sample per configuration. Encrypted 4096-byte pages, one sorted committed load, left u64 nullable reference and right Burmese text label; 1,024 right rows, deliberately NULL and absent left references. Stream all joined rows, compare each id, right id and exact UTF-8 text against independent reference; no collecting full results. First run used actual primary B+ lookups per eligible row. Measured bottleneck prompted bounded query-local memoization of exact fetched right rows/misses (max 1,024 entries and 8 MiB conservative accounting), discarded at statement end. Same workload and both configurations retain actual B+ lookup path.

| Left records | Exact verified matches | Baseline join+verify s | Cached join+verify s | Observed speedup | Physical bytes (both) |
| ---: | ---: | ---: | ---: | ---: | ---: |
|100,000|90,617|1.574720|0.278245|5.66×|4,251,768|
|1,000,000|906,178|17.236883|1.311762|13.14×|41,624,664|

Baseline insertion 0.036391/0.746703s; cached insertion 0.051159/0.474239s. Benchmark total wall baseline 2.328272/18.596206s, optimized 1.177452/2.978339s. Python cumulative peak child RSS baseline 67,228 KiB, optimized 67,216 KiB (includes Argon2, insertion and reads, not isolated query memory). No competitor comparison, no extrapolation to high-cardinality cache-miss workload, no full join optimizer or public server deployment claim. No new Windows, Android or Apple runtime testing.

#### Final optimized full regression

123 passed, 0 failed, 6 intentional crash-child helpers ignored. Final join group 5/5 in 2.35s; relational TLS 3/3 in 19.82s including remote join denial. Full release compilation 3m04s; all earlier numerical, text, encryption, security, recovery, transactions, raw TLS and seeded tests passed. Baseline full run was deliberately interrupted after the measured optimization; only the complete optimized exact-source full run is claimed.


---

<a id="doc-temporal-type-test-report"></a>
## Temporal Type Test Report

### Temporal types and packed unique indexes: executed development tests

Linux cloud VM AMD EPYC 9V74, 9.7 GiB guest RAM, Rust 1.90.0,
release with server feature, LTO=false/codegen-units=8.
Encrypted 4096-byte pages, synthetic sorted row IDs and increasing UTC
timestamps, date/time payloads, 32 exact point queries per dataset, exact
100-row range (two bounds), all row values and final index integrity checked.
Temporary files on tmpfs, ordinary cache; not a physical NVMe durability
benchmark. Single sample per configuration, latency has runtime variance.

Before packed unique build (same temporal type, same workload):
| Records | Insert s | Build s | Scan P95 ms | Index P95 ms | Range scan s | Range index s | Integrity s | Final bytes |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
|100,000|.033361|1.796473|93.742587|.542166|.046683|.000137|.203766|12,159,800|
|1,000,000|.614230|12.045130|869.191808|.245189|.403738|.000156|1.847546|121,362,608|

Complete latest regression: **194 passed, 0 failed, 6 intentional crash child
helpers ignored**. Includes 7 native Rust FFI tests and 10 actual relational
TLS tests; separate C SDK client dynamically linked and compiled with
-Wall -Wextra -Werror: C ABI smoke passed. All 3,652,059 Gregorian dates
round-trip and 100,000 seeded timestamp/offset cases, invalid syntax and
range checks, leap-year boundaries, negative epoch and equivalent offsets,
strict typed SQL and constraints, index uniqueness / partial/covering/composite,
intersected range plan and conflicting bounds, encrypted 60,000-row sorting,
backup, compaction and generation recovery all exercised.

Previous exact Decimal engine created legacy database. New CLI read its
0.1 decimal, added temporal table, and read 1969-12-31T23:59:59.999999Z.
Previous engine rejected unrecognized column type on read and catalog write
without changing file SHA-256
22aee9315a361919f1f638e151434944465466c826c1a2c352f7cf13ca09df10.
New engine verified 2 tables/2 rows. No existing user database modified.
Newest Java/Dart wrapper source updated; runtime revalidation not executed.

Reproduction:
```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --locked --release --features server -- --test-threads=1
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example temporal_bench -- 1000000
```

Final packed unique build:
| Records | Insert s | Build s | Scan P95 ms | Index P95 ms | Range scan s | Range index s | Integrity s | Final bytes |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
|100,000|.034767|.750167|57.519548|2.995063|.038911|.003136|.162228|8,925,448|
|1,000,000|.359204|13.370712|606.227152|.712504|.327630|.000165|1.498868|88,845,376|

Pre-index file 5,641,464 / 56,137,888 bytes in both configurations.
Packed file reduction 1M: 121,362,608 to 88,845,376 bytes (26.79%).
Full process peak RSS 67,172 / 67,240 KiB; 100k build faster, 1M build
slower (13.37 vs 12.05 s), not a blanket speed improvement. Point
and range latency still well under the full scan in this workload.
Optimization opportunity: monotonic source key fast path to avoid unnecessary
sorting/spilling, while preserving checked duplicate rejection and bounded RAM.


---

<a id="doc-text-index-test-report"></a>
## Text Index Test Report

### ATOM DB 0.4.0 exact text hash equality verification
Base published commit 40c44ecc483ccd32147a55dd7ba14cabe8ad4a91, tree e168ae00d8070cd34043ebca275ce39cb3f3193a. Native v1/v2 and ATOMENC1 remain; ATCAT005 indexed metadata explicitly distinguishes text hash from numeric order. Product version unchanged. RustCrypto BLAKE2b 0.10.6 pinned, already a transitive dependency of previous Argon2; no external DB engine or custom cryptographic primitive.

#### Executed tests
- Linux release integration with Rust 1.90.0, CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --test text_index -- --test-threads=1: three passed, zero failed, 6.19 seconds. Production 64-bit BLAKE2b truncated routing. Tests cover Myanmar UTF-8, exact case/normalization-distinct bytes (é vs e plus combining mark), NULL, mixed numeric/text index descriptors, indexed equality vs prefix scan and lexical range refusal, typed prepared equality, unique existing-data duplicate rejection, unique insert/update rollback, nonunique duplicate posting promotion/demotion/empty bucket deletion, persisted reopen, REINDEX/DROP, encrypted full backup/restore and compaction/recovery preserve exact memberships and constraints.
- Linux full exact candidate CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline -- --test-threads=1: 69 passed, zero failed, 3 intentional child-abort helpers ignored, successful parent tests invoke them. Unit 10, backup 4, compaction 4, live encryption 7, recovery 6, nonunique 3, prepared 4, relational 6, storage 19, text index 3 (4.92s), unique 3.
- Windows physical Dell PC x86_64-pc-windows-msvc Rust 1.99.0, same profile flags and locked offline full regression: 69 passed, zero failed, 3 intentional crash helpers, text integration 1.51s and forced-collision unit passed. All six changed/new code/dependency/test/example file SHA256 hashes matched byte-for-byte with frozen Linux source.
- Forced collision unit test passed in full Linux unit suite: unit-only 8-bit hash routing seam finds three distinct Burmese strings with same routed key and tests real collision path: unique build accepts distinct collisions, exact duplicate update rejected, same-hash different-string update accepted, nonunique filtered exact matches and encrypted packed output. Release/test integration uses full 64-bit routing; no test seam in production CLI. Existing 9 unit tests also passed (10 total).
- Linux actual CLI smoke: create dictionary-like table, insert two Myanmar duplicate words with distinct meanings, CREATE INDEX and EXPLAIN actual TEXT HASH B+ EQUALITY LOOKUP, SELECT returns both exact rows, rel-check three rows. DROP+CREATE UNIQUE INDEX on duplicates fails atomically and old index remains queried; update distinct word, drop/recreate unique and REINDEX succeeds, duplicate actual text insert rejected and exact Myanmar lookup returns one row. Entire smoke exits 0 with expected failure paths checked.

#### Synthetic encrypted UTF-8 equality benchmark
Command: CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --release --locked --offline --example text_index_bench -- 100000

Linux cloud AMD EPYC 7763, 9 reported vCPUs, ~9.7GiB RAM, Linux 6.18.64 x86_64, benchmark temp files on TMPDIR=/tmp, confirmed memory-backed tmpfs. Workspace ext4 virtual /dev/vdb is not the measured benchmark storage. Sync calls executed but tmpfs is not persistent-storage durability evidence. Protected same database, 4096-byte pages, 100,000 synthetic unique Myanmar text words and synthetic glosses, durable sorted initial insert and durable independent index build. Reopen/check complete table+index, compare 64 deterministic exact word lookups against forced table scan (scan stops at match), exact row/value equality. Actual EXPLAIN shared plan reports TEXT HASH B+ EQUALITY LOOKUP ix_word. Fresh encrypted packed compaction then reopens/checks all rows. Disposable files and random generated fixture passwords. One measured run, OS cache not forced cold, no peak RSS/CPU or universal performance guarantee.

| Host | Rows | Hash buckets / entries | Exact compared queries | Initial insert s | Hash index build s | Check s | Scan P50/P95 us | Hash P50/P95 us | Pre-index physical bytes | Indexed physical bytes | Packed physical bytes | Compaction s |
|---|---:|---|---:|---:|---:|---:|---|---|---:|---:|---:|---:|
| Linux | 100000 | 100000 / 100000 | 64 | 0.099675 | 2.722440 | 0.842657 | 59253.785 / 119631.878 | 52.198 / 337.313 | 14347744 | 19120688 | 17730992 | 2.690397 |
| Windows | 100000 | 100000 / 100000 | 64 | 0.139938 | 1.184516 | 0.296126 | 33519.5 / 55737.7 | 42.6 / 82.2 | 14347744 | 19120688 | 17730992 | 1.130025 |
| Linux | 1000000 | 1000000 / 1000000 | 64 | 1.718524 | 93.652994 | 49.879107 | 624550.869 / 1387431.048 | 174.668 / 1904.948 | 143208960 | 2931133528 | 176971128 | 96.457558 |
| Windows | 1000000 | 1000000 / 1000000 | 64 | 0.863192 | 40.665103 | 17.059923 | 278530 / 537709.3 | 73.9 / 102.9 | 143208960 | 2931133528 | 176971128 | 38.044280 |

Windows hardware physical Dell PC i7-12700H (14c/20t), 16GB RAM, Netac NVMe 1TB, Windows 11 Pro 10.0.26200, Rust 1.99, identical workload and exact verification. Both Linux/Windows 100,000 mappings and 64 comparisons verified, no routing collisions in this particular full-width sample. Singleton inline representation avoids one posting page per unique word; measured COW file growth ~4.77 MB, packed additional ~3.38 MB over pre-index source. Both Linux and Windows 1M exact 64 comparisons and full 1M index mappings verified, 1M singleton buckets; observed substantial COW build amplification ~2.93 GB before verified compaction to ~177 MB. Singleton optimization does not eliminate random-key COW write amplification at million scale; bulk-build write optimization is still required. This is synthetic, not a real dictionary quality corpus or general performance guarantee.

#### Remaining scope
Other key/index types, composite/ordered-text/collation/full-text, advanced planner, joins, full SQL, WAL/MVCC/concurrent writers, server/distribution pending. Old numeric-only reader cannot decode ATCAT005; don't write newer indexed databases using old binary. Hash equality is not lexical range ordering, stemming or normalization. Exact-source Android ARM64 and x86_64 CLI cross-builds passed with NDK 28.2 API 23 and Rust 1.99; ELF64 AArch64/x86-64 and Bionic linking verified. Actual Android x86_64 API36 emulator CLI smoke passed encrypted relational create, Myanmar UTF-8 duplicates, CREATE INDEX, EXPLAIN text index, both exact Myanmar rows, 3-row integrity, encrypted backup, restore and compaction. Focused Android integration harnesses 16 passed, zero failed: backup 4 (2.14s), recovery 6 (7.58s), nonunique 3 (2.01s), text 3 (2.02s). ARM64 remains cross-build only, not physical ARM runtime. No external rollback anchor, independent security review, real device Android/macOS/iOS test or billion-entry text benchmark. See SQL_DETAILS.md.


---

<a id="doc-unique-index-test-report"></a>
## Unique Index Test Report

### ATOM DB 0.4.0 numeric unique secondary-index verification
Exact base published main e62a1ebd4fa77105a0f3e0788f818ee234effa5b, tree 8933b4a31743bd2281e3a1120102ae205cbe7cc1. Independent existing engine retained, no product version bump. New per-table indexed descriptor marker ATCAT003; old unindexed ATCAT002 bytes preserved.

#### Executed tests
- Linux x86_64 Rust 1.90.0: CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline -- --test-threads=1 on final frozen source. 60 passed, 0 failed, 3 intentional subprocess crash helpers ignored (parent crash tests invoke them and pass). Unit 7, backup 4, encrypted compaction 4, encrypted live 7, encrypted recovery 6, prepared 4, relational 6, storage 19, unique index integration 3 (4.19s). Earlier isolated unique integration 3/3, 5.20s.
- Windows x86_64-pc-windows-msvc Rust 1.99.0 on physical Dell PC, same locked offline release test flags: 60 passed, zero failed, 3 intentional child-abort helpers ignored. Unit 6, backup 4, compaction 4, live encryption 8, recovery 6, prepared 4, relational 6, storage 19, unique-index integration 3 (1.39s). All four source/test/example SHA hashes matched exact Linux frozen files.
- Unit corruption fixture deliberately redirects an index entry to a missing row using otherwise valid storage/CRC, integrity check and indexed query detect semantic mismatch. Separate encrypted fixture alters an authenticated secondary index data page: full index check, indexed lookup, encrypted compaction fail closed, no published output.
- Integration: unique INTEGER/UNSIGNED, signed/unsigned extrema, multiple NULLs, UTF-8/binary types, durable reopen and typed equality/range APIs, SQL CREATE UNIQUE INDEX / DROP INDEX / REINDEX / EXPLAIN, exact equality/range and ORDER BY id fallback, prepared binding, duplicate existing-data creation rejection, duplicate insert/update rollback, failed manual transaction commit refusal, index update/delete/NULL transitions, explicit rejection of unimplemented nonunique syntax. Encrypted full backup/restore, compaction and selected historical-generation recovery preserve descriptors/index trees and constraints exactly, including old-generation index values. Existing raw v1 and unindexed relational tests remain passing.
- Actual Linux CLI smoke: create table, insert two rows including Myanmar text, CREATE UNIQUE INDEX, EXPLAIN reports unique B+ lookup, range returned both expected values, duplicate insert explicitly refused; rel-check still exactly two rows. Update indexed key, select exact row, REINDEX, DROP INDEX, EXPLAIN reports table scan; final rel-check exactly two rows. Entire smoke exit 0 requiring expected duplicate refusal.

#### Synthetic benchmark
Command: CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --release --locked --offline --example unique_index_bench -- 100000

Host AMD EPYC 7763, 9 reported vCPUs, ~9.7GiB RAM, Linux kernel 6.18.64 x86_64, cloud ext4 virtual block device (/dev/vdb; physical media not exposed). One run per host; same durable independent engine/table, 100,000 rows, 4096-byte pages, unique UNSIGNED number (reverse numerical order by row ID), 48-byte binary payload each; sorted initial bulk load with sync, separate index-build commit with sync, reopen and complete index integrity check. 64 deterministic equality lookups compare same rows and parameters (forced scan stops at matched row; index lookup traverses B+ then primary row tree), exact row equality verified for all 64. OS cache not forced cold; no peak RAM/CPU measurement, no general throughput or billion-record guarantee. Actual EXPLAIN uses shared execution-plan function and reports UNIQUE B+ TREE LOOKUP ix_number.

| Host | Rows | Build s | Full check s | Before-index bytes | Indexed bytes | Scan p50 us | Scan p95 us | Scan p99 us | Index p50 us | Index p95 us | Index p99 us |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Linux | 100000 | 1.751194 | 0.156198 | 9588736 | 16044032 | 19483.005 | 38085.407 | 45295.124 | 34.104 | 90.530 | 322.346 |
| Linux | 1000000 | 15.662936 | 2.328982 | 95653888 | 160247808 | 159876.130 | 313873.300 | 378452.317 | 55.615 | 251.563 | 660.511 |
| Windows | 100000 | 0.741271 | 0.098206 | 9588736 | 16044032 | 14065.3 | 23656.1 | 24497 | 17.9 | 37.2 | 69.2 |
| Windows | 1000000 | 14.331862 | 2.673254 | 95653888 | 160247808 | 291989.7 | 584607.5 | 679314.4 | 89.3 | 198.4 | 229.8 |

Initial sorted insert: Linux 100k 0.097005s, Linux 1M 0.908308s, Windows 100k 0.048769s, Windows 1M 0.681059s. All 1M Linux mappings and 64 exact query comparisons verified. Windows host Intel Core i7-12700H 14c/20t, 16GB RAM, Netac NVMe 1TB, Windows 11 Pro 10.0.26200, Rust 1.99, same command/commit/cache protocol. Windows 100k and 1M all mappings and 64 exact query comparisons per workload verified. COW index build leaves obsolete pages; physical file-size growth is measured, not ideal compacted index overhead. This benchmark is synthetic and not a universal speed claim.

#### Remaining scope
Nonunique posting trees, composite/string/hash/partial/covering/full-text/vector indexes, optimized sorted index construction, cost optimizer, joins/grouping, general constraints and SQL, WAL/MVCC/server/distribution remain pending. Native file reader compatibility is per-table descriptor marker, not a global version bump: old binaries reject indexed table descriptors on decode, but may open an unrelated unindexed table first. See SQL_DETAILS.md. No Android/macOS real device run, independent security review, actual power cuts or large-scale billion-record secondary-index benchmark.

Measurement-media clarification: Linux benchmark examples use std::env::temp_dir() via tempfile, not a pathname explicitly pinned to /workspace. The ext4 /workspace description is host context, not proof of the actual temporary benchmark media; that earlier run did not separately record the temp filesystem. The current later Linux text benchmark confirms TMPDIR=/tmp on tmpfs. These prior Linux times are synthetic local-temp-file measurements, not evidence of NVMe or persistent disk durability. Windows physical NVMe results are separately reported.


---

<a id="doc-uuid-type-test-report"></a>
## Uuid Type Test Report

### UUID storage, query and SDK checkpoint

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

## မြန်မာလို အနှစ်ချုပ်

Native storage၊ SQL၊ type/constraint၊ index၊ transaction/savepoint၊ corruption နှင့် benchmark အစမ်းရလဒ်များကို သက်ဆိုင်ရာအပိုင်းတွင် မူရင်း command နှင့်တကွ ကြည့်နိုင်သည်။ Dataset၊ hardware နှင့် workload ကို တွဲဖတ်ပါ။

## Dense encrypted immutable native mode4 — actual 1B scope

Focused release `cargo test --release --locked --test dense -- --test-threads=1` passed 2/0. Tests verify 100,003 exact 8-byte values with high u64 endpoint, range and point reads, mode separation, wrong password, tamper detection, hole/invalid width rejection and no overwrite. See `qa_reports/dense-focused-20261226.txt`. The independent 1B benchmark used actual source `examples/dense_bench.rs`, 1B contiguous keys/8-byte stored values on the encrypted native backing; 1B exact after reopen, 99.151913 s durable build, 58.879535 s full value verification, 8,009,924,040 physical bytes, 66,824 KiB peak RSS. Original logs and host measurements in `benchmarks/dense-linux-20261226.json`, companion logs and BENCHMARKS.md. No mutable SQL or distributed billion-record claim. The immutable mode has no UPDATE/DELETE/SQL interface.

မြန်မာလို — u64 အဆုံးသတ်တန်ဖိုးအထိ record အတိအကျဖတ်နိုင်ခြင်း၊ encrypted page မှားထားသည်ကို သိနိုင်ခြင်း၊ wrong password နှင့် wrong format ဖွင့်ခြင်းကို ပယ်ခြင်း၊ ဖိုင်ရှိပြီးသားကို overwrite မလုပ်ခြင်း စမ်းသပ်အောင်မြင်ခဲ့သည်။ Cloud ပေါ်တွင် 1 ဘီလီယံ record ကို အမှန်တကယ် ရေးသွင်းပြီး ပြန်ဖွင့်၍ key/value အားလုံးတစ်လုံးချင်း စစ်ခဲ့သည်။ အသေးစိတ် latency/အရွယ်/RAM နှင့် reproducible command ကို BENCHMARKS.md တွင် ဖော်ပြထားသည်။

### Mode 6 exact release gate (development)
Ran `cargo test --release --locked --features server-pq --tests -- --test-threads=1`: 261 passed, 16 ignored, stopped with one TLS connection/authentication deadline in `relational_tls_server` while the 1B benchmark/shared load was running. Ran only that exact test isolated with the same timeout: passed, 8.12s. Continued all 20 not-yet-executed test suites using `--no-fail-fast`: 96 passed, 2 deliberate ignores. Total 358 distinct successful tests, 18 deliberate ignores, one initial transient deadline failure; no test deleted or timeout relaxed. `cargo check --offline --locked --no-default-features` and release doc command passed. See qa_reports/compression-exact-* logs. Targeted probe regression initially exposed a periodic hash collision; corrected and rechecked all bounded inline samples/corrupt descriptors. 
မြန်မာ။ Test အစမ်းတွင် network deadline တစ်ခုကြောင့် ရပ်ခဲ့သည်။ မအောင်သည့် test ကို သီးသန့် ပြန်စစ်၍ အောင်ပြီး ကျန် test များကိုပဲ ဆက်စစ်ခဲ့သည်။ စုစုပေါင်း distinct test 358 ခုအောင်၊ helper 18 ခု deliberately ignored ဖြစ်သည်။ ရလဒ်ကို မူလအစမ်း log နှင့် retry log နှစ်ခုစလုံး ထိန်းထားသည်။

### Live packed/raw reclamation final release gate
`cargo test --offline --release --locked --features server-pq --tests --no-fail-fast -- --test-threads=1` completed **366 passed, 0 failed, 19 deliberate helper ignores**, 69 result groups; no-default capability check passed, release doc-test command succeeded (0 doc cases). New tests include both-mode exact CRUD, rollback, pool bounds, prior reachable corruption rejection, old superblock exact after reuse, actual child abort with ciphertext bytes overwritten in an unreferenced physical frame but both headers intact, incremental quarantine promotion after the next durable commit and refresh excluding retired private pages. Actual logs in `qa_reports/packed-reuse-final-full-gate.log`, `packed-reuse-final-portable.log`, and `packed-reuse-final-doc.log`. No unexecuted platform tests claimed.
မြန်မာ။ Live reuse နောက်ဆုံး source ကို Linux release test 366 ခုလုံး အမှန်တကယ်စစ်ပြီး အောင်ခဲ့သည်။ Data page overwrite ဖြစ်နေစဉ် process ကို abort ပြုလုပ်ရာ superblock နှစ်ခုအတိုင်း data မပျက်ဘဲ ပြန်ဖတ်နိုင်ခဲ့သည်။ Platform အားလုံးအတွက် runtime အတည်ပြုချက် မဟုတ်ပါ။

### 2026-12-29 mixed index write and compact pair sort
31 integration tests passed, three intentionally ignored abort-child
fixtures executed by their parent tests. Actual bounded overlay segment
flush (9,000 inserted rows with low dirty/cache buffers), repeated IDs,
partial postings, unique/FK fallback, callback rollback and reopened
integrity passed. Compact pair sorter exercised in-memory and authenticated
external fallback. Actual fixed 100k growth CI gate passed and 1M mutable
encrypted/plain workloads plus durable SQLite comparator ran. See
BENCHMARKS.md and qa_reports/parent-stage-tests-linux.txt.

Compact authenticated pair-block index sort: 6 actual sorter unit tests and
37 actual index/SQL integration tests passed, including encrypted frame
tamper, pair/general-row frame confusion, bounded fallback and leveled
multi-pass exact output. Local strict-PQ remote atomic batch ACL/budget
test also passed. 10M benchmark pending; see raw report files.
