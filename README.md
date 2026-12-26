# ATOM DB

Independent, Rust-native database engine for embedded applications and experimental TLS servers. No SQLite, PostgreSQL, MySQL, MongoDB or other database engine is used as storage.

**Unreleased 0.4.0 · 322 Linux release tests passed across unit, integration and serial TLS suites, zero failed (16 intentional subprocess helpers ignored). Not production-ready.**

## Start here

- [Implementation status — what works and what is left](IMPLEMENTATION_STATUS.md)
- [Detailed feature matrix against the master specification](CURRENT_FEATURE_MATRIX.md)
- [Developer quickstart (English)](DEVELOPER_QUICKSTART.md) · [မြန်မာ](DEVELOPER_QUICKSTART_MM.md)
- [SDK integration](SDK_GUIDE.md) · [SQL compatibility](SQL_COMPATIBILITY.md)
- [Security](SECURITY.md) · [Current limitations](KNOWN_LIMITATIONS.md)
- [Architecture](ARCHITECTURE.md) · [Storage format](STORAGE_FORMAT.md) · [Benchmarks](BENCHMARKS.md)
- [Remaining development gates](ROADMAP.md)

The individual feature specifications and test reports are evidence/reference documents, not competing status trackers. Use the implementation status and feature matrix for current progress.

## Build and test

Rust 1.90.0, locked dependencies:

```sh
rustup toolchain install 1.90.0 --profile minimal
cargo +1.90.0 fetch --locked
cargo +1.90.0 test --locked --offline --features server-pq --release -- --test-threads=2
cargo +1.90.0 build --release --locked --offline --features server-pq --lib --bins
```

For a local embedded-only build use `--no-default-features` instead of `--features server-pq`. The strict PQ server profile is opt-in; see its security policy before deployment.

## Try the engine

```sh
target/release/atomdb create demo.atomdb
target/release/atomdb put demo.atomdb 42 'မင်္ဂလာပါ'
target/release/atomdb get demo.atomdb 42
target/release/atomdb scan demo.atomdb 0 100 20
target/release/atomdb check demo.atomdb
target/release/atomdb stats demo.atomdb
target/release/atomdb compact demo.atomdb clean.atomdb
target/release/atomdb rel-create relational.atomdb
target/release/atomdb sql relational.atomdb "CREATE TABLE words (id INTEGER PRIMARY KEY, word TEXT NOT NULL); INSERT INTO words VALUES(1,'hello'); SELECT * FROM words;"
```

Raw reads print hexadecimal. Compaction writes a new destination and preserves the source. For protected databases, use the explicit [live encryption](LIVE_ENCRYPTION_FORMAT.md), [backup](BACKUP_FORMAT.md) and [recovery](ENCRYPTED_RECOVERY.md) interfaces. Use only synthetic test data until production gates are passed.

## Source and packaging

Native engine and CLI: `src/`; language bindings: `sdk/`; Flutter Studio: `studio/`; deployment examples: `deploy/`. Platform-specific runtime evidence is recorded separately in the matrix. The archive contains no Git remote or separate open-source license; the owner controls distribution. Current full production installers, universal SDK packages and Apple runtime verification are not yet complete.

Latest engine evidence: [release verification logs and report](DISTRIBUTED_RANGE_ROUTING_TEST_REPORT.md#encrypted-replicated-log-and-durable-local-quorum-proof-2026-12-26) and [replica verification](REPLICA_ARCHIVE_SHIPPING_TEST_REPORT.md), including encrypted local replicated-log entries and majority commit proofs, strict-PQ network election campaigns and fixed-membership durable majority election certificates, automatic independent native-verifying checkpoint authority, signed-target strict-PQ follower, offline retry and restart, revocation, exact recovery and bounded native/SQL batch updates.
