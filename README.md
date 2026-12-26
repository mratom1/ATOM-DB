# ATOM DB

**Current consolidated status:** [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md) and [REPOSITORY_AUDIT.md](REPOSITORY_AUDIT.md) supersede historical checkpoint status statements; product remains unreleased 0.4.0.
Independent Rust embedded page store — 0.4.0 development checkpoint.

Build and test (exact tested compiler): `rustup toolchain install 1.90.0 --profile minimal`, `cargo +1.90.0 fetch --locked`, `cargo +1.90.0 test --locked --offline -- --test-threads=1` and `cargo +1.90.0 build --release --locked --offline`. Storage/query engine is independent; security archives use pinned RustCrypto dependencies.

```sh
target/release/atomdb create demo.atomdb
target/release/atomdb put demo.atomdb 42 'မင်္ဂလာပါ'
target/release/atomdb get demo.atomdb 42
target/release/atomdb scan demo.atomdb 0 100 20
target/release/atomdb check demo.atomdb
target/release/atomdb stats demo.atomdb
target/release/atomdb export demo.atomdb demo.atomrows
target/release/atomdb import compacted.atomdb demo.atomrows
```
`get` and `scan` print raw key/value data as hexadecimal. The separately implemented relational V2 engine supports the basic SQL subset documented in SQL_COMPATIBILITY.md. Do not use for sensitive or production data. The core storage engine uses Rust standard library; authenticated backup uses established cryptographic libraries. See ARCHITECTURE, STORAGE_FORMAT, ROADMAP, SECURITY, KNOWN_LIMITATIONS, SDK_GUIDE and BENCHMARKS. Tests use synthetic disposable databases only.

0.2.0 adds bounded read/transaction staging and full-value verification. Exact v1 format preserved. See implementation status and benchmark comparisons, including SQLite (benchmark comparator only).

Offline compaction: `target/release/atomdb compact demo.atomdb clean.atomdb`; source preserved, exact value verification, target must not exist. 0.3.0 optimizes checksums and bounded cache LRU without changing file format.

Relational example: `target/release/atomdb rel-create relational.atomdb` then `target/release/atomdb sql relational.atomdb "CREATE TABLE words (id INTEGER PRIMARY KEY, word TEXT NOT NULL); INSERT INTO words VALUES(1,'hello'); SELECT * FROM words;"`. See SQL_COMPATIBILITY.md.

## Standalone source archive scope
The actual 0.4.0 core is an independently implemented Rust embedded engine, CLI, basic relational SQL subset, tests, benchmarks and CI. This checkout includes optional raw/relational TLS server, Flutter Studio sources, and C/Dart/JNI/Python/Go/Node/.NET SDK sources. Distributed cluster mode is not implemented. Platform-specific runtime and package verification is explicitly scoped in CURRENT_FEATURE_MATRIX.md. See KNOWN_LIMITATIONS.md. The Android dictionary consumer is delivered separately. This source archive does not contain a Git remote or a separate open-source license; its publication/access is controlled by its owner.

Authenticated offline full backup: see BACKUP_FORMAT.md for CLI and SDK. Do not use plaintext live databases for sensitive information or treat this development build as production-ready.

Opt-in live encrypted databases: see LIVE_ENCRYPTION_FORMAT.md and use the CLI prefix `--encrypted PASSWORD_FILE [--key-file KEY_FILE]` before create/open/SQL/backup/restore commands. Explicit offline copy migration preserves the original. No production security claim.

Verified offline encrypted copy-compaction (compact-encrypted / rel-compact-encrypted) rebuilds reachable values and all relational metadata into a new protected database with explicit output credentials; source preserved, no overwrite or plaintext staging. See ENCRYPTED_COMPACTION.md.

Explicit surviving authenticated generation inspection and non-destructive recovery to new encrypted output, no automatic fallback or source writes. See ENCRYPTED_RECOVERY.md.

Persistent numeric UNIQUE secondary indexes, transactional maintenance, CREATE UNIQUE INDEX / DROP INDEX / REINDEX / EXPLAIN and indexed equality/range query selection implemented; see UNIQUE_NUMERIC_INDEX.md. Nonunique numeric posting-tree indexes now supported (CREATE INDEX); exact TEXT hash equality now supported (including Myanmar); composite/ordered-text/full-text and other types remain pending. See NONUNIQUE_NUMERIC_INDEX.md.

