# Known limitations — not production-ready
- One open handle and one writer; no concurrent readers across processes, no MVCC/WAL, full SQL dialect (initial subset in SQL_COMPATIBILITY.md), general relational constraints beyond primary ID/NOT NULL/types, composite/ordered-text/generic hash secondary indexes, server, distributed layer, online encryption key rotation, online/incremental backups, recovery repair, Studio or non-Rust SDKs.
- 0.2.0 coalesces transaction-private rewrites, reducing write amplification; historical committed pages still accumulate; deletion doesn't reclaim disk, no automatic online compaction or in-place space reuse. Verified offline `compact` now creates a new packed destination with atomic no-replace publication. Bulk sorted load is much more space-efficient but requires a fresh empty database and ordered keys. No general unsorted bulk loader.
- Configurable read and dirty staging logical page budgets now exist (8 MiB each by default, max 64 MiB each). Rust decoded container overhead, temporary edit-path pages and 16 MiB individual value buffers are outside these budgets; total process RSS is not a strict configured limit. OS cache unmanaged. Streaming results via callbacks, but individual values materialize in memory. A malformed file can still consume CPU and disk; fuzzing and hostile-file review pending.
- Durability relies on the OS/filesystem/storage honoring sync operations. Actual power cut, torn-sector injection, crash during header write and storage-controller cache behavior not certified; tests simulate torn header and file truncation and abort a subprocess during private writes. No automatic repair or silent discard. For legacy plaintext databases, one invalid header allows a readable prior snapshot explicitly flagged with writes blocked. Protected databases instead refuse normal open and require explicit selected-generation recovery.
- This is a prototype-grade development checkpoint for the *real* engine, not a fake simulation or a finished product. Linux x86_64 tested only. 100M synthetic sorted 64-byte records measured on Linux (see BENCHMARKS); no guarantee of other workloads, 1B/multiple-billion records, production P95, or cross-platform build until measured.

V2 supports only initial basic SQL and typed rows; separate roots and atomic scripts verified. It does not implement joins, optimizer, DROP/ALTER TABLE, composite/ordered-text/generic hash secondary indexes, FK/CHECK/defaults or automatic IDs. Raw v1 remains separate. Dictionary APK fixed Android file locking and tested on Linux shim; actual user device re-test pending.

Authenticated full offline snapshots are now implemented as a separate archive format; opt-in live database encryption is implemented; online key rotation, in-place/online compaction, anchored rollback protection, arbitrary corrupt-page repair, broader online backup, continuous/logical WAL, autonomous PITR, and comprehensive production security remain incomplete; subsequent sections document implemented authenticated security and recovery. See SECURITY.md and BACKUP_FORMAT.md for restore plaintext staging and OS durability caveats.

ATOMENC1 encrypted backing tested on Linux and Windows; Android device and macOS verification pending. Existing plaintext format remains readable, but protected file open is credential-only. Fail closed on damaged encrypted superblock; no adversarial rollback protection. See LIVE_ENCRYPTION_FORMAT.md.

Explicit offline encrypted copy-compaction supports raw and relational modes, with new destination credentials, no plaintext staging and verification of every visible value. It does not remove or modify the source, recover a damaged authenticated header within compaction (separate explicit recovery exists), prevent adversarial rollback, reclaim source space in place or delete historical ciphertext.

Explicit recovery can copy a selected surviving authenticated header generation to new encrypted output; ordinary open stays strict, no automatic rollback or in-place repair. If selected reachable pages are corrupt, copy fails; operator may choose a different authenticated candidate explicitly. No guarantee of the latest commit when a slot is unavailable.

Numeric unique and nonunique B+ indexes support INTEGER/UNSIGNED and NULL skipping. Exact UTF-8 text hash equality supported, no lexical text ranges. Other index types, indexed sorted bulk load, advanced planner/joins, explicit older binary compatibility restrictions remain. Nonunique build can produce substantial historical COW pages until explicit encrypted compaction. See UNIQUE_NUMERIC_INDEX.md.

Native C ABI v1 and capability-negotiated v2 are implemented. Linux Python/Go/.NET/Node local and remote, Java JNI JVM and Dart embedded examples have executed. Android device JNI, Apple runtime/package, broader typed/async wrappers and public stable SDK distribution remain incomplete. C ABI callers must honor native pointer and ownership contract.

Exact anchored open is opt-in and O(committed physical bytes). Requires independently trusted token with caller-managed advancement; ordinary unanchored open cannot prove freshness, and crash between commit and external token update fails closed. No external trust service or incremental Merkle checkpoint.

Snapshot API supports multiple reader handles, serialized writers and conservative optimistic generation-conflict checking; not simultaneous physical disk I/O, general SQL MVCC or multiprocess concurrency. Obsolete pages retained until existing copy-compaction; no background reclamation.

