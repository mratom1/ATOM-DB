# ATOM DB

Independent, Rust-native database engine for embedded applications and experimental TLS servers. No SQLite, PostgreSQL, MySQL, MongoDB or other database engine is used as storage. Embedded operation stores data locally without an account, internet connection or central ATOM service. Self-hosted server/distributed operation uses the developer's own configured endpoints; no mandatory relay through the ATOM project owner's server, and no owner-server access to user data is needed. An optional separately chosen hosting service is not part of the core data path.

[![Core CI](https://github.com/mratom1/ATOM-DB/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/mratom1/ATOM-DB/actions/workflows/ci.yml)

**0.4.0 developer preview — Apache-2.0.** All eight native embedded SDK target packages have passed their applicable CI build/runtime gates: Windows/Linux x64 and ARM64, macOS Intel and ARM64, Android AAR with actual API36 x86_64 emulator, and iOS XCFramework with actual ARM64 iPhone simulator C ABI smoke. All eight downloads were independently checksum-verified. See [current platform evidence](CURRENT_FEATURE_MATRIX.md#platform-evidence--do-not-conflate-earlier-os-tests-with-latest-source) and [Releases](https://github.com/mratom1/ATOM-DB/releases). Physical mobile devices, fully verified server/Studio distributions, browser-native offline storage and complete production security gates remain distinct and are not certified.

မြန်မာ။ 0.4.0 သည် Apache-2.0 အောက်ရှိ အများသုံး developer preview ဖြစ်သည်။ Desktop OS/architecture ၆ မျိုး၊ Android AAR နှင့် iOS XCFramework စုစုပေါင်း native SDK package ၈ မျိုးအတွက် CI အောင်ပြီး download ပြန်လုပ်၍ checksum အကုန်စစ်ထားသည်။ iOS iPhone simulator နှင့် Android x86_64 emulator အစစ်တွင် run စမ်းပြီးဖြစ်သည်။ ဖုန်းအစစ်၊ browser offline runtime၊ server/Studio နှင့် production security gate များကို [current matrix](CURRENT_FEATURE_MATRIX.md) တွင် အမှန်အတိုင်း ဖော်ပြထားသည်။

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

Native engine and CLI: `src/`; language bindings: `sdk/`; Flutter Studio: `studio/`; deployment examples: `deploy/`. Source and existing core are licensed under [Apache-2.0](LICENSE); see [NOTICE](NOTICE) and the third-party license inventory in binary packages. Current previews are native embedded developer SDKs, not full production installers or server/cluster distributions.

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

## License and business model

[Apache License 2.0](LICENSE) permits personal and commercial use, modification, bundling and redistribution under its conditions, including preserving applicable attribution and license notices. The license also includes a patent grant under its terms. Third-party software retains its own license. ATOM DB embedded and self-hosted core require no license key, paid account, internet connection or mandatory owner-operated server. No existing core feature is made paid by this license.

Planned **optional** commercial offerings: supported deployments and migration assistance, paid management/automation tools, enterprise support, and optional managed hosting charged according to the resources/support purchased. These are proposed business offerings, not currently sold or promised services. Pricing and service terms will be separate; customer data remains under the customer's control. The Apache-licensed core remains available without requiring purchase.

မြန်မာ။ Apache 2.0 အောက်တွင် ကိုယ်ပိုင်သုံးခြင်း၊ စီးပွားဖြစ် App တွင် ထည့်သုံးခြင်း၊ ပြင်ဆင်ခြင်း၊ ပြန်လည်ဖြန့်ချိခြင်းတို့ကို သတ်မှတ်ထားသည့် license နှင့် attribution စည်းကမ်းများအတိုင်း အခမဲ့ ပြုလုပ်နိုင်သည်။ Embedded/offline နှင့် ကိုယ်ပိုင် server တွင် အသုံးပြုရန် account၊ license key၊ internet၊ ATOM ပိုင် server သို့ မဖြစ်မနေ ချိတ်ဆက်ရန် မလိုပါ။ Third-party library များသည် ၎င်းတို့၏ မူရင်း license ကို ဆက်လက်လိုက်နာရမည်။ အနာဂတ်တွင် support၊ deployment/migration အကူအညီ၊ စီမံခန့်ခွဲမှု tool များနှင့် ရွေးချယ်နိုင်သော cloud hosting အတွက်သာ ဝင်ငွေရှာနိုင်သည်။ လက်ရှိဝယ်ယူနိုင်သော paid service ဟု မဆိုလိုပါ။

### Additional verified SDK downloads

- [Windows ARM64](https://github.com/mratom1/ATOM-DB/actions/runs/52127138316/artifacts/17983411590), [Linux ARM64](https://github.com/mratom1/ATOM-DB/actions/runs/52127138316/artifacts/17983835954), [macOS Intel](https://github.com/mratom1/ATOM-DB/actions/runs/52127138404/artifacts/17983752464): native test and archive checksums verified.
- [Licensed Android AAR (ARM64-v8a/x86_64)](https://github.com/mratom1/ATOM-DB/actions/runs/52131615195/artifacts/17985095975): [actual API36 x86_64 runtime logs](https://github.com/mratom1/ATOM-DB/actions/runs/52131615195/artifacts/17984288556). [Licensed iOS XCFramework](https://github.com/mratom1/ATOM-DB/actions/runs/52130776453/artifacts/17985066477): actual ARM64 iPhone simulator C ABI PASS. Physical Android ARM64 and iOS devices remain unverified. The release manifest identifies exact contributing source commits and SHA-256 values.

## Developer installation

[Download native SDK by OS/CPU](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.0-licensed-20261227) or [use source from GitHub](DEVELOPER_QUICKSTART.md#direct-source--github-native-sdk-no-public-registry-required). All six [Python wheel CI jobs](https://github.com/mratom1/ATOM-DB/actions/runs/52134547913) have passed actual offline installation and encrypted CRUD/reopen on Linux, Windows and macOS x64/ARM64. Linux wheels are auditwheel-repaired manylinux_2_28 builds. Node-API universal package checks continue across those six targets. Public registry publication requires the maintainer's verified registry accounts and successful package tests; it is not yet a public pip/npm install. See [developer guide](DEVELOPER_QUICKSTART.md) · [မြန်မာ](DEVELOPER_QUICKSTART_MM.md).

မြန်မာ။ Package manager သို့မဟုတ် GitHub source/native SDK ဖြင့် ခေါ်သုံးရန် နည်းလမ်းနှစ်မျိုးရှိမည်။ လက်ရှိ OS အလိုက် native SDK release ကို ရယူ၍ တိုက်ရိုက် code တွင် အသုံးပြုနိုင်သည်။ pip/npm public package အတွက် စစ်ဆေးမှုနှင့် registry publication ဆက်လုပ်နေသည်။


**GitHub Python install (auto-select OS/CPU, hash-verified):**

```sh
python -m pip install --no-deps --require-hashes -r https://raw.githubusercontent.com/mratom1/ATOM-DB/main/release/python-requirements.txt
```

မြန်မာ။ GitHub မှ ကိုက်ညီသော Python wheel ကို အလိုအလျောက်ရွေး၍ install လုပ်နိုင်သည်။ Linux x64 တွင် command အစစ်နှင့် encrypted CRUD စမ်းအောင်ထားသည်။
