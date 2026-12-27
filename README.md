# ATOM DB

Independent, Rust-native database engine for embedded applications and experimental TLS servers. No SQLite, PostgreSQL, MySQL, MongoDB or other database engine is used as storage. Embedded operation stores data locally without an account, internet connection or central ATOM service. Self-hosted server/distributed operation uses the developer's own configured endpoints; no mandatory relay through the ATOM project owner's server, and no owner-server access to user data is needed. An optional separately chosen hosting service is not part of the core data path.

[![Core CI](https://github.com/mratom1/ATOM-DB/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/mratom1/ATOM-DB/actions/workflows/ci.yml)

**Unreleased 0.4.0. Not production-ready.** Verified public cross-platform checkpoint [34d0f97](https://github.com/mratom1/ATOM-DB/actions/runs/52108177828): Linux 317, Windows 283, macOS 316 test passes, zero failures. Counts are executions across platforms, not 916 distinct tests. Feature-gated server/PQ and platform-specific tests are documented separately. The live CI badge tracks subsequent pushes.

မြန်မာ။ 0.4.0 ကို မဖြန့်ချိသေးပါ။ အထက်ပါ checkpoint တွင် Linux၊ Windows၊ macOS စစ်ဆေးမှုအားလုံး အောင်သည်။ Platform အားလုံးတွင် ပြန်စစ်ထားသည့် tests စုစုပေါင်း 916 ကြိမ် အောင်မြင်ခြင်းဖြစ်ပြီး test အမျိုးအစား 916 ခုဟု မဆိုလိုပါ။ Production-ready အဖြစ် မသတ်မှတ်သေးပါ။

## Start here

- [Implementation status — what works and what is left](IMPLEMENTATION_STATUS.md)
- [Detailed feature matrix against the master specification](CURRENT_FEATURE_MATRIX.md)
- [Developer quickstart (English)](DEVELOPER_QUICKSTART.md) · [မြန်မာ](DEVELOPER_QUICKSTART_MM.md) · [မြန်မာ User Guide](USER_GUIDE_MM.md)
- [SDK integration](SDK_GUIDE.md) · [SQL compatibility](SQL_COMPATIBILITY.md)
- [Security](SECURITY.md) · [Current limitations](KNOWN_LIMITATIONS.md)
- [Architecture](ARCHITECTURE.md) · [Storage format](STORAGE_FORMAT.md) · [Benchmarks](BENCHMARKS.md)
- [Remaining development gates](ROADMAP.md)

The individual feature specifications and test reports are evidence/reference documents, not competing status trackers. Use the implementation status and feature matrix for current progress.

## Download embedded developer previews

Successful **main** core [GitHub Actions runs](https://github.com/mratom1/ATOM-DB/actions/workflows/ci.yml) can provide platform-specific embedded SDK archives under Artifacts: native CLI, dynamic/static C ABI library, C header, Python SDK, dependency license inventory, checksums and packaged runtime smoke results. These are development previews, not production installers or server/cluster distributions. Use an archive from a successful run for your own OS/architecture; the short Git SHA is included in its name. Artifact retention is limited.

မြန်မာ။ GitHub Actions အောင်ထားသော main run မှ Artifacts အောက်တွင် OS အလိုက် embedded SDK preview ကို ရယူနိုင်သည်။ CLI၊ native C library၊ Python SDK၊ checksum နှင့် အစစ်အမှန် packaged smoke test ရလဒ် ပါသည်။ Production installer သို့မဟုတ် distributed server release မဟုတ်ပါ။

## Build and test

Rust 1.90.0, locked dependencies:

```sh
rustup toolchain install 1.90.0 --profile minimal
cargo +1.90.0 fetch --locked
cargo +1.90.0 test --locked --offline --features server-pq --release -- --test-threads=1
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

**Measured:** native specialized encrypted mode4 stored and re-verified 1,000,000,000 actual 8-byte contiguous-key records (99.15 s durable build, 58.88 s exact readback, 8.01 GB, 65.26 MiB peak process RSS). See [workload and limits](BENCHMARKS.md#actual-1000000000-record-encrypted-dense-snapshot--2026-12-26). This is not a general mutable SQL workload.

## Source and packaging

Native engine and CLI: `src/`; language bindings: `sdk/`; Flutter Studio: `studio/`; deployment examples: `deploy/`. Platform-specific runtime evidence is recorded separately in the matrix. The archive contains no Git remote or separate open-source license; the owner controls distribution. Current full production installers, universal SDK packages and Apple runtime verification are not yet complete.

Latest engine evidence: [release verification logs and report](TEST_REPORT_DISTRIBUTED.md#inherited-committed-prefix-signed-heartbeat-and-native-automatic-failover--2026-12-26) and [replica verification](TEST_REPORT_DISTRIBUTED.md#doc-replica-archive-shipping-test-report), including actual opt-in three-node native raw automatic leader failover, signed heartbeat, inherited barrier and covered prefix, online quorum-only native raw application, exact historical committed catch-up and safe older uncommitted conflict repair, signed raw-batch membership, quorum-only encrypted native apply and atomic marker, encrypted replicated-log entries and majority commit proofs, strict-PQ network append/ACK/commit receipts and election campaigns and fixed-membership durable majority election certificates, automatic independent native-verifying checkpoint authority, signed-target strict-PQ follower, offline retry and restart, revocation, exact recovery and bounded native/SQL batch updates.

## Detailed documentation

- [Distributed system, MVCC and replica details](DISTRIBUTED_DETAILS.md)
- [Security, encryption and recovery details](SECURITY_DETAILS.md)
- [SQL, data types, indexes and schema details](SQL_DETAILS.md)
- [Distributed and recovery verification reports](TEST_REPORT_DISTRIBUTED.md)
- [Engine and SQL verification reports](TEST_REPORT_ENGINE.md)
- [SDK, platform and migration verification reports](TEST_REPORT_SDK.md)
- [Security and fault-injection verification reports](TEST_REPORT_SECURITY.md)

## မြန်မာလို အနှစ်ချုပ်

ATOM DB သည် Rust ဖြင့် ကိုယ်ပိုင်တည်ဆောက်ထားသော database engine ဖြစ်ပြီး SQLite၊ PostgreSQL၊ MySQL စသည့် database များကို အတွင်းမှာ ပြန်သုံးထားခြင်းမဟုတ်ပါ။

- Embedded mode တွင် ဖုန်း၊ ကွန်ပျူတာမှ internet မလိုဘဲ app ထဲမှာ သိမ်းနိုင်သည်။
- Server mode တွင် developer သည် ကိုယ်ပိုင် server မှာ ATOM DB တင်ပြီး client များနှင့် TLS ဖြင့် ချိတ်နိုင်သည်။
- Distributed mode သည် သူတို့ကိုယ်ပိုင် node များကြား data များ ခွဲသိမ်း/အတည်ပြုခြင်း ဖြစ်သည်။ ATOM DB ပိုင်ရှင်၏ server ကို မဖြစ်မနေ ဖြတ်သန်းခြင်း၊ user data ကို ပိုင်ရှင်ဆီ ပို့ခြင်း မလိုအပ်ပါ။

လက်ရှိသည် မထုတ်ရသေးသော development build ဖြစ်သည်။ [လုပ်ဆောင်မှု အခြေအနေ](IMPLEMENTATION_STATUS.md) နှင့် test မှတ်တမ်းများကို ကြည့်ပါ။


Database migration uses one auto-detect entry point for SQLite files and PostgreSQL/MySQL/MariaDB/MongoDB connection strings. See [Migration guide](MIGRATION_GUIDE.md) for supported native mappings, explicit compatibility reports, encrypted no-clobber verification and connector requirements. Source database engines are never used as ATOM DB storage.

မြန်မာ။ SQLite၊ PostgreSQL၊ MySQL/MariaDB နှင့် MongoDB မှ data ပြောင်းရွှေ့ရန် common auto detect migration tool ပါရှိသည်။ မကိုက်ညီသည့် SQL/index/constraint semantics များကို report ဖြင့် ဖော်ပြပေးသည်။
