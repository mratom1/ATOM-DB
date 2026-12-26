# Implementation status — 0.4.0 (2026-12-24)

**Current consolidated status:** [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md) supersedes historical checkpoint status statements; product remains unreleased 0.4.0.

Versioned relational v2 catalog and independent B+ roots, 64-bit row/table IDs, typed Integer/Unsigned/Real/Boolean/Text/Blob and NULL, NOT NULL and primary ID uniqueness. Atomic COW multi-table transactions, typed row read/write/scan, exact integrity checker. Raw v1 mode unchanged, v2 explicitly separated; no automatic migration. Independent bounded SQL tokenizer/parser + streamed initial CRUD/COUNT, one entire atomic script with optional BEGIN/COMMIT/ROLLBACK; see SQL_COMPATIBILITY.md for exact semantics. CLI `rel-create`, `sql`, `sql-file`, `rel-check` tested with Myanmar Unicode. Not production-ready.

30 tests passed (5 unit, 6 relational integration, 19 storage integration; two ignored fixtures deliberately abort as subprocesses in parent crash tests). Cross-table same IDs, typed validation, invalid/duplicate rollback, commit and reopen, crash during unpublished roots and catalog creation, raw v1 compatibility, malformed catalog and typed row rejection, SQL actual result and atomic scripts passed. Linux release built. No cross-platform production claim.

Actual relational two-table benchmark: 200k, 2M and 20M rows, atomic bulk commit and every row exact validation after reopen. 20M total 10.829 seconds durable load, full integrity+value comparison 25.232 seconds, random lookup P95 0.0543 ms (warm/mixed; different workload than 64-byte prior raw). File 1,305,485,312 bytes. No billion-record v2 proof.

Dictionary QA 0.1.1 urgent user fix: Android Rust std 1.90 `try_lock` returns Unsupported; Android native Bionic `flock` implemented with fail-closed locking, unit-tested conflicting lock/release, linked on four ABIs. New same-signed APK version 2, Hello → မင်္ဂလာပါ, 20 original starter pairs added; user personal .atomdb path unchanged. Host tests verified exact Hello and persistence across seed replacement. Actual phone re-test pending. VPS unreachable from cloud, no deployment.

Next: persistent text/composite/unique/secondary indexes and richer typed constraints, independent multi-root v2 compaction/reclamation, SQL prepared statements/planner and execution operators; WAL/MVCC and encryption/server remain pending. Preserve 0.3.0 raw and current v2 formats.

## Earlier checkpoints
# Implementation status — checkpoint 0.3.0 (2026-12-24)

Independent Rust storage engine, same v1 on-disk format. Implemented bounded LRU immutable page cache replacing FIFO, portable slicing-by-eight CRC32C identical to existing format, streaming ordered RecordCursor, and verified offline `compact` copy with atomic no-replace destination publication. Source untouched, every result record compared, corrupted or degraded source rejected, existing destination refused. Unix directory sync; no in-place reuse/automatic vacuum yet. Old 0.2.0 binary reads the new file and compacted output; 0.3.0 reads/updates 0.2.0 files.

22 tests passed (3 unit + 19 integration; deliberately aborted child fixture invoked by parent, not counted as an extra pass). Prior regression suite plus CRC equivalence on random byte lengths and chunking, cursor exact order, compact source byte preservation, existing-destination refusal, corruption rejection and empty database. Release build and example passed. Actual 100k-record churn (five rounds, updates/deletes, 50k live) compacted 95,727,616 bytes to 4,485,120 bytes in 0.162s, every surviving key/value validated. This is ~95.3% reduction on a heavily churned file, not automatic compression.

100M sorted 64-byte records: 27.208s durable commit, 3.675M rows/s, 32.750s validating EVERY key and value, P95 random lookup 1.231ms, P50 0.018745ms. Similar prior synthetic runs 71.617s/70.166s. Up to 6.07x sorted loading versus separately measured SQLite 165.142s; SQLite is still faster in P95 and smaller for this workload. Virtual storage cache state variable; no general superiority claim. Actual JSON reports and comparator source included.

Next exact continuation: implement a versioned multi-root catalog format with backward-compatible v1 reader/explicit migration, typed row encoding and independent SQL tokenizer/parser/executor; design snapshot-safe free-list/online reclamation before overwriting any committed pages. Preserve existing format and user files. WAL/MVCC/encryption and production features pending.

