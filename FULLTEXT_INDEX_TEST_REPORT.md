# Persistent full-text index verification — ATOM DB 0.4.0

Candidate based on the published covering index tree ffcc8a857b69bcf73967e2ea0bc3215b08491479. Independent Rust engine; no external database. Product version unchanged.

## Focused tests and compatibility

Rust 1.90.0 Linux x86_64 release, offline locked dependencies, server feature enabled; LTO disabled, codegen units 8. Focused unit 2/2 passed, integration 3/3 passed, actual TLS 4/4 passed. Unit tests force routing collisions (8-bit hash only in unit fixtures, production uses 64 bits), verify exact membership and change/delete under identical route, malformed catalog mutations and corrupt bucket rejection, Unicode delimiters and resource limits. Integration tests cover Myanmar text, composed/decomposed Unicode, emoji, duplicate tokens, NULL, UINT64_MAX row ID, typed parameters, conjunctions, aggregation and DISTINCT, exact-text index coexistence, update/delete/rebuild/drop, invalid token rollback, encrypted full backup/restore/compaction/explicit recovery and bounded 1024-token pair batch rollover. TLS verifies the new MATCH/EXPLAIN/DDL remain denied.

Actual covering binary compatibility fixture: previous engine creates a committed exact-text indexed database; new binary opens and validates, creates full-text index and returns exact Myanmar row; prior binary rejects ATCAT009 with catalog-type error; SHA-256 is unchanged by failed prior read. Explicit new DROP INDEX restores canonical previous descriptor; prior binary validates 1 table/1 row and retrieves exact text.

```sh
cargo test --release --locked --offline --features server --lib fulltext -- --test-threads=1
cargo test --release --locked --offline --features server --test fulltext_index --test relational_tls_server -- --test-threads=1
cargo test --release --locked --offline --features server -- --test-threads=1
```

## Reproducible encrypted comparison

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

## Final exact release suite

153 passed, zero failed, six intentional crash-child helper tests ignored; 38 unit tests (36 pass/2 intentional ignores), full integration and TLS network fixtures all successful. No new claims for Windows, Android, macOS/iOS after the historical platform checkpoints.
