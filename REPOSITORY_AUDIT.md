# ATOM DB 0.4.0 repository audit — development continuation

This audit covers all master-spec subsystems, separates implementation from verification, and supersedes outdated status statements. This is not a production release or independent security certification. Existing .atomdb versions, encryption formats, user data and offline operation are preserved. No external DB engine is used for storage.

| Subsystem | Source and entry points | Executed evidence / remaining scope |
|---|---|---|
| Independent data/storage | src/lib.rs, src/relational.rs, src/record_stream.rs, src/compact.rs; CLI src/main.rs | STORAGE_FORMAT.md, BENCHMARKS.md, tests/storage.rs, tests/relational.rs. Slotted COW B+ tree, checked u64, bounded cache, overflow, typed catalog; no automatic page reclamation, streaming objects beyond 16 MiB, fixed-record specialization. |
| ACID and crash recovery | src/journal.rs, src/pitr.rs, src/lib.rs, src/relational.rs, src/snapshot.rs, src/mvcc_points.rs, src/recovery.rs; rel-journal-* and new snapshot commit_if_current | RELATIONAL_JOURNAL_TEST_REPORT.md, ENCRYPTED_COMMIT_JOURNAL_TEST_REPORT.md, tests/savepoints.rs, tests/snapshot.rs. Authenticated Unix intent COW publication, crash child process fixtures, atomic multi-statement local/remote, immutable old snapshot, conservative generation commit and fine-grained validated explicit point and bounded primary-key range transactions. Authenticated physical COW page redo archives and explicit generation and recorded-time restore; full logical WAL/continuous PITR, predicate MVCC, parallel physical writers, old-version GC, multiprocess concurrency and cross-platform journal durability not finished. |
| Key security / lifecycle | src/encryption.rs, src/encrypted_file.rs, src/rotatable_envelope.rs, src/rotation.rs, src/managed_rotation.rs, src/compact.rs, src/rollback_anchor.rs, src/backup.rs | LIVE_ENCRYPTION_TEST_REPORT.md, ROTATABLE_CREDENTIALS_TEST_REPORT.md, ROLLBACK_ANCHOR_TEST_REPORT.md. At-rest XChaCha20-Poly1305, Argon2id, optional external key, online KEK rewrap; actual fresh-DEK encrypted copy with exact logical verification and new physical identity. Managed Unix identity-preserving fresh-DEK cutover under shared handle and explicit pending-intent recovery now implemented; nonblocking rotation, secure hardware stores/erasure, external monotonic service remain incomplete. |
| Account keys and remote auth | src/server.rs, src/pq_identity.rs, src/account_lifecycle.rs, src/account_reload.rs, src/account_activation.rs, src/bin/atomdb-server.rs | OWNER_KEY_TEST_REPORT.md; ACCOUNT_KEY_LIFECYCLE.md. State-bound new-key proof, staged rotate/recover/revoke/add, trusted local live reload with drained old commands and session epoch invalidation; optional Unix authenticated durable activation history rejects retired-key/config replay against independent ancestor checkpoint. Remote role mutation and hardware-backed trust remain pending. |
| PQ transport/certificates | src/pq_tls_policy.rs, src/server.rs, src/ffi.rs; strict config/connect, CLI strict flag, Python strict selector | PQ_CERTIFICATE_POLICY.md and tests/pq_certificate_policy.rs. Explicit no-fallback strict hybrid TLS plus restricted ML-DSA-65 X.509 and handshake signature profile; classical-PKI hybrid retained only under old profile. CRL/OCSP, automated renewal and independent crypto review remain. |
| SQL and indexes | src/sql.rs, src/sql_analytics.rs, src/sql_join.rs, src/sql_sort.rs, src/relational.rs, src/fulltext.rs, src/constraints.rs, src/foreign_keys.rs | SQL_COMPATIBILITY.md and named tests/benchmarks for persistent index, aggregate, join, external sort, typed values, FK and schema evolution. New atomic remote batch expanded read operators authorized by persistent table ID; DDL denied remotely. Broader SQL aliases, expressions, ordered composite, generalized cost planner, distributed execution and richer schema evolution remain. |
| Hostile inputs / fuzz / fault injection | src/lib.rs, src/fuzz_regression.rs, fuzz/, tests/hostile_files.rs, tests/property_model.rs | See coverage report and earlier FUZZ_PROPERTY_REPORT.md. Coverage-feedback instrumentation, CRC-valid malformed page cases, traversal budget. No exhaustive corpus or hardware power failure proof; independently trusted storage and process controls required. |
| Developer integration | include/atomdb.h, src/ffi.rs, sdk/{python,go,node,dotnet,android,dart,c}, examples/developer, tools/qa, tools/package_linux_sdk.py | SDK_INTEGRATION_TEST_REPORT.md is previous verified Linux package. New batch Python/C, strict PQ cert Python/C and migration examples verified separately. Latest cross-OS native packages, extended typed/async API and Java/Dart remote wrappers pending; Windows and Android earlier tests not evidence for this exact code. |
| Admin UI | studio/lib, studio/test; Flutter | STUDIO_TEST_REPORT.md records real Windows branded UI and 4 tests. Remote management, full permissions/backup/migration administration, Android/macOS/Linux/iOS runtime/installer pending. |
| Migration | tools/migration/sqlite_to_atomdb.py, tools/migration/records.py, record schema and fixtures | MIGRATION_TEST_REPORT.md and tools/migration/RECORD_MIGRATION_TEST_REPORT.md. CSV/JSONL single-table typed import/export exact verification; direct PostgreSQL/MySQL/MongoDB/Parquet and multitable typed migration pending. |
| Deployment and distributed | src/bin/atomdb-server.rs, deploy/Dockerfile, .github/workflows | Existing verified loopback Linux native server; Docker recipe added, Docker/Podman absent on this host, no container runtime result. Independent native raw TLS static range router, read-only health probe and Unix signed static server-enforced partition ownership verified; no production cloud deployment, relational sharding, replication, consensus, cluster management, or distributed transactions. |
| Scale | benchmarks/, examples/journal_scale.rs, BENCHMARKS.md and per-subsystem reports | Earlier actual 100M dataset, authenticated-journal 100k/1M/10M/100M exact verification executed; see BENCHMARKS.md and benchmarks/journal-scale-linux-20261226.json. Billion-record and equivalent cross-engine cold-cache/mixed workloads not verified. Shared virtual host limits conclusions. |