## Prior checkpoints
# Implementation status — checkpoint 0.2.0 (2026-12-24)

Independent Rust .atomdb storage engine; still experimental, not a production DBMS. This update implements a bounded immutable read-page cache, transaction-private virtual-node staging with postorder append materialization, configurable logical-page budgets and exact streamed verification (one callback per record). No on-disk format change: 0.1.0 binary created/read 0.2.0 updates, and 0.2.0 read/updated the old file and verified an old-client subsequent commit. No old source/archive overwritten.

18 tests passed (2 unit + 16 integration; one ignored fixture deliberately aborts as launched by the parent process-crash test). New tests force one-page staging spills and rollback, exercise read cache bounds/hits and stale protection, thousand rewrites of one page materializing one page, and verify corruption is not masked by the cache. Full core suite and optimized release built. Verified backwards/forwards CLI compatibility.

Incremental synthetic 100k (1000 per durable commit) improved 14.528730s -> 1.931476s and 1,222,434,816 -> 19,148,800 bytes, ~7.52x speed and ~98.43% storage reduction, matching exact values upon reopen. Large sorted workload repeated with full-value verification: 100M load 70.166s, every key and all 64 value bytes verified in 58.592s, random lookup P95 2.842ms (regression from baseline 1.840ms; median improved). No general speed claim; further profiling needed. See BENCHMARKS reports.

Next: safe offline compaction using new destination with atomic publication and explicit backup, reclamation of obsolete committed pages with snapshot-safe free-list design, improve cache/CRC profile against comparator, then typed relational catalog and SQL planner. No WAL, MVCC, SQL, encryption, server or Studio yet.

## Previous checkpoint
# Implementation status — checkpoint 0.1.0 (2026-12-24)

Implemented in Rust: independent `.atomdb` page format, configurable pages, slotted leaves, overflow chains, 64-bit B+ tree, persistent CRUD, ordered range callbacks, sorted bulk load, copy-on-write commit/rollback, dual checksummed superblocks, file lock, integrity checker, bounded logical export/import and CLI. No existing engine or external runtime dependency. English/Myanmar developer preview guides and CI config included.

Tested on Linux x86_64 with Rust 1.90.0: 2 unit + 12 integration passed (one ignored helper is explicitly launched and aborted from the parent process-crash test). Randomized CRUD checked against BTreeMap; five page sizes, UTF-8 and overflow, range/cancellation, bulk/load then edit, duplicate order rejection, rollback and process-abort reopen, torn header/degraded write block, corruption rejection, lock and truncation refusal, streaming export/import Unicode/overflow roundtrip and rejection of corruption/truncation. Release build passed. Cross-platform CI config created, not yet run remotely. No Windows/macOS/Android build claimed.

100,000 / 1M / 10M / 100M sorted records loaded and fully integrity-checked; at 100M, bulk commit 71.617 s, integrity verification 87.349 s, random indexed lookup P95 1.840 ms. Benchmarks measure the experimental record layer, not SQL or production workloads. See BENCHMARKS.md and JSON reports. Main bottleneck observed: incremental COW file growth and slow update path relative to sorted bulk. Next: bounded cache + transaction-local page lifecycle, streaming IO/compaction; then catalog/query. See ROADMAP.md and KNOWN_LIMITATIONS.md. Security hardening and production features remain pending.

## Security upgrade checkpoint (unreleased 0.4.0)
Independent raw/relational full encrypted backup, authentication-only verification and non-destructive restore implemented in src/backup.rs; CLI and dedicated tests added. Existing database file format unchanged. See BACKUP_FORMAT.md and SECURITY_UPGRADE_CHECKLIST.md for framing and the complete audit/remaining gates. Tests are only marked as verified in the dated test report after they execute.

## Opt-in live page encryption checkpoint (unreleased 0.4.0)
Actual random-access encrypted backing and raw/relational create/open, offline encrypted copy/rekey, encrypted-origin backup/restore, no plaintext fallback, CLI prefix, tests and paired benchmark example. Legacy v1/v2 unchanged. See LIVE_ENCRYPTION_FORMAT.md for remaining threat-model and recovery limitations; test results only in LIVE_ENCRYPTION_TEST_REPORT.md.