Optional raw and relational encrypted commit-intent redo journal implemented, not complete logical WAL; later authenticated physical PITR is implemented. Unix only for writer; no automatic in-place recovery. Relational Unix server/ABI opt-in implemented.

Seeded mutation/model QA and bounded LLVM coverage-guided campaign implemented; not exhaustive fuzz/sanitizer campaign, no independent audit. FUZZ_PROPERTY_REPORT.md.

Optional ATOMENC2 credential rewrap does not rotate data-encryption key or invalidate stolen/copied historical wrappers. Full DEK change uses new encrypted copy today; true online DEK migration pending. Strict torn-slot recovery to NEW file only.

Optional raw server feature available, real verified TLS1.3, authentication, coarse database roles and bounded client resources. Remote relational SQL and table-ID RBAC are implemented as scoped below; connection pooling, public deployment, live account management and distributed mode remain incomplete.

### Relational TLS checkpoint

Optional default-off `server` feature: authenticated TLS 1.3 relational single-statement prepared access, parsed AST persistent table-ID ACL, separate ALPN from raw mode, bounded typed streaming, read-only/writer/admin enforcement and local cancellation. See [relational TLS protocol and limitations](SECURE_RELATIONAL_TLS_SERVER.md). This is not connection pooling, distributed SQL, full role/privilege administration, or arbitrary-query cancellation; see scope and actual test report.

### Bounded embedded SQL analytics

Implemented streaming single-table COUNT(column), SUM, AVG, MIN/MAX, aggregate projections, single-column GROUP BY, projected-expression HAVING, grouped-key ORDER BY ASC/DESC, LIMIT and EXPLAIN with existing index paths. Scope, checked arithmetic, null rules and group memory budget: [SQL_ANALYTICS.md](SQL_ANALYTICS.md). New analytical AST deliberately disabled for remote TLS. Scoped JOIN, DISTINCT, ORDER BY and external spilling are implemented as described below; generalized SQL and full analytical engine remain incomplete.

### Bounded indexed embedded INNER JOIN

Actual qualified-column two-table equi-join against right primary B+ ID, typed single WHERE, left.id ASC and LIMIT, bounded range batches and streamed results. See [SQL_JOIN.md](SQL_JOIN.md). New join AST is remote-denied; broader joins, aliases, arbitrary ordering, composite and distributed join planning remain pending.

### Bounded embedded ORDER BY / DISTINCT with encrypted spill

Real typed single-table ordinary projection ORDER BY (one projected column ASC/DESC) and tuple DISTINCT, bounded 4 MiB runs, authenticated ephemeral encrypted temporary spill, bounded 8-way multi-pass merge and 4 GiB temporary budget. See [SQL_EXTERNAL_SORT.md](SQL_EXTERNAL_SORT.md) for semantics, threat limits, partial result rules and unsupported syntax. New sort AST remains remote-denied.

### Composite exact tuple hash index checkpoint

ATCAT006 persistent composite (2–8 ordered typed columns) unique/nonunique equality routing with exact collision-safe singleton/posting B+ trees, transactional DML and lifecycle preservation. Embedded flat typed WHERE AND (up to 16), complete-tuple planner/EXPLAIN, residual checks; remote new AND AST denied. See [COMPOSITE_HASH_INDEX.md](COMPOSITE_HASH_INDEX.md). Composite ordered range/left-prefix and full optimizer remain pending; scoped covering/partial/full-text indexes are described separately.

### Globally sorted hash index bulk construction

Text and composite hash index create/rebuild use authenticated bounded external sorting of fixed-size hash/u64-ID pairs, then sorted singleton/posting chunks, rather than globally random COW insert order. Exact collision/uniqueness and format unchanged; see [HASH_INDEX_BULK_BUILD.md](HASH_INDEX_BULK_BUILD.md) and actual benchmark report. Temporary budget and uncommitted COW tail limits remain explicit.

### Partial numeric equality-predicate index checkpoint

ATCAT007 persistent partial single numeric UNIQUE/nonunique B+ index with exact one-column typed equality predicate. Atomic eligibility entry/removal, conservative exact WHERE implication and named lookup, complete checks and lifecycle preservation. See [PARTIAL_NUMERIC_INDEX.md](PARTIAL_NUMERIC_INDEX.md). Broader/compound predicates and text/composite partial remain pending. Scoped covering/full-text are implemented separately.

### Numeric UNIQUE covering index checkpoint

ATCAT008 typed bounded INCLUDE payloads and actual index-only equality projection, atomic same-key covered-field updates, exact payload/table integrity check, encrypted lifecycle. Uncovered projection uses regular path. See [COVERING_NUMERIC_INDEX.md](COVERING_NUMERIC_INDEX.md). Nonunique/composite/text or partial covering, range index-only, broader schema alterations and full planner remain pending.

