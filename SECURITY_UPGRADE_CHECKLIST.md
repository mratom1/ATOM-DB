# Production-ready engine upgrade — implementation checkpoints

**Current consolidated status:** [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md) supersedes historical checkpoint status statements; product remains unreleased 0.4.0.
**Historical baseline ledger, not the current implementation status.** Use SECURITY.md, CURRENT_FEATURE_MATRIX.md, and REPOSITORY_AUDIT.md for current claims. Entries below were recorded during the earlier upgrade and have deliberately remained as evidence of prior gaps.

Base audited: ATOM DB 0.4.0 commit 0b5d7ba19c062f273fc6f640c54f52aa698abd5e.
The engine remains experimental; this is not a production-readiness declaration.
No existing database format change; raw v1 and relational v2 continue to use the same reader and writer.

| Requirement | Source/audited baseline | Current deliverable or exact next work |
|---|---|---|
| Independent page engine and storage | src/lib.rs COW slotted pages, 64-bit IDs, B+ tree, CRC; historical pages accumulate | Keep format v1/v2; free page reclamation requires crash-safe snapshot accounting; migration fixtures and fuzzing pending |
| Embedded offline/portable | Db/RelDb, exclusive cooperating writer lock | Offline preserved; cross-platform/hostile-lock validation pending |
| SQL parser/query engine | src/sql.rs independent basic CREATE/INSERT/SELECT/UPDATE/DELETE/COUNT/BEGIN/COMMIT/ROLLBACK, simple predicates | Prepared typed scalar binding integrated from separately verified patch; complete SQL semantics, optimizer/stats, joins/grouping/sort/spill, cancellation, index-aware plans pending |
| Types/constraints | src/relational.rs basic typed columns, NULL, primary ID, NOT NULL | FK/CHECK/defaults/decimal/date/UUID/JSON semantic validation pending |
| Persistent indexes | Per-table primary B+ tree with range traversal | Persistent numeric unique and nonunique posting B+ secondary indexes and collision-safe text hash equality, transactional DML and full checks; composite/ordered-text/generic hash/partial/covering/full-text pending |
| ACID | COW header publish and exclusive file lock; regression tests simulate process abort and invalid headers | WAL/MVCC/isolation/savepoints/deadlocks/parallel readers/writers/checkpoints/real fault injection pending |
| Resource limits | 8 MiB default logical cache/staging, max 64 MiB each, value max 16 MiB | Global RSS/queries and disk quotas, streaming large blobs, backpressure and server limits pending |
| Authentication of encrypted data | Original CRC32C only accidental damage detection | Authenticated offline snapshot archives plus opt-in live page/superblock AEAD; see LIVE_ENCRYPTION_FORMAT.md |
| Password/key file | None | Archive requires nonempty password; optional independent exact 32-byte external secret; random salt/nonce prefix; no plaintext secret CLI argv. Opt-in new encrypted format and offline non-destructive migration/rekey implemented; secure platform key stores and online rotation pending |
| Encryption and key rotation | None | Archive contents authenticated/encrypted. New random key derivation for each archive; live page/index/COW disk pages encrypted in protected mode; WAL/query temp encryption and online key rotation pending |
| Backup/restore | Raw record export/import only; offline compaction validates | Offline full committed-byte snapshots including relational data; verification; checked no-overwrite restore. Incremental/PITR/online/server backup/repair pending |
| Security threat model | No secure network, no crypto | Archive threat model in SECURITY.md, not independently audited. Raw live DB remains plaintext; CRC not adversarial security |
| Server/client-server | None | Rust bounded encrypted network protocol, TLS, authentication, RBAC, pooling, rate limiting, audit pending |
| Distributed | None | Partitioning/sharding/replication/consensus/failure recovery/distributed transactions pending |
| SDK/platform | Rust API and CLI; separate dictionary experiment, not general SDK | Stable C ABI, Dart FFI/JNI/native languages, documented memory ownership pending |
| Management studio | None | Flutter Studio multi-platform, virtualized data grid, schema/permissions/query/backup UI pending |
| Imports/exports | Raw binary record stream | Streaming CSV/JSON/JSONL/SQL/Parquet and migration tools pending |
| Scalability benchmarks | Synthetic 100M sorted test, 64-byte values, historical comparative results | No new throughput or billion-record claim. Mixed/cold workloads, 1B, distributed, memory and security overhead profiling pending |
| Testing/CI | Existing storage+relational regressions, Linux evidence; CI matrix source | New backup tamper/credential/restore tests; add fuzzing, concurrent/fault and long-running tests; cross-platform results after actual CI |
| Release | Unreleased 0.4.0 | Keep version; no production release or package claims until gates pass |

## Continuation priority
1. Run storage/relational regression tests and new backup tests on Linux, Windows and macOS; publish only actual results.
2. Add independent archive malformed-input fuzzing and resource bounds for untrusted files. Review third-party dependency security advisories and commission an independent security review before production.
3. Design a separately versioned authenticated random-access page format: a password/keyfile-derived wrapping key, authenticated key envelope, per-page AEAD with page ID and format metadata, unique crash-safe nonce allocation, authenticated superblocks, rollback threat model and crash-consistent key rotation. Never use a sequential backup envelope as the live DB random access format. Define migration from v1/v2 with non-destructive verification and explicit no-downgrade semantics.
4. Implement encrypted WAL, authenticated checkpoints, encrypted temporary execution state and backups, MVCC/transaction concurrency; validate crash consistency and power-failure cases.
5. Implement server auth/TLS/RBAC/rate limiting and resource-aware execution; advanced indexing and SQL semantics; broader SDK and Studio only on verified core.

Next after opt-in live encryption: independent threat-model review, authenticated root/rollback anchoring design, WAL/MVCC/online rotation and in-place/online encrypted reclamation. Offline encrypted raw/relational copy-compaction and explicit surviving-superblock recovery implemented. Do not claim active adversarial replay prevention.

Optional externally trusted exact encrypted checkpoint now implemented, with full integrity and digest verification; no secure store, automatic advancement or anti-rollback guarantee if both file and token controlled by attacker. See ROLLBACK_ANCHOR.md.

Authenticated encrypted write-ahead COW commit-intent journal implemented for raw Unix writer and explicit NEW-file recovery. Full general WAL, relational and cross-platform verified writer remain incomplete.

Seeded mutation/model property security regression added: 822k malformed/structured cases across native header/page, typed catalog/rows/index buckets, SQL parsing/execution, anchor and actual journal AEAD; 9,600 model operations over 1,200 transactions. Decoder guards wrong physical length, impossible zero-generation state, offset overflow. See FUZZ_PROPERTY_REPORT.md. Coverage-guided fuzzing and independent review pending.

Credential/KEK live rewrap implemented for opt-in ATOMENC2; actual online data key replacement, historical wrapper revocation, secure storage erasure and combined external-anchor atomic advancement remain incomplete.

Server security vertical: real TLS1.3 raw network operations, verified client cert/hostname, salted Argon2id credential verification, database-level read-only/writer/admin, rate limiting, audit metadata, bounded resource/deadline behavior. Relational/table-level ACL, server SQL, live account CRUD and production deployment pending.

### Relational TLS checkpoint

Optional default-off `server` feature: authenticated TLS 1.3 relational single-statement prepared access, parsed AST persistent table-ID ACL, separate ALPN from raw mode, bounded typed streaming, read-only/writer/admin enforcement and local cancellation. See [relational TLS protocol and limitations](SECURE_RELATIONAL_TLS_SERVER.md). This is not connection pooling, distributed SQL, full role/privilege administration, or arbitrary-query cancellation; see scope and actual test report.