## Encrypted compaction checkpoint (unreleased 0.4.0)
Non-destructive offline authenticated raw and relational copy-compaction, independent destination credentials/salt/identity/nonces, packed table+catalog roots, persisted byte-for-byte verification, no encrypted-to-plaintext downgrade, no-clobber publication, CLI and integration tests. See ENCRYPTED_COMPACTION.md and ENCRYPTED_COMPACTION_TEST_REPORT.md. Explicit damaged-header recovery remains next.

## Explicit encrypted recovery checkpoint (unreleased 0.4.0)
Read-only exclusive source lock, independently authenticated superblock inspection, explicit selected-generation new encrypted recovery with full live record verification, no source writes/in-place repair or automatic fallback. See ENCRYPTED_RECOVERY.md and ENCRYPTED_RECOVERY_TEST_REPORT.md. Anchored adversarial rollback prevention, arbitrary corrupt-page repair and online/WAL recovery remain pending.

## Numeric unique secondary index checkpoint (unreleased 0.4.0)
Persistent per-column numeric UNIQUE B+ trees, versioned ATCAT003 descriptors, atomic table/index/catalog maintenance, bounded create/rebuild and complete bidirectional integrity check, SQL index DDL and shared EXPLAIN/execution plan, encrypted backup/restore/compaction/recovery preserves indexes. See UNIQUE_NUMERIC_INDEX.md and UNIQUE_INDEX_TEST_REPORT.md. Nonunique posting trees, other index types, full query optimizer still pending.

## Nonunique numeric posting-tree index checkpoint (unreleased 0.4.0)
ATCAT004 mixed index descriptors, persistent distinct-value B+ tree plus separate posting B+ roots with full 64-bit row IDs, bounded group build, atomic nested COW mutation, equality/range SQL selection/EXPLAIN, complete integrity checks, encrypted snapshot and packed compaction/recovery preservation. See NONUNIQUE_NUMERIC_INDEX.md and NONUNIQUE_INDEX_TEST_REPORT.md. Other key/index types and optimizer remain pending.

## Exact TEXT hash equality checkpoint (unreleased 0.4.0)
ATCAT005 descriptors, standard BLAKE2b routing, inline singleton hash buckets and full-u64 collision/duplicate posting trees, exact-byte equality and uniqueness, atomic DML, encrypted snapshot/compaction/selected recovery preserve index, rule-based SQL EXPLAIN. See TEXT_EQUALITY_INDEX.md and TEXT_INDEX_TEST_REPORT.md. Composite/ordered-text/full-text/general optimizer remain pending.

## Native ABI v1 checkpoint
Real C-compatible ABI, opaque handles, raw CRUD/range callback, relational typed SQL and streamed callbacks, encryption password/optional key bytes, checked status and caller-owned buffers. See NATIVE_ABI.md. No production release until cross-platform QA; wrappers, server and distribution remain pending.

Dart FFI checkpoint: actual JIT and AOT smoke passed Linux; source wrappers and test details in DART_SDK_TEST_REPORT.md. Core unchanged. JNI and other language-specific wrappers remain future milestones.

JNI checkpoint: source C shim + Java API, typed prepared SQL and encrypted raw/relational CRUD, verified on Linux JVM with real native library. Android NDK/JNI specific evidence pending; core unchanged.

Rollback anchor checkpoint: real externally trusted exact ciphertext prefix verification, typed raw/relational APIs and CLI capture/verify, old snapshot and authenticated same-location replay detection. No product/storage version bump. External trusted store and atomic commit protocol not implemented.

Shared immutable COW read snapshots now implemented, with serializable writer closures and actual concurrent client threads. Snapshot batch callbacks allow writer interleaving; physical I/O remains mutex serialized, no multi-process/general MVCC/WAL. See SNAPSHOT_ISOLATION.md.

Optional authenticated raw COW commit-intent journal implemented on Unix, intent fsynced before superblock publish; explicit NEW-file redo recovery, exact appended ciphertext authentication/digest, no automatic in-place repair. Legacy no sidecar required, pending ordinary encrypted open fail-closed. See ENCRYPTED_COMMIT_JOURNAL.md; full logical WAL/PITR and cross-platform runtime pending; relational journal later implemented, see RELATIONAL_JOURNAL.md.

