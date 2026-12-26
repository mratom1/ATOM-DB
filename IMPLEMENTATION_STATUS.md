# Current implementation status — ATOM DB 0.4.0

**Engineering checkpoint: 2026-12-26. Unreleased, not production-ready.** This is the short current status; [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md) is the detailed requirement-by-requirement ledger. [Historical version](https://github.com/mratom1/ATOM-DB/blob/f7684880a3338e2f722701f5e9cd2e68c74d254c/IMPLEMENTATION_STATUS.md) preserves earlier chronological checkpoints.

Latest tested engine: strict-PQ authenticated remote replica pull. **295 passed, 0 failed, 14 intentionally ignored subprocess helpers** on Linux x86_64 release with `server-pq`. No-default and classical server compile checks passed. [Actual full test log](qa_reports/linux-replica-pull-full.txt), [latest test report](REPLICA_ARCHIVE_SHIPPING_TEST_REPORT.md).

| Area | Working, tested scope | Outstanding |
|---|---|---|
| Native engine | Independent paged B+ tree, typed SQL, native CRUD, bounded caches, durable COW writes, encrypted compaction | Safe online page recycling, streaming LOBs, wider memory profiles |
| Transactions | Local atomic scripts/savepoints, immutable snapshots, exact point and bounded primary-key range MVCC; remote atomic batch | Full logical WAL, general predicate MVCC and old-version reclamation, interactive remote transaction sessions, broader concurrency |
| Recovery | Encrypted intent journal, full backups, authenticated physical incremental PITR by generation/recorded time, resumable independent replica archive restore | Logical redo/PITR, automatic checkpoint/retention and continuous replication, power-loss and cross-platform durability |
| Distributed | Signed static raw partition ownership/router; authenticated archive shipping and explicit strict-PQ network pull | Automatic replication, consensus, leader election, failover, rebalancing, distributed transactions/SQL |
| SQL and indexes | Prepared CRUD, B+ range/secondary, hash/composite/partial/covering/full-text subsets, joins/aggregation/sort, typed schema/constraints | Broader SQL expressions/joins, cost optimizer, composite ranges, general query memory/spill/limits |
| Security | Authenticated encrypted pages, backups and journals, password/key file, DEK rotation via quiesced cutover, strict PQ TLS and account proof/lifecycle, RBAC | Nonblocking rekey, certificate renewal/revocation, external trusted anchors, secure OS key custody, independent audit |
| SDKs/Studio | Real C, Rust, Dart, JNI, Python, Go, Node and .NET integration; Windows Studio preview | Complete typed/remote SDK parity, current packages/installation verification, Studio remote/cluster and other OS runtimes |
| Migration/QA | Native/CSV/JSONL and scoped SQLite migration, hostile file/fuzz/crash tests, measured 100M raw and 10M replica workloads | MySQL/PostgreSQL/MongoDB/Parquet migration, larger fuzz/stress, 1B and distributed benchmark; Windows/Android current regression and Apple/WASM runtime |

## Latest measurable work

- Actual strict-PQ primary-to-follower CLI pull, explicit full-admin grant, exact pin/bootstrap/suffix/revocation/cleanup tests. Loopback network pull and independent restored relational rows verified at 10,000,000 rows. 10M measured 696,999,024-byte bootstrap, 2,048,031,752-byte physical update suffix, 82,100 KiB peak RSS and 521.691 s total. See the [executed benchmark](qa_reports/linux-replica-pull-bench.txt); per-row relational updates show COW write amplification, not guaranteed smaller deltas.
- Replica recovery: actual Linux 10 million records, 100,000 updates; initial encrypted bundle 571,147,488 bytes and update bundle 5,722,696 bytes. Both historic and current restores checked every value. File transfer was operator-driven, not automatic consensus or WAN replication.
- Prior range MVCC: 800/800 disjoint transactions committed at 10M, exact reopened data; not arbitrary SQL predicate MVCC.
- Prior measured 100M raw authenticated journal benchmark and 20M typed rows; different workloads cannot be compared as one performance guarantee.
- Windows and Android have earlier native runtime/build evidence; latest whole-source Windows/Android regression is not yet verified. Apple and WASM runtime are not verified. Current private SDK prerelease asset upload was incomplete, so do not advertise installable release assets.

## Current work and release gate

Next native engineering: reduce verified relational update amplification, automate trusted replica checkpoint/control, and complete transaction/version lifecycle and consensus. Continue SQL/SDK/platform and benchmark work after dependency gates. No production release until durability, security, deployment, SDK and real application tests are satisfied. See [ROADMAP](ROADMAP.md) and [KNOWN_LIMITATIONS](KNOWN_LIMITATIONS.md).