Exact UTF-8 TEXT equality persistent hash index, CREATE INDEX / CREATE UNIQUE INDEX, collision-safe actual row comparisons and EXPLAIN implemented; see TEXT_EQUALITY_INDEX.md.

## Native ABI v1
Build the same engine as a C shared/static library. Header, ownership contract, working C smoke and platform integration are documented in NATIVE_ABI.md. Android JNI, Dart wrapper, language-specific SDKs and remote server are future milestones.

Dart SDK source package is in sdk/dart, using real native ABI. See its README and DART_SDK_TEST_REPORT.md for tested targets.

Java/Kotlin JNI source package at sdk/android, see its README and JNI_SDK_TEST_REPORT.md.

Trusted rollback anchors now support exact encrypted checkpoint verification (Rust API / standalone CLI). See ROLLBACK_ANCHOR.md; independently trusted token required.

Shared immutable raw/relational snapshots with serialized writers and bounded streamed table scans are now available in Rust. See SNAPSHOT_ISOLATION.md and test report.

Optional raw encrypted commit-intent journal available on Unix with verified explicit NEW-file recovery. See ENCRYPTED_COMMIT_JOURNAL.md and tests. Ordinary COW remains compatible.

Optional ATOMENC2 wrapped-DEK credential rewrap available; existing ATOMENC1 default and compatibility retained. See ROTATABLE_CREDENTIALS.md/test report for distinction from true data-key rotation.

Experimental opt-in raw TLS1.3 server and verified Rust client CLI/API: see SECURE_TLS_RAW_SERVER.md. Default embedded build no network server/TLS dependencies.

### Relational TLS checkpoint

Optional default-off `server` feature: authenticated TLS 1.3 relational single-statement prepared access, parsed AST persistent table-ID ACL, separate ALPN from raw mode, bounded typed streaming, read-only/writer/admin enforcement and local cancellation. See [relational TLS protocol and limitations](SECURE_RELATIONAL_TLS_SERVER.md). This is not connection pooling, distributed SQL, full role/privilege administration, or arbitrary-query cancellation; see scope and actual test report.

### Bounded embedded SQL analytics

Implemented streaming single-table COUNT(column), SUM, AVG, MIN/MAX, aggregate projections, single-column GROUP BY, projected-expression HAVING, grouped-key ORDER BY ASC/DESC, LIMIT and EXPLAIN with existing index paths. Scope, checked arithmetic, null rules and group memory budget: [SQL_ANALYTICS.md](SQL_ANALYTICS.md). New analytical AST deliberately disabled for remote TLS. JOIN, DISTINCT, generalized ORDER BY, external spilling and full analytical engine remain pending.

### Bounded indexed embedded INNER JOIN

Actual qualified-column two-table equi-join against right primary B+ ID, typed single WHERE, left.id ASC and LIMIT, bounded range batches and streamed results. See [SQL_JOIN.md](SQL_JOIN.md). New join AST is remote-denied; broader joins, aliases, arbitrary ordering, composite and distributed join planning remain pending.

### Bounded embedded ORDER BY / DISTINCT with encrypted spill

Real typed single-table ordinary projection ORDER BY (one projected column ASC/DESC) and tuple DISTINCT, bounded 4 MiB runs, authenticated ephemeral encrypted temporary spill, bounded 8-way multi-pass merge and 4 GiB temporary budget. See [SQL_EXTERNAL_SORT.md](SQL_EXTERNAL_SORT.md) for semantics, threat limits, partial result rules and unsupported syntax. New sort AST remains remote-denied.

### Composite exact tuple hash index checkpoint

ATCAT006 persistent composite (2–8 ordered typed columns) unique/nonunique equality routing with exact collision-safe singleton/posting B+ trees, transactional DML and lifecycle preservation. Embedded flat typed WHERE AND (up to 16), complete-tuple planner/EXPLAIN, residual checks; remote new AND AST denied. See [COMPOSITE_HASH_INDEX.md](COMPOSITE_HASH_INDEX.md). Composite ordered range/left-prefix, covering/partial/full-text and full optimizer pending.

