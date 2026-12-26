# Master development plan and acceptance gates

**Current consolidated status:** [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md) supersedes historical checkpoint status statements; product remains unreleased 0.4.0.
Tracking the user's 21-section ATOM DB master specification. Mark features only after code and reproducible tests. This is a multi-phase DBMS, not a prototype promised as production-ready.

| Phase | Deliverable and gate | Status |
|---|---|---|
| 1 | Architecture, persistent format, versioned headers, 64-bit pages, corruption handling, documented invariants | Initial implemented |
| 2 | Real CRUD/slotted pages/overflow, bounded traversal and bulk load, persistent open; page cache, sorted bulk, logical streaming IO and transaction-local staging implemented; offline raw plaintext and encrypted raw/relational copy-compaction implemented; add online free-space tracking and migration | Partial implemented |
| 3 | Persistent B+ tree, secondary, hash, unique/composite/covering/range/partial/full-text indexes; cost and integrity tests | Persistent B+ and numeric, text/UUID/Decimal/JSON hash equality, composite exact tuple, scoped covering/partial and full-text indexes implemented; ordered composite/text and cost optimizer pending |
| 4 | SQL tokenizer/parser, AST, semantics, catalog, typed rows incl JSON, query optimizer, external sort/hash spills, prepared queries, streaming cancellation | Typed catalog, constraints, schema evolution, prepared queries, bounded join, aggregate, encrypted sort, OFFSET, EXPLAIN ANALYZE and explicit remote atomic batch implemented; generalized SQL and cost planner incomplete |
| 5 | WAL, MVCC, ACID, savepoints, isolation, multi-reader/writer, deadlock/timeouts, checkpoints, crash and power fault matrix | COW atomic scripts, savepoints, authenticated Unix raw/relational intent journal, immutable snapshots, optimistic generation validation and exact point-level read/write-set and primary-key range phantom validation, generation- and recorded-time-addressed authenticated physical page archive; full logical WAL/continuous PITR, version GC, advanced predicate isolation, portable recovery pending |
| 6 | Audited AEAD, KDF, keys/password/key files, encrypted logs and backup; RBAC/rate limits/TLS/audit; malformed-file fuzzing | AEAD live/backup, encrypted intents, KEK rewrap and verified fresh-DEK copy; TLS/RBAC, ML-DSA account keys, staged key lifecycle, strict ML-DSA TLS certificate profile, managed quiesced DEK cutover and authenticated journal recovery, durable live account activation, coverage fuzz; nonblocking live DEK rotation, HSM, independent audit pending |
| 7 | C ABI + Dart FFI/JNI/other SDKs (Rust, Kotlin/Java, C/C++, Python, JS/TS, .NET, Go, optional WASM) | Rust/C, Dart/JNI, Python/Go/Node/.NET scoped wrappers and Linux installables; broader typed/async, all-platform packages pending |
| 8 | Independent multiclient server, authenticated bounded protocol, cursor/cancel, pool, resource profiles, backup/restore/monitoring | Opt-in Rust raw/relational TLS, table-ID ACL, prepared single/batch, bounded requests; trusted local live AUTH3 reload and durable activation verified; pooling, remote role/account administration and operational admin pending |
| 9 | Partition/shard/replica, leader election, rebalancing, failure recovery, explicit consistency, distributed transactions when verified | Static client-side range partition routing over independent strict-PQ raw servers, authenticated health probe and Unix signed static raw ownership verified; replication, portable ownership, leader election/consensus, rebalancing, failure recovery and distributed transactions pending |
| 10 | Flutter Studio Windows/Android/Linux/macOS, SQL editor, explorer/grid, virtualized cursor pagination, designer, permissions, analytics, import/export, backup; English/Myanmar | Windows Studio scoped actual UI test; multi-platform runtime, remote admin and full features pending |
| 11 | 100k, 1M, 10M, 100M, 1B and multi-billion partition tests; equivalent durable peer comparisons; cold/warm P50/P95/P99/max, memory/CPU/storage, mixed workload, crash/compaction | Initial sorted and incremental benchmark; see results |
| 12 | Production hardening, unit/integration/e2e/fuzz/long stress, CI each target, SDK docs and bilingual guides, installers/APK/macOS/Linux/Docker, release notes | Real regression/loopback SDK and bounded coverage fuzz, Linux developer packages; Docker recipe unexecuted; other packages, sustained stress and certification pending |

Data model: relational + JSON, exact decimal, integers/float, bool, UTF-8 including Myanmar, BLOB, UUID, temporal types, NULL, constraints, FKs, defaults, migrations. Imports CSV/JSON/JSONL/SQL/Parquet/native with migration utilities for other DBs only; never use them as underlying storage. Backup full/incremental/online consistent/PITR/check/restore verified. Benchmark comparative results only with equivalent indexing, hardware and durability.