Additional explicit boundaries: neither encryption nor public/private keys make offline copy of historical ciphertext impervious to compromise; authorized readers can copy visible data. Strict account proof validates an account, while certificate policy validates the server. Old AUTH3 stores, old backups and external anchors require separate trusted custody and revocation policy.

## Current executed verification

**Full Linux release regression: 242 passed, zero failed, seven intentional crash-child helpers ignored.** Exact command: `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 CARGO_BUILD_JOBS=2 cargo test --offline --locked --release --features server-pq -- --test-threads=1`; exit 0, transcript in qa_reports/linux-hardening-test.txt. Actual crash-parent tests did run; ignored child entry points are intentionally exercised by parents. Current embedded-only and classical server build checks exit 0. Version remains 0.4.0.

Focused executed verification on Linux x86_64 (Rust 1.90, AWS-LC, native disposable encrypted databases):
- `cargo test --offline --locked --release --features server-pq --test relational_tls_server explicit_remote_batch_atomic_prepared_acl_and_budget -- --nocapture`: 1 passed, 0 failed; 12.30s. Atomic prepared multi-statement, ACL preflight, duplicate/late budget rollback, new query operators.
- `cargo test --offline --locked --release --features server-pq --test snapshot -- --nocapture --test-threads=1`: 7 passed, 0 failed; 7.94s. Four concurrent optimistic clients committed exactly 200 increments (8 conflicts observed on this run), stale callback rejected and encrypted reopen exact; journaled relational write skew rejected, failed closure rolled back. Intentional panic fixture verified poisoning/reopen.
- `cargo test --offline --locked --release --features server-pq --test account_lifecycle -- --test-threads=1`: 2 passed, 0 failed; 36.00s. Actual CLI and TLS lifecycle/old credential rejection, preserved ACL, no-clobber and last-admin protection.
- `cargo test --offline --locked --release --features server-pq --test pq_certificate_policy -- --test-threads=1`: 2 passed, 0 failed; 23.04s. Real ML-DSA-65 root/intermediate/leaf, raw/relational strict connection and owner login, C ABI, signature/wrong-key/mixed-chain/wrong-host rejection. Explicit legacy compatibility verified. Python and CLI actual smoke also passed.
- Hardened LLVM feedback-directed campaign: 20,000 balanced inputs, 2,391 distinct instrumented edges, zero crashes, 19.475s. Earlier 5,000 inputs also passed. Direct instrumented hostile-file regressions 5/5. See FUZZ_TEST_REPORT.md. Not exhaustive.
- `ATOMDB_NATIVE_LIBRARY=... python3 tools/migration/test_records.py`: 8/8 against previous verified SDK and again 8/8 against final hardened native library (10.652s). 100k native encrypted CSV/JSONL migration exact verification; 37.107s import, 19.851s CSV export (see detailed scope in report).
- `cargo check --offline --locked --features server-pq --lib --bins --tests`, classical `--features server --lib --bins`, embedded `--no-default-features --lib --bins`: passed at focused checkpoint.
 Final hardened release library SHA-256: `6e0bb46ecb847b4a94407f1c131eb27733fd60a0e65b38d0fff2f0bf6de3e18a`.