### Globally sorted hash index bulk construction

Text and composite hash index create/rebuild use authenticated bounded external sorting of fixed-size hash/u64-ID pairs, then sorted singleton/posting chunks, rather than globally random COW insert order. Exact collision/uniqueness and format unchanged; see [HASH_INDEX_BULK_BUILD.md](HASH_INDEX_BULK_BUILD.md) and actual benchmark report. Temporary budget and uncommitted COW tail limits remain explicit.

### Partial numeric equality-predicate index checkpoint

ATCAT007 persistent partial single numeric UNIQUE/nonunique B+ index with exact one-column typed equality predicate. Atomic eligibility entry/removal, conservative exact WHERE implication and named lookup, complete checks and lifecycle preservation. See [PARTIAL_NUMERIC_INDEX.md](PARTIAL_NUMERIC_INDEX.md). Broader/compound predicates, partial range planner, text/composite partial, covering/full-text pending.

### Numeric UNIQUE covering index checkpoint

ATCAT008 typed bounded INCLUDE payloads and actual index-only equality projection, atomic same-key covered-field updates, exact payload/table integrity check, encrypted lifecycle. Uncovered projection uses regular path. See [COVERING_NUMERIC_INDEX.md](COVERING_NUMERIC_INDEX.md). Nonunique/composite/text or partial covering, range index-only, schema alterations and full planner pending.

See [FULLTEXT_INDEX.md](FULLTEXT_INDEX.md) for the current persistent exact-token index, supported syntax, format compatibility and explicit limitations.

See [CONSTRAINTS.md](CONSTRAINTS.md) for persisted typed DEFAULT, scalar CHECK, engine enforcement, column-list INSERT and catalog compatibility.

See [FOREIGN_KEYS.md](FOREIGN_KEYS.md) for the ATCAT011 immediate unsigned foreign keys, bidirectional dependency metadata, RESTRICT semantics, and remote ACL requirements. Composite/self/cascade/deferred and ALTER/DROP support remain pending.

See [SCHEMA_RENAME.md](SCHEMA_RENAME.md) for transactional metadata-only table and column rename, reserved historical table names, backward compatibility and explicit ACL re-provisioning on restart. See [actual tests and benchmark](SCHEMA_RENAME_TEST_REPORT.md).

See [SCHEMA_ADD_COLUMN.md](SCHEMA_ADD_COLUMN.md) for transactional append-only column migration, canonical fill/default/CHECK, preserved index/FK metadata, bounded COW rewrite and limitations. [Actual tests and benchmark](SCHEMA_ADD_COLUMN_TEST_REPORT.md).

See [SCHEMA_DROP.md](SCHEMA_DROP.md) for explicit transactional DROP TABLE RESTRICT, durable identity/name history, logical counts, ACL safety, compaction and limitations. [Actual tests and benchmark](SCHEMA_DROP_TEST_REPORT.md).

See [UUID_TYPE.md](UUID_TYPE.md) for exact fixed 128-bit UUID storage, strict typed bindings, unique/nonunique equality index, ABI v2 opt-in and compatibility. [Executed tests and benchmark](UUID_TYPE_TEST_REPORT.md).

See [DECIMAL_TYPE.md](DECIMAL_TYPE.md) for 38-digit exact decimal, hash equality, precise SUM and terminating AVG, capability-negotiated C ABI and documented limits. [Actual tests and benchmark](DECIMAL_TYPE_TEST_REPORT.md).

Experimental signed static raw partition ownership: [SIGNED_STATIC_TOPOLOGY.md](SIGNED_STATIC_TOPOLOGY.md) and [QA report](SIGNED_STATIC_TOPOLOGY_TEST_REPORT.md).

Authenticated recorded-time archive selection and recovery: [RECORDED_TIME_PITR.md](RECORDED_TIME_PITR.md).

Bounded primary-key range MVCC and phantom validation: [MVCC_RANGE_TRANSACTIONS.md](MVCC_RANGE_TRANSACTIONS.md).

Authenticated incremental archive replica shipping: [REPLICA_ARCHIVE_SHIPPING.md](REPLICA_ARCHIVE_SHIPPING.md).
