# Remaining engineering and release gates

Current product source and stable SDK release are 0.4.2. Exact source 616673b passed 36 jobs across 13 release workflows; older checkpoints retain their original versions. Future releases require fresh exact-source verification. The [master specification](MASTER_SPEC.md) defines the complete scope; the [current matrix](CURRENT_FEATURE_MATRIX.md) records verified features and gaps. [Historical version](https://github.com/mratom1/ATOM-DB/blob/f7684880a3338e2f722701f5e9cd2e68c74d254c/ROADMAP.md) preserves the earlier detailed roadmap.

| Dependency order | Remaining gate | Required verification |
|---|---|---|
| 1 | Logical WAL/PITR or rigorously proven equivalent across supported platforms; general SQL MVCC, safe version/page reclamation, transactional checkpoints, stronger crash recovery | Real concurrent clients, interrupted commits, truncated/torn/tampered logs, exact recovery and regression |
| 2 | Security lifecycle: certificate renewal/revocation, secure custody, nonblocking DEK replacement, external trusted anchors and operational controls | Strict PQ no downgrade, key/revocation/restart tests, independent threat/crypto review |
| 3 | Cross-host signed manifest delivery/retention (automatic verifying authority and signed-target follower implemented), broader indexed mutation/reclamation optimization, authenticated remote client/SQL write protocol, dynamic writable topology and broader fault-stress (bounded covered prefix, inherited barrier, signed heartbeat and opt-in automatic fixed-membership raw leader failover actually tested; general relational replication pending), rebalancing and distributed transactions | Multiple actual independent processes/nodes, partition and failure tests, exact recovery; no silent split-brain |
| 4 | Full practical SQL/optimizer/index and resource management coverage, streaming interchange and external migrations | Correctness, malformed input, bounded memory/spill, equivalent workload comparisons |
| 5 | SDK typed/remote parity and integration packages, Studio remote/cluster/admin and localization, platform runtime builds | Real third-party sample applications on Linux/Windows/Android/macOS/iOS and WASM where feasible; test installs and upgrades |
| 6 | Scale/performance and release hardening | Actual 100k/1M/10M/100M/1B tests as hardware permits, mixed workloads and comparable durability, sustained/fuzz/crash tests, signed/verified packages, release blockers documented |

Complete and verify each dependent feature before claiming production readiness. Do not bump the product version during unfinished work. Never replace the native engine with another database. Preserve backward compatibility, offline operation, and existing user data. No destructive repairs without explicit approval. Update the existing status and matrix, link actual evidence, and avoid duplicating status in new Markdown files.

## မြန်မာလို အနှစ်ချုပ်

Data integrity နှင့် crash recovery ကို အရင်ဦးစားပေးထားသည်။ Native storage/transaction/encryption နှင့် replica အောင်မြင်မှုနှင့် native raw automatic failover အပေါ် general relational replication၊ full logical WAL/PITR၊ MVCC၊ SQL၊ SDK၊ Studio နှင့် OS တစ်ခုချင်းစီကို ဆက်တည်ဆောက်ရမည်။ Reproducible test အောင်မှသာ အလုပ်လုပ်ပြီးဟု သတ်မှတ်မည်။
