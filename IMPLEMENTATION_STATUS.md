# Current implementation status — ATOM DB 0.4.0

**Engineering checkpoint: 2026-12-26. Unreleased, not production-ready.** This is the short current status; [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md) is the detailed requirement-by-requirement ledger. [Historical version](https://github.com/mratom1/ATOM-DB/blob/f7684880a3338e2f722701f5e9cd2e68c74d254c/IMPLEMENTATION_STATUS.md) preserves earlier chronological checkpoints.

Latest tested engine: strict-PQ network election campaign and durable signed fixed-membership election control, independent verifying checkpoint authority and strict-PQ automatic replica follower, with bounded native/SQL relational batch updates retained. **318 tests passed, 0 failed, 15 intentionally ignored subprocess helpers** across the release unit, integration and serial relational TLS suites. Tested on Linux x86_64 release with `server-pq`. No-default and classical server compile checks; independent signed pin admission, live multiple-target following, offline retry/restart, revocation and exact recovery passed. Prior/current binary exchange and strict remote prepared batch remain verified. [Unit](qa_reports/linux-election-network-unit.txt), [integration](qa_reports/linux-election-network-integration.txt), [serial TLS](qa_reports/linux-election-network-tls-serial.txt), [latest test report](DISTRIBUTED_RANGE_ROUTING_TEST_REPORT.md#strict-pq-network-election-campaign-2026-12-26).

| Area | Working, tested scope | Outstanding |
|---|---|---|
| Native engine | Independent paged B+ tree, typed SQL, native CRUD, bounded caches, durable COW writes, encrypted compaction | Safe online page recycling, streaming LOBs, wider memory profiles |
| Transactions | Local atomic scripts/savepoints, immutable snapshots, exact point and bounded primary-key range MVCC; remote atomic batch | Full logical WAL, general predicate MVCC and old-version reclamation, interactive remote transaction sessions, broader concurrency |
| Recovery | Encrypted intent journal, full backups, authenticated physical incremental PITR by generation/recorded time, resumable independent replica archive restore | Logical redo/PITR, automatic retention and cross-host signed manifest delivery, power-loss and cross-platform durability |
| Distributed | Signed static raw partition ownership/router; authenticated archive shipping, explicit strict-PQ network pull and signed-target automatic follower with separate automatic verifying authority; fixed-membership durable election certificates and strict-PQ election-only operator campaigns | Replicated-log consensus, heartbeat and broader replication transport, writer fencing, writable promotion/failover, rebalancing, distributed transactions/SQL |
| SQL and indexes | Prepared CRUD, B+ range/secondary, hash/composite/partial/covering/full-text subsets, joins/aggregation/sort, typed schema/constraints | Broader SQL expressions/joins, cost optimizer, composite ranges, general query memory/spill/limits |
| Security | Authenticated encrypted pages, backups and journals, password/key file, DEK rotation via quiesced cutover, strict PQ TLS and account proof/lifecycle, RBAC | Nonblocking rekey, certificate renewal/revocation, external trusted anchors, secure OS key custody, independent audit |
| SDKs/Studio | Real C, Rust, Dart, JNI, Python, Go, Node and .NET integration; Windows Studio preview | Complete typed/remote SDK parity, current packages/installation verification, Studio remote/cluster and other OS runtimes |
| Migration/QA | Native/CSV/JSONL and scoped SQLite migration, hostile file/fuzz/crash tests, measured 100M raw and 10M replica workloads | MySQL/PostgreSQL/MongoDB/Parquet migration, larger fuzz/stress, 1B and distributed benchmark; Windows/Android current regression and Apple/WASM runtime |

## Latest measurable work

- Strict-PQ network election campaign: three independent real TLS listener processes, pinned leaf and node signer, minority partition, abrupt restart, conflicting campaign, signed-frame tamper and failed floor withholding verified. Operator-triggered only; no replicated log, writable promotion or leader lease.

- Fixed-membership durable election control: independently pinned ML-DSA-65 membership, persistent term/single exact vote, authenticated majority certificates, crash/restart/rollback/partition message-delivery proof with separate node stores and CLI processes. No replicated-log consensus, live transport or writable promotion claim.

- Separate strict-PQ automatic verifying authority discovers exact committed bounded bridges, imports an independently authenticated native suffix before signing, resumes an unsigned durable local prefix, and serves independently enrolled followers through signed manifests; actual three-process exact recovery and revocation passed. No consensus or automatic cross-host manifest transport claim.

- Independent ML-DSA-65 authority signs exact native checkpoint targets; strict-PQ follower applies published targets automatically, rejects conflicting intermediate pins before publication, resumes after transient offline failure/restart and stops on account revocation. Real independent server/follower processes and exact Unicode recovery verified. See [replica verification](REPLICA_ARCHIVE_SHIPPING_TEST_REPORT.md).

- Batch update now coalesces unindexed native and consecutive same-table point SQL writes. 1M exact matched workload: 163,843,000 → 709,112 byte delta, 7.997 → 0.185 s update. 10M all rows exact: previous 2,048,031,752 → 6,984,280 byte delta (99.66% lower), 3.756 s update and 45.660 s pull/import. [Measured benchmark](qa_reports/linux-batch-update-bench.txt). Indexed updates still use per-row maintenance; no arbitrary-predicate or universal latency claim.
- Strict-PQ network replica pull, revocation, independent pinning and exact restore remain verified; [prior per-row baseline](qa_reports/linux-replica-pull-bench.txt) and the optimized comparison above use the same record workload.
- Replica recovery: actual Linux 10 million records, 100,000 updates; initial encrypted bundle 571,147,488 bytes and update bundle 5,722,696 bytes. Both historic and current restores checked every value. File transfer was operator-driven, not automatic consensus or WAN replication.
- Prior range MVCC: 800/800 disjoint transactions committed at 10M, exact reopened data; not arbitrary SQL predicate MVCC.
- Prior measured 100M raw authenticated journal benchmark and 20M typed rows; different workloads cannot be compared as one performance guarantee.
- Windows and Android have earlier native runtime/build evidence; latest whole-source Windows/Android regression is not yet verified. Apple and WASM runtime are not verified. Current private SDK prerelease asset upload was incomplete, so do not advertise installable release assets.

## Current work and release gate

Next native engineering: complete transaction/version lifecycle and replicated-log consensus/writer fencing, automatic retention and cross-host signed manifest delivery. Broader indexed updates, reclamation and SQL workloads remain separate. Continue SQL/SDK/platform and benchmark work after dependency gates. No production release until durability, security, deployment, SDK and real application tests are satisfied. See [ROADMAP](ROADMAP.md) and [KNOWN_LIMITATIONS](KNOWN_LIMITATIONS.md).