See [FULLTEXT_INDEX.md](FULLTEXT_INDEX.md) for the current persistent exact-token index, supported syntax, format compatibility and explicit limitations.

See [CONSTRAINTS.md](CONSTRAINTS.md) for persisted typed DEFAULT, scalar CHECK, engine enforcement, column-list INSERT and catalog compatibility.

See [FOREIGN_KEYS.md](FOREIGN_KEYS.md) for the ATCAT011 immediate unsigned foreign keys, bidirectional dependency metadata, RESTRICT semantics, and remote ACL requirements. Composite/self/cascade/deferred constraints and arbitrary constraint ALTER/DROP remain pending; table/column rename, append-only ADD COLUMN and restricted DROP TABLE are implemented.

See [SCHEMA_RENAME.md](SCHEMA_RENAME.md) for transactional metadata-only table and column rename, reserved historical table names, backward compatibility and explicit ACL re-provisioning on restart. See [actual tests and benchmark](SCHEMA_RENAME_TEST_REPORT.md).

See [SCHEMA_ADD_COLUMN.md](SCHEMA_ADD_COLUMN.md) for transactional append-only column migration, canonical fill/default/CHECK, preserved index/FK metadata, bounded COW rewrite and limitations. [Actual tests and benchmark](SCHEMA_ADD_COLUMN_TEST_REPORT.md).

See [SCHEMA_DROP.md](SCHEMA_DROP.md) for explicit transactional DROP TABLE RESTRICT, durable identity/name history, logical counts, ACL safety, compaction and limitations. [Actual tests and benchmark](SCHEMA_DROP_TEST_REPORT.md).

See [UUID_TYPE.md](UUID_TYPE.md) for exact fixed 128-bit UUID storage, strict typed bindings, unique/nonunique equality index, ABI v2 opt-in and compatibility. [Executed tests and benchmark](UUID_TYPE_TEST_REPORT.md).

See [DECIMAL_TYPE.md](DECIMAL_TYPE.md) for 38-digit exact decimal, hash equality, precise SUM and terminating AVG, capability-negotiated C ABI and documented limits. [Actual tests and benchmark](DECIMAL_TYPE_TEST_REPORT.md).

Current continuation: REMOTE_ATOMIC_BATCH.md, ACCOUNT_KEY_LIFECYCLE.md, PQ_CERTIFICATE_POLICY.md and REPOSITORY_AUDIT.md distinguish current verified behavior from the earlier historical limits.

Later development update: managed Unix journaled relational fresh-DEK key rotation performs an identity-preserving verified copy and atomic CURRENT selection with live handle swap; all database I/O pauses during copy. Previous epoch and journal remain intact, historical key compromise not erased. Authenticated pending journal can be explicitly recovered to new managed epoch; arbitrary corruption recovery remains separate. Trusted local AUTH3 live reload and optional durable activation journal now persist retired-key history; external checkpoints still required to detect adversarial directory rollback. See MANAGED_DEK_ROTATION.md and ACCOUNT_DURABLE_ACTIVATION.md. No production certification or full MVCC/distributed claims.

Current continuation: Unix optional persistent physical page redo archive supports generation recovery and authenticated recorded-time selection for new v2 archives, not logical SQL WAL or externally trusted exact commit timestamps. Existing v1 archives remain generation-only. Source-associated marker prevents ordinary modern open bypass; old binaries, manual marker deletion or copying/renaming without marker are not preventable by a same-format sidecar. No automatic pruning, key rotation across archives, continuous external checkpoint service, online managed DEK combination, replication or Windows archive durability. Fine-grained transactions protect traced explicit point reads/writes and opt-in bounded inclusive primary-key ranges with exact phantom validation; ordinary predicate SQL and external reads must use whole-generation validation, no physical old-page reclamation or parallel writes. Aggregate point reservations are per shared owner, not process RSS. Static native TLS client-side raw partition routing has independently pinned TLS leaf before account password and DB identity, opt-in Unix ML-DSA-65 signed static topology verification and server-enforced raw range ownership now exist; no dynamic topology authority, portable ownership, replication/failover/consensus/distributed transactions; no distributed billion-record benchmark.

## Authenticated incremental replica archive shipping

Native Unix primary archives now export bounded encrypted bundles to an
independent enrolled read-only replica archive, authenticated against exact
trusted predecessor/target checkpoints. Live trusted-local server export,
independent restore and crash-prefix resumption supported; see
[REPLICA_ARCHIVE_SHIPPING.md](REPLICA_ARCHIVE_SHIPPING.md). Operator-driven
file transfer only, no automatic replication daemon, consensus, leader
election or promotion. No full distributed production claim.