Security QA checkpoint: deterministic mutation fuzz 822k inputs, actual SQL rollback execution, 9,600 model operations and exact index checks; native decoder malformed length/initial generation/overflow hardening. No format/version change.

Optional rotatable encrypted ATOMENC2 envelope and actual live credential rewrap implemented for raw/relational, legacy v1 remains default/readable. Explicit torn-slot NEW-file recovery and non-destructive migration. No claim of true online data key replacement.

Opt-in actual TLS1.3 raw server (Rustls/ring classical), strict Argon2id users, database-level roles, bounded network frames/absolute deadlines/connections/auth-rate state, audit new private segments and verified client. Default embedded feature excludes TLS. See SECURE_TLS_RAW_SERVER.md. No relational/table ACL/remote SQL or public deployment yet.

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

## Current checkpoint (2026-12-26)

See CURRENT_FEATURE_MATRIX.md and STUDIO_TEST_REPORT.md. Primary keyset pagination, OFFSET, cooperative query control, local metadata and native owner-aware Studio are implemented. Linux 217 tests passed; Windows branded Studio analyzed, four tests passed, native DLL and x64 release built and launched. No version change or production certification.

## Post-quantum and migration checkpoint

Opt-in hybrid TLS1.3 X25519MLKEM768/AES-256-GCM with classical downgrade denied, detached ML-DSA-65 signed immutable snapshot API, Python base-type native embedded SDK, strict verify-before-publish SQLite migration. Actual 219 native release tests passed, zero failed, six intentional child helpers ignored; 5 Python migration checks passed. Full PQ certificate/owner authorization lifecycle, other database adapters and non-Windows Studio runtime remain pending. See linked feature matrix and reports. No version change.

## Owner-key authorization checkpoint

Verified database-pinned AUTH3 login requiring independently enrolled ML-DSA-65 key proof plus Argon2id password, strict no-password-only fallback, TLS exporter and single-use nonce, raw/relational ACL enforced. Actual 221 native release tests passed, six intentional helpers ignored; real OpenSSL PKCS#8 CLI interoperability passed. See OWNER_KEY_AUTH.md and OWNER_KEY_TEST_REPORT.md. Not yet live owner/admin user-management, certificate PQ enforcement, or complete revocation/recovery.

## Relational transaction journal checkpoint

Encrypted relational authenticated COW intent journal enabled through Rust, CLI, Unix C ABI/Python and dedicated server flag. Real subprocess crashes before intent, after intent and after header verified; exact schema/rows/index recovery to new file, wrong generation/mode/tamper denied, source unchanged. 224 full Linux server-pq tests passed, zero failed, seven crash-child helpers ignored. 1M encrypted records journaled insertion 10.649780s, equal file size to COW, exact values, indexes and reopen. See RELATIONAL_JOURNAL.md and RELATIONAL_JOURNAL_TEST_REPORT.md. Not full logical WAL or general MVCC.

## Local savepoint checkpoint

Relational SQL/Rust transactions support bounded nested named savepoints with deliberate partial rollback, catalog/history, rows/indexes, uncommitted auto-ID state and overflow pages preserved. Atomic script failure still rolls back the entire transaction. Journaled process-crash recovery verified after a deliberate savepoint rollback. Full Linux server-pq release 228 tests passed, zero failed, seven crash-child helpers ignored; classical feature check and five Python migration tests passed. See SAVEPOINTS.md and SAVEPOINT_TEST_REPORT.md. Remote session savepoints, general logical undo/WAL, full multiwriter MVCC and key lifecycle remain incomplete.

## Developer SDK checkpoint

Native remote C ABI (strict hybrid TLS capability, database-pinned optional ML-DSA proof, prepared bounded SQL and read-only query), real Python/Go/Node.js/C# embedded and remote SDKs; Java/JNI and Dart JIT/AOT rerun against latest native binary, C/C++/Rust examples executed. Linux x64 local pip wheel/npm tarball/NuGet package installed as clean consumer and native discovery verified; Go source module, Java JAR and Dart example verified. TypeScript compiler checked example. Actual loopback HTTP CRUD backend connects to strict key-auth relational server. Full 229/0/7 native release tests; other OS binaries/runtime, Java/Dart remote wrappers, extended types/async/pooling, broad DB migration and production certification remain pending. See DEVELOPER_QUICKSTART.md, DEVELOPER_QUICKSTART_MM.md and SDK_INTEGRATION_TEST_REPORT.md.