- `python3 tools/qa/sdk_remote_e2e.py --library target/release/deps/libatomdb.so --languages python go node dotnet backend` (explicit toolchain flags as documented): Python atomic batch + rollback/strict hybrid, Go remote test, Node remote, C# remote and actual HTTP backend POST/GET/PATCH/DELETE all passed.
- Actual local native C ABI smoke, Go unit integration, Node embedded, C# embedded, Java JNI `-Xcheck:jni`, and Dart 3.11 analyzer/real embedded example all passed with final hardened native library. These are Linux x64 runtime results, not Android/Windows/macOS package/runtime proof. The exact hardened code also passed an actual Windows x64 MSVC embedded release cargo check (12.50s, no default features); C: initially critically full, then recovered; full Windows embedded library and CLI linked and 68 actual runtime tests passed, plus dynamic C ABI, CLI, and 13 Python migration tests after portability correction. Windows remote/PQ server and authenticated journal durability pending. See WINDOWS_HARDENING_QA.md.

New hardened Linux developer SDK also staged successfully with native release binaries, Python wheel, npm tarball, NuGet and Java JAR. Fresh wheel/npm/NuGet consumer installs without native path override each passed encrypted Myanmar text CRUD. See SDK_INTEGRATION_TEST_REPORT.md.

The previous Linux developer SDK was built and actually installed, not just source; its prerelease is https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.0-dev-20261226. That artifact does not contain this continuation until a new verified build is packaged.

Scale: 100,000,000 encrypted 64-byte raw records committed with authenticated intent journal, 1,000 updated, all 100M exact after reopen. Bulk commit 284.463366s; 10k indexed lookups P95 1.776ms; complete verify 152.643366s; 9,035,145,728 physical bytes; peak child RSS 76,284 KiB; wall 442.77s. Shared VM with concurrent activity, no controlled cold cache or comparative claim.

## Managed data-key and durable account activation continuation

New actual native source: `src/managed_rotation.rs`, `src/account_reload.rs`, `src/account_activation.rs`, and integrated CLI/server, FFI and Python. See MANAGED_DEK_ROTATION_TEST_REPORT.md and ACCOUNT_ACTIVATION_TEST_REPORT.md for targeted runtime/fault evidence and limitations. Managed fresh DEK is a verified quiesced live copy/cutover; older epoch remains recoverable, stable database identity and independent new DEK. Account activation history is durable Unix local control, not remote role administration; independently held exact ancestor checkpoint required to detect rollback/forks. Both features tested together with four concurrent remote clients and exact 202 rows across two rekeys, CLI and actual strict PQ TLS; current Linux C/Python managed native and installed wheel succeeded. Current Linux CSV/JSONL migration 8/8, SQLite 5/5. Latest Windows embedded native 49/0/2 and Python 13/13, C DLL/CLI and installed wheel verified, no managed or remote support. Scale and asset hashes in the linked reports.

Current embedded-only `cargo check --offline --locked --no-default-features --lib --bins` passed (15.25s); classical server `cargo check --offline --locked --features server --lib --bins` passed (12.89s, one unused-mut cfg warning); server-pq release build passed. Current four-language native remote SDK and actual HTTP backend E2E passed. Fresh Linux pip/npm/NuGet consumers independently opened the bundled native implementation. See SDK_INTEGRATION_TEST_REPORT.md.

Final current checkpoint: `253 native Linux release tests passed; 0 failed; 10 intentional child helpers ignored` (actual parent crash tests executed), `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 CARGO_BUILD_JOBS=2 cargo test --offline --locked --release --features server-pq -- --test-threads=2`, exit 0. Transcript qa_reports/linux-managed-durable-test.txt. New 50,000-input coverage-feedback campaign exited 0, 2,448 reached guards, zero crashes (54.721s), same bounded seven targets; see FUZZ_TEST_REPORT.md. Not a security certification.

## Generation PITR, point concurrency and shard routing continuation

Native source paths: src/pitr.rs + src/lib.rs commit hook/journal.rs source association; new CLI src/pitr_cli.rs, server local checkpoint controls; src/mvcc_points.rs child of snapshot.rs; src/distributed.rs and strict TLS leaf pre-auth pin in src/server.rs. Executed real native CLI and strict PQ server PITR tests (tools/qa/pitr_cli_e2e.py and pitr_server_e2e.py), exact historical/current recovery after 40 commits from four simultaneous remote clients, durable AUTH3 account controls and restart, guarded association rejects ordinary reopen and path alias output. Targeted point 9/9 in current final regression, including aggregate owner admission test; 100k records, 800/800 disjoint commits vs 100/800 baseline; see MVCC_POINT_TRANSACTIONS.md. Real strict pin-enabled distributed 4/4 and two separate process developer example exact native placement and reopen, wrong pin denied before password, stopped target explicit unavailable/no fallback. See DISTRIBUTED_RANGE_ROUTING_TEST_REPORT.md. Android actual API36 emulator JNI prior release exact commit native encrypted CRUD/Unicode/wrong credential/reopen actual APK verified (ANDROID_RUNTIME_QA.md), latest runtime and Apple pending. No production-ready assertion; full logical WAL, predicate MVCC/reclamation, portable server-side topology enforcement and consensus/replication, production OS packages/independent audit remain open.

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