## Historical implementation checkpoints (older; not current status)

**Next exact continuation at 0.3.0:** transaction-local staging and bounded point cache implemented in 0.2.0; offline verified copy-compaction implemented in 0.3.0; next design snapshot-safe free-list/online page reclamation and multi-root typed catalog with versioned backwards reader; streaming large-object IO and additional fault injection/fuzz tests. Stabilize file-format and add catalog/table abstraction before SQL; do not implement UI-only stand-ins.

0.4.0: versioned relational catalog, 6 typed columns + NULL, separate table trees, atomic multi-table transaction, initial independent SQL CREATE/INSERT/SELECT/UPDATE/DELETE/COUNT + BEGIN/ROLLBACK. Next: string/composite/secondary indices, schema constraints and migration, query planning/joins/aggregation; WAL/MVCC/concurrency and security remain.

Security upgrade subphase: authenticated, streaming offline full backup and verified no-clobber restore code delivered; opt-in encrypted live page format implemented; encrypted raw/relational copy-compaction implemented; WAL, online key rotation, in-place reclamation and arbitrary corrupt-page repair pending; explicit selected surviving-header recovery implemented. See SECURITY_UPGRADE_CHECKLIST.md for scoped audit and continuation gates.

Next indexing phase: ordered string/composite keys and index-aware joins, planner and bounded streaming build improvements; do not claim completed before verified.

Next SDK milestone: real C ABI v1 now available as native foundation; language wrappers with actual per-platform runtime tests and packaged SDK artifacts follow.

Next security: external trust-service policy/atomic advancement and incremental authenticated checkpoint; currently exact anchor implemented, full scan. MVCC snapshots and authenticated WAL design remain phased work.

MVCC checkpoint: immutable read snapshots over retained COW pages and serial writer transactions, not general SQL MVCC. Next: authenticated journal design and crash-safe recovery, parallel reader I/O/reclamation separately.

WAL milestone: real opt-in COW superblock redo intent (raw encrypted Unix writer), authenticated append digest and explicit non-destructive recovery. Full logical WAL, continuous/external checkpoint automation and Windows directory durability remain future work; relational and physical archive PITR are now implemented.

Actual seeded mutation fuzz and model property tests documented in FUZZ_PROPERTY_REPORT.md. Continue coverage-guided fuzzing and independent audit later.

Online credential/KEK rewrap checkpoint (ATOMENC2 dual authenticated slots), not true online DEK re-encryption. Future: versioned data keys/page migration with safe key retirement, security server TLS/auth/RBAC.

Raw TLS server security vertical actual tested. Next relational table ACL and bounded prepared remote SQL, connection pool, user/admin lifecycle and server operational hardening. No production deployment claim.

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

## Signed static topology continuation

Native raw RF=1 signed static ownership is now implemented in `src/topology.rs`,
`src/server.rs`, and `src/distributed.rs`; see [SIGNED_STATIC_TOPOLOGY.md](SIGNED_STATIC_TOPOLOGY.md)
for its exact trust model, actual CLI and Rust integration, evidence and
remaining gates. Unix ownership only; not replication, quorum consensus,
failover, dynamic rebalancing, distributed SQL or transactions.

## Authenticated recorded-time physical PITR

New v2 archives authenticate a bounded Unix millisecond observation in every
segment header, enforce a nondecreasing timeline and allow exact native
generation restore selected by recorded time under one archive lock. Old v1
archives remain generation-only and writable without conversion. See
[RECORDED_TIME_PITR.md](RECORDED_TIME_PITR.md) for API, CLI and limitations.
This is still physical COW redo, not a complete logical WAL or independently
trusted timing service.

## Exact bounded primary-key range MVCC

Native Rust `begin_ranges/read_range` validates original inclusive raw and
relational primary-key intervals, including empty gaps, exact row bytes,
read-your-writes, and stable table descriptors before staged publication.
See [MVCC_RANGE_TRANSACTIONS.md](MVCC_RANGE_TRANSACTIONS.md). General SQL
predicate MVCC, old-version GC and distributed transactions remain open.

## Authenticated incremental replica archive shipping

Native Unix primary archives now export bounded encrypted bundles to an
independent enrolled read-only replica archive, authenticated against exact
trusted predecessor/target checkpoints. Live trusted-local server export,
independent restore and crash-prefix resumption supported; see
[REPLICA_ARCHIVE_SHIPPING.md](REPLICA_ARCHIVE_SHIPPING.md). Operator-driven
file transfer only, no automatic replication daemon, consensus, leader
election or promotion. No full distributed production claim.