## Managed data-key and durable account activation checkpoint

Current 0.4.0 unreleased source implements real fresh-DEK identity-preserving managed journaled relational storage rotation via Unix directory-synced CURRENT epoch publication, explicit authenticated journal recovery to new epoch, and Rust/C/Python/CLI plus locally managed strict PQ server integration. Live account reload drains admitted operations, invalidates old sessions, persists authenticated AUTH3 activation and retired/reassigned key history with optional independent external checkpoint. Actual injected/child process crashes, candidate/old-key/config denial, exact logical verification, and concurrent strict-PQ remote developer clients verified. See MANAGED_DEK_ROTATION.md, MANAGED_DEK_ROTATION_TEST_REPORT.md, ACCOUNT_DURABLE_ACTIVATION.md, ACCOUNT_ACTIVATION_TEST_REPORT.md. Actual fresh DEK benchmark 10M 64-byte blob rows rekey 42.181541s (quiesced), 20.349343s post-reopen exact verify, peak RSS 67,424 KiB. Windows embedded current release 49 native tests + 13 migration tests passed; managed and remote unavailable on Windows. Full logical WAL/PITR, fine-grained MVCC/reclamation, no-downtime large rekey, broader SDK and platforms/distributed consensus remain unfinished. No production certification or unexecuted benchmark claim.

Final current checkpoint: `253 native Linux release tests passed; 0 failed; 10 intentional child helpers ignored` (actual parent crash tests executed), `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 CARGO_BUILD_JOBS=2 cargo test --offline --locked --release --features server-pq -- --test-threads=2`, exit 0. Transcript qa_reports/linux-managed-durable-test.txt. New 50,000-input coverage-feedback campaign exited 0, 2,448 reached guards, zero crashes (54.721s), same bounded seven targets; see FUZZ_TEST_REPORT.md. Not a security certification.

## Point MVCC, durable generation PITR and range-routing continuation

New `src/mvcc_points.rs` operates on retained immutable COW snapshots, validates exact observed point bytes at commit and staged explicit-ID operations against native constraints; nine focused Linux tests in final full regression including aggregate admission. Actual synchronized encrypted 100k record fixture showed 800/800 disjoint commits vs 100/800 whole-generation commits, no claim of 8x elapsed speed. Native `src/pitr.rs` physical base+delta archive with independently authenticated generation chain, source-associated guarded marker, exact recovered pages and native integrity, no-clobber to new identity. Real native CLI and strict PQ server four concurrent clients / 40 commit archive/checkpoint/recovery/restart tests passed. Static full unsigned domain authenticated range routing across independent native raw TLS stores, exact pre-auth server cert pin, no implicit fallback, health probes; 4/4 targeted integration tests and actual two-process executable example passed. Physical redo archive not full SQL logical WAL / wall-clock service, point isolation not general predicate MVCC or page GC, client sharding not replication/consensus/distributed transaction. Actual Android API36 x86_64 emulator installed APK and verified real JNI native raw/relational operations on previous verified exact source. Refer to detailed reports and final full regression evidence.

Final current integration checkpoint: **271 Linux release native tests passed, zero failed, 12 intentional child fixture helpers ignored**, real parent process-abort tests ran. Command `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 CARGO_BUILD_JOBS=2 cargo test --offline --locked --release --features server-pq -- --test-threads=2` exit 0; qa_reports/linux-pitr-mvcc-distributed-full.txt. 50k actual current coverage-guided inputs, 2,443 reached guards, zero crashes; current native build and existing SDK integration plus earlier mentioned guards verified. Native release binary SHA-256 CLI 8ace311b062635790e8834e73036559a22c90209d8ab01e7274150ae18b1c664; server d3f78f4a9148e24172ed6eae7a15ab59c223142d73fa9905ca06378b9cf8d3ab; libatomdb.so 91c97ae5464d7d21acb4a8835bd2498d78fdf9060ac5ed576e0a5200e4faee54; current distributed client b68fac012e91546955514a43e936a8e3886c75ef07f20dc1a78317ef0f0a0cb2. Full current Windows/Android compile blocked by desktop disconnected; prior exact verified Windows embedded and Android x86_64 runtime/ARM64 crossbuild remain prior scoped evidence. Native storage format and version unchanged; not production certified.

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
