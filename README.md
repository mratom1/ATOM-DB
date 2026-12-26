# ATOM DB

Independent, Rust-native database engine for embedded applications and experimental TLS servers. No SQLite, PostgreSQL, MySQL, MongoDB or other database engine is used as storage.

**Unreleased 0.4.0 · 327 Linux release tests passed across unit, integration and serial TLS suites, zero failed (17 intentional subprocess helpers ignored). Not production-ready.**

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

Raw reads print hexadecimal. Compaction writes a new destination and preserves the source. For protected databases, use the explicit [live encryption](SECURITY_DETAILS.md#doc-live-encryption-format), [backup](SECURITY_DETAILS.md#doc-backup-format) and [recovery](SECURITY_DETAILS.md#doc-encrypted-recovery) interfaces. Use only synthetic test data until production gates are passed.

## Source and packaging

Native engine and CLI: `src/`; language bindings: `sdk/`; Flutter Studio: `studio/`; deployment examples: `deploy/`. Platform-specific runtime evidence is recorded separately in the matrix. The archive contains no Git remote or separate open-source license; the owner controls distribution. Current full production installers, universal SDK packages and Apple runtime verification are not yet complete.

Latest engine evidence: [release verification logs and report](TEST_REPORT_DISTRIBUTED.md#quorum-only-native-raw-database-application-2026-12-26) and [replica verification](TEST_REPORT_DISTRIBUTED.md#doc-replica-archive-shipping-test-report), including signed raw-batch membership, quorum-only encrypted native apply and atomic marker, encrypted replicated-log entries and majority commit proofs, strict-PQ network append/ACK/commit receipts and election campaigns and fixed-membership durable majority election certificates, automatic independent native-verifying checkpoint authority, signed-target strict-PQ follower, offline retry and restart, revocation, exact recovery and bounded native/SQL batch updates.

## Detailed documentation

- [Distributed system, MVCC and replica details](DISTRIBUTED_DETAILS.md)
- [Security, encryption and recovery details](SECURITY_DETAILS.md)
- [SQL, data types, indexes and schema details](SQL_DETAILS.md)
- [Distributed and recovery verification reports](TEST_REPORT_DISTRIBUTED.md)
- [Engine and SQL verification reports](TEST_REPORT_ENGINE.md)
- [SDK, platform and migration verification reports](TEST_REPORT_SDK.md)
- [Security and fault-injection verification reports](TEST_REPORT_SECURITY.md)
