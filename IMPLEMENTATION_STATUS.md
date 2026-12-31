# Current implementation status — ATOM DB 0.4.2

## Current 0.4.2 stable SDK (2026-12-31)

Exact tested source `616673bed3e6ddccce8f06436ee3148bffd41812`, [stable release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2), 13 workflows / 36 jobs passed, 28 public assets hash/readback verified. Eight native packages, Chromium/Firefox adaptive PQ browser runtimes, six Python wheels and universal npm package published. [npm actual registry runtime](https://github.com/mratom1/ATOM-DB/actions/runs/52893842206), [PyPI actual registry runtime](https://github.com/mratom1/ATOM-DB/actions/runs/52893853402). Owner-signed Studio Windows/Linux x64 0.4.2 upgrade verified; Mac Studio unqualified. Physical mobile devices and complete server/cluster deployment remain separate.

The following 0.4.1 section is a historical checkpoint, preserved without renaming.

## 0.4.1 unified product version checkpoint (source and verified published SDKs)

Published exact source `311103d02e1231eac8b6fa59c5e9ab393a7388ce`: [all eight native platforms](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.1-licensed-20261230), [six PyPI wheels](https://pypi.org/project/atomdb-sdk/0.4.1/), and the Node universal tarball + Python wheels on GitHub. Real native consumer CI and independent SHA-256 readback passed (GitHub native run 52680380820, Node 52677208985, Python 52677209021, PyPI public install/readback 52680952681, GitHub offline assets 52680952732). [Registry npm 0.4.1](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.1) is also published, including signed provenance and [actual registry install/integrity checks](https://github.com/mratom1/ATOM-DB/actions/runs/52681893334) with encrypted CRUD, strict PQ rotation and downgrade denial passed. Public tarball SHA-256 matches the verified exact CI artifact and GitHub universal tarball: `cfbac24f010bd41155e2a2a0db2656f0fd28c5759e58ddb087e17f3ebdb5dad0`. Physical mobile devices, full Studio/server distribution, browser offline runtime, and all master-spec production guarantees are not certified by these scoped SDK checks.

မြန်မာ။ Native OS/CPU ၈ မျိုး၊ Python wheel ၆ မျိုး၊ Node universal SDK ကို source တူညီစွာ ပြန်တည်ဆောက် စမ်းသပ်ပြီး GitHub နှင့် PyPI တွင် အမှန်တကယ်တင်ထားသည်။ npm registry 0.4.1 ကိုလည်း တင်ပြီး public install နှင့် encryption/PQ စစ်ဆေးချက် အောင်မြင်ထားသည်။

- The active Rust crate/Cargo locks, compiled CLI/server/election version output, native C/JNI package metadata and Android AAR BUILD metadata, iOS/desktop archive metadata, Python and npm package versions, Dart package and community Studio source, .NET package, Go local example and Docker image metadata agree on 0.4.1.
- ABI 1, native database/catalog formats, encryption envelopes, wire protocols, transaction semantics and pinned third-party dependency versions are not bumped merely because the product version changes.
- Previously published 0.4.0 GitHub releases, immutable npm/PyPI packages, old pinned release manifests/requirements and historical test/benchmark reports retain their exact versions, source identities and digests. Prior Studio Pro installers are separate products; they remain accurately labeled 0.4.0 until a new actual build is verified.
- New 0.4.1 package claims require exact source build, verified native runtime scope, raw CI artifact ZIP hash, internal package hashes and public download/readback. Do not reuse or relabel the pre-unification SDK-only candidate artifacts. See the current feature matrix and linked actual CI evidence.

မြန်မာ။ 0.4.1 ကို source/package metadata တစ်စုတစ်စည်းတည်း သတ်မှတ်ထားပြီး database သိမ်းဆည်းပုံနှင့် ABI 1 ကို မပြောင်းထားပါ။ ယခင် 0.4.0 အစစ်စစ်ဆေးချက်များနှင့် download များကို အမည်ပြောင်းမထားပါ။ ယခု version အတွက် CI build/test အောင်မြင်မှုနှင့် ဖိုင် hash အမှန်ကို စစ်ပြီးမှ release တင်ရမည်။

**Historical engineering checkpoint: 2026-12-27 (before the verified 0.4.1 SDK preview; not production-certified).** This is the short current status; [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md) is the detailed requirement-by-requirement ledger. [Historical version](https://github.com/mratom1/ATOM-DB/blob/f7684880a3338e2f722701f5e9cd2e68c74d254c/IMPLEMENTATION_STATUS.md) preserves earlier chronological checkpoints.

Latest tested engine: opt-in automatic native raw leader failover, signed heartbeat, inherited-tail barrier and covered proof catch-up, actual 1B dense encrypted exact-value benchmark and automatic online native raw application and exact historical committed catch-up and safe older uncommitted conflict repair; signed raw-batch-only membership and dedicated encrypted quorum-applied native mode 3; encrypted durable replicated log and majority commitment with strict-PQ network append/ACK/commit receipts, strict-PQ network election campaign and durable signed fixed-membership election control, independent verifying checkpoint authority and strict-PQ automatic replica follower, with bounded native/SQL relational batch updates retained. **352 tests passed, 0 failed, 18 intentionally ignored subprocess helpers** across the release unit, integration and serial relational TLS suites. Tested on Linux x86_64 release with `server-pq`. No-default and classical server compile checks; independent signed pin admission, live multiple-target following, offline retry/restart, revocation and exact recovery passed. Prior/current binary exchange and strict remote prepared batch remain verified. [Unit](qa_reports/combined-auto-dense-unit-20261226.txt), [integration including serial TLS](qa_reports/combined-auto-dense-integration-20261226.txt), [latest test report](TEST_REPORT_DISTRIBUTED.md#inherited-committed-prefix-signed-heartbeat-and-native-automatic-failover--2026-12-26).

| Area | Working, tested scope | Outstanding |
|---|---|---|
| Native engine | Independent paged B+ tree, typed SQL, native CRUD, bounded caches, durable COW writes, encrypted compaction | Safe online page recycling, streaming LOBs, wider memory profiles |
| Transactions | Local atomic scripts/savepoints, immutable snapshots, exact point and bounded primary-key range MVCC; remote atomic batch | Full logical WAL, general predicate MVCC and old-version reclamation, fully staged interactive remote DML sessions, broader concurrency |
| Recovery | Encrypted intent journal, full backups, authenticated physical incremental PITR by generation/recorded time, resumable independent replica archive restore | Logical redo/PITR, automatic retention and cross-host signed manifest delivery, power-loss and cross-platform durability |
| Distributed | Signed static raw partition ownership/router; authenticated archive shipping, explicit strict-PQ network pull and signed-target automatic follower with separate automatic verifying authority; fixed-membership durable election certificates and strict-PQ operator election campaigns; opt-in encrypted durable replicated-log entries, distinct majority commit proofs and verified network append/ACK/commit receipts; exact operator-driven native raw mode-3 replay and applied marker fence; exact historical network transfer and older suffix repair; bounded inherited-tail barrier, covered-proof catch-up, signed heartbeat and opt-in automatic leader election/native raw failover | distributed SQL and quorum-linearizable reads, dynamic membership/rebalancing, cross-host manifest delivery, distributed transactions/SQL and larger fault stress |
| SQL and indexes | Prepared CRUD, B+ range/secondary, hash/composite/partial/covering/full-text subsets, joins/aggregation/sort, typed schema/constraints | Broader SQL expressions/joins, cost optimizer, composite ranges, general query memory/spill/limits |
| Security | Authenticated encrypted pages, backups and journals, password/key file, DEK rotation via quiesced cutover, strict PQ TLS and account proof/lifecycle, RBAC | Nonblocking rekey, certificate renewal/revocation, external trusted anchors, secure OS key custody, independent audit |
| SDKs/Studio | Real C, Rust, Dart, JNI, Python, Go, Node and .NET integration; Windows Studio preview | Complete typed/remote SDK parity, current packages/installation verification, Studio remote/cluster and other OS runtimes |
| Migration/QA | Native/CSV/JSONL/JSON-array/Parquet and scoped SQLite migration, hostile file/fuzz/crash tests, measured 100M raw and 10M replica workloads | direct MySQL/PostgreSQL/MongoDB migration, larger fuzz/stress, 1B and distributed benchmark; Windows/Android current regression and Apple/WASM runtime |

## Latest measurable work

- Real encrypted V2 replicated-log journal: accepted payload and derived exact metadata durably published together, distinct signed majority ACKs before commit index advancement, existing V1 empty-genesis activation, idempotent retries, bounded salted ciphertext, conflict/tamper/rollback and append/commit process crash tests. Network append/ACK/commit verified with independent processes; new signed raw membership supports exact atomic native raw application, crash and ordinary-write fencing verified.

- Strict-PQ network election campaign: three independent real TLS listener processes, pinned leaf and node signer, minority partition, abrupt restart, conflicting campaign, signed-frame tamper and failed floor withholding verified. Operator-triggered only; no replicated log, writable promotion or leader lease.

- Fixed-membership durable election control: independently pinned ML-DSA-65 membership, persistent term/single exact vote, authenticated majority certificates, crash/restart/rollback/partition message-delivery proof with separate node stores and CLI processes. No replicated-log consensus, live transport or writable promotion claim.

- Separate strict-PQ automatic verifying authority discovers exact committed bounded bridges, imports an independently authenticated native suffix before signing, resumes an unsigned durable local prefix, and serves independently enrolled followers through signed manifests; actual three-process exact recovery and revocation passed. No consensus or automatic cross-host manifest transport claim.

- Independent ML-DSA-65 authority signs exact native checkpoint targets; strict-PQ follower applies published targets automatically, rejects conflicting intermediate pins before publication, resumes after transient offline failure/restart and stops on account revocation. Real independent server/follower processes and exact Unicode recovery verified. See [replica verification](TEST_REPORT_DISTRIBUTED.md#doc-replica-archive-shipping-test-report).

- Batch update now coalesces unindexed native and consecutive same-table point SQL writes. 1M exact matched workload: 163,843,000 → 709,112 byte delta, 7.997 → 0.185 s update. 10M all rows exact: previous 2,048,031,752 → 6,984,280 byte delta (99.66% lower), 3.756 s update and 45.660 s pull/import. [Measured benchmark](qa_reports/linux-batch-update-bench.txt). Indexed updates still use per-row maintenance; no arbitrary-predicate or universal latency claim.
- Strict-PQ network replica pull, revocation, independent pinning and exact restore remain verified; [prior per-row baseline](qa_reports/linux-replica-pull-bench.txt) and the optimized comparison above use the same record workload.
- Replica recovery: actual Linux 10 million records, 100,000 updates; initial encrypted bundle 571,147,488 bytes and update bundle 5,722,696 bytes. Both historic and current restores checked every value. File transfer was operator-driven, not automatic consensus or WAN replication.
- Prior range MVCC: 800/800 disjoint transactions committed at 10M, exact reopened data; not arbitrary SQL predicate MVCC.
- Prior measured 100M raw authenticated journal benchmark and 20M typed rows; different workloads cannot be compared as one performance guarantee.
- Windows and Android have earlier native runtime/build evidence; latest whole-source Windows/Android regression is not yet verified. Apple and WASM runtime are not verified. Current private SDK prerelease asset upload was incomplete, so do not advertise installable release assets.

## Current work and release gate

Next native engineering: extend the scoped automatic raw leader/follower mechanism to authenticated user-facing native writes, general remote SQL and transaction/version lifecycle, automatic retention and cross-host signed manifest delivery. Broader indexed updates, reclamation and SQL workloads remain separate. Continue SQL/SDK/platform and benchmark work after dependency gates. No production release until durability, security, deployment, SDK and real application tests are satisfied. See [ROADMAP](ROADMAP.md) and [KNOWN_LIMITATIONS](KNOWN_LIMITATIONS.md).

## မြန်မာလို အနှစ်ချုပ်

လက်ရှိ Linux regression တွင် 352 ခု အောင်မြင်ပြီး failed 0 ဖြစ်သည်။ 18 ခုမှာ crash စမ်းသပ်မှုအတွက် helper များဖြစ်သည်။ Independent native engine၊ encrypted quorum application နှင့် server run နေစဉ် အလိုအလျောက် raw native apply၊ historical catch-up နှင့် ပိုဟောင်းသည့် uncommitted conflict recovery ကို အမှန်တကယ် စမ်းသပ်ထားသည်။ Fixed-membership raw cluster automatic failover နှင့် 1B fixed-width immutable encrypted native record benchmark အမှန်တကယ် အောင်ခဲ့သည်။ Full logical WAL/MVCC၊ general distributed SQL၊ mutable billion-scale benchmark၊ SDK/OS အားလုံး runtime မပြီးသေးသဖြင့် production-ready ဟု မသတ်မှတ်သေးပါ။

### 2026-12-27 verified checkpoint
- Linux release server-pq full suite: **352 passed / 0 failed / 18 intentional crash helpers ignored**, 65 test-result groups. Doc-test exit success (zero doc-test cases).
- Native compact variable-length raw mode5, exact old/new format isolation and no-clobber encrypted conversion. Same-host exact 1M and 10M raw tests and separate SQLite comparison. New accelerated CRC and shared validated point descriptors do not alter older formats.
- Actual strict-PQ Python/C ABI remote SQL snapshot across requests; definitive conflict, rollback/read ACL. Actual strict-PQ raw quorum client across three native processes: exact CAS/idempotent retry, wrong leaf/readonly rejection, leader failure and restarted-node reconciliation. No distributed SQL.
- Local SQL table-granularity snapshot, fixed-width existing-value dense updates, explicit resource profiles and fixed-file import; focused and full release tests passed.
- Actual merged CSV/JSONL/JSON array/typed Parquet/SQLite migration tests **17/0**, bounded verified import/export, source unchanged, explicit plaintext export. 
- Current 1M peer matrix measured SQLite, LMDB, RocksDB, PostgreSQL, MariaDB, MySQL, MongoDB and DuckDB; see BENCHMARKS.md. Data and client/storage accounting differences explicitly recorded.

မြန်မာ။ လက်ရှိ build တွင် native engine၊ SQL၊ TLS၊ snapshot၊ quorum၊ recovery နှင့် storage tests ၃၅၂ ခု အောင်မြင်သည်။ Failed ၀၊ intentional helper ၁၈ ခုဖြစ်သည်။ Migration စမ်းသပ်မှု ၁၇ ခုလည်း အောင်မြင်သည်။ အသစ် mode5 သည် raw data format ဖြစ်ပြီး အခြား version ကို အလိုအလျောက် မပြောင်းပါ။ ဒီအဆင့်ကို production-certified ဟု မသတ်မှတ်ပါ။

### 2026-12-27 compressed raw, lookup and comparative checkpoint
- Added explicit optional mode 6 compressed raw B+tree with lossless independent inline records, bounded LZ4/tail-run codecs and fallback to raw; previous storage modes unchanged. Matching explicit CLI and Rust APIs, encrypted mode and no-overwrite conversion. This does not change SQL format or the unreleased 0.4.0 version.
- Added compact validated point descriptors, positional Unix I/O, second-chance cache, prepared single-primary-key SELECT template and same-statement resolved descriptor reuse. The buffer size is a logical native cache/staging budget, not total process RAM.
- Exact release server-pq test coverage: **358 distinct tests passed, 18 deliberate ignores** across the initial and continuation suites. Initial run stopped with 261 passed and one 10-second TLS phase deadline during 1B stress; that exact test passed on isolated rerun (8.12s) with unchanged timeouts, and 96 remaining tests passed. This is not a flawless single uninterrupted full run. No-default portability check and doc command succeeded. See the three actual regression logs and the portable/doc logs in qa_reports.
- Measured 10M, 100M and 1B native encrypted compressed raw repeat-tail values; 1B fully reopened/exact-verified, 10.185 GB, 631.81s insert, P95 5.412ms. The measured development binary precedes the LZ4 probe hash correction (tail codec unchanged, corrected candidate has regression tests). Not evidence of general 1B SQL or high-entropy performance.
- Hardened the cross-database benchmark runner to fail on any failed/missing receipt and updated LMDB point timing to include owned full-value materialization. Four runner tests and actual 1M revised LMDB run passed. Historic numeric evidence is separately retained.
- Mixed durable 30k writes on 1M records revealed native file growth under scattered COW mutations: compressed encrypted 9.14 to 73.74 MB vs SQLite 74.65 to 75.40 MB. Safe reclamation/compaction remains a real issue; do not claim universal small storage or speed.

မြန်မာ။ Mode 6 ကို သီးခြားရွေးသုံးနိုင်ပြီး အချက်အလက်မဆုံးရှုံးစေသော compression နှင့် encrypted native storage သုံးသည်။ 1B raw workload အားလုံးပြန်ဖတ်စစ်မှု အောင်ခဲ့သည်။ Release regression တွင် TLS deadline တစ်ခု စတင်စမ်းသပ်ချိန် မအောင်ခဲ့သော်လည်း သီးခြားပြန်စစ်ရာ အောင်ပြီး ကျန် test များပါ အောင်ခဲ့သည်။ Test 358 ခု အောင်ခဲ့ပြီး helper 18 ခု deliberately ignored ဖြစ်သည်။ Update/delete များပြားသော workload တွင် file ကြီးထွားမှု ပြဿနာ ရှိသေးသဖြင့် ပြင်ဆင်ရမည်။ Production-ready အာမခံချက် မဟုတ်ပါ။

Final exact candidate integration verification: SQLite/CSV/JSONL/JSON array/Parquet **17 passed** (native C ABI, PyArrow 25.0.1); actual strict-PQ AUTH3 Python/C ABI multiple-request SQL snapshot, disjoint commit, old read, conflict, rollback and ACL passed; actual three-native-process quorum raw client, wrong leaf/role fencing, exact durable CAS, idempotency, leader failover, restarted-node reconciliation passed. Logs in qa_reports/compression-*-exact.log.
မြန်မာ။ SQLite/CSV/JSONL/JSON array/Parquet ပြောင်းရွှေ့မှု စမ်းသပ်ချက် 17 ခု၊ strict post-quantum TLS ဖြင့် Python/C ABI remote transaction နှင့် raw quorum node သုံးခု failover စမ်းသပ်မှု အောင်ခဲသည်။

### Same-format raw offline compaction checkpoint
`CompactRawDb::compact_copy`, `packed-compact`, and `compressed-compact` implement opt-in non-destructive copy-based compaction of modes 5/6, preserving the original file and encryption policy, verifying every live key and value, no existing destination overwrite and no format confusion. After 30K mutations, encrypted mode 6 exact 1M compacted 73.74 MB to 9.24 MB in 6.09s; packed 156.47 MB to 68.55 MB in 1.54s. Focused 7 tests and affected backup/storage/encrypted recovery/compaction/resource tests passed, with portability check and CLI source-hash/no-clobber/mode checks. Existing unchanged full regression evidence remains the previous checkpoint; this focused rerun does not claim a new full-suite run. Automatic in-place live page reuse is not implemented. မြန်မာ။ မူလဖိုင်မပျက်ဘဲ compaction copy အောင်ခဲ့ပြီး live page အလိုအလျောက် ပြန်သုံးမှုကို သီးခြား လုံခြုံရေးစနစ်ဖြင့် ဆက်တည်ဆောက်ရန် လိုသည်။

### Opt-in generation-aware live packed/raw reuse checkpoint
Added `CompactRawDb::enable_page_reuse(ReusePolicy)` for exclusive mode 5/6. Both superblocks are authenticated/validated, full reachable tree/overflow references protected within bounded bitmaps, available ID pool bounded, references retain native lower-ID direction, transaction gets avoid private-page cache pollution, and encrypted rewrites use existing fresh nonce behavior. Replaced physical tree pages are quarantined until the following durable alternate-header commit; rollback/abort never promotes them, and refresh excludes quarantine to prevent double allocation. Reopen derives fresh state. No on-disk format change. Reuse remains opt-in; journal/PITR/shared/relational/distributed modes are intentionally not included.
Actual 1M/30K mixed raw encrypted reduced append-only growth from 73.740704 MB file to 26.755744 MB live file (11,360 physical reuse allocations, 12,890 incremental promotions), exactly reopened 1M; packed file 156.471296 MB to 87.236608 MB, exact 1M. Separate offline compaction remains the route to shrink existing high-water length. Complete exact release server-pq regression: **366 passed/0 failed/19 deliberate helper ignores**, 69 result groups; no-default check and doc-test command exit success. Logs in qa_reports/packed-reuse-final-*; no user data included.
မြန်မာ။ Mode 5/6 raw DB အတွက် opt-in live reuse စနစ်၊ header နှစ်ခုလုံးနှင့် rollback/crash အတွက် အချက်အလက် မပျက်စေဘဲ အလုပ်လုပ်မှု စမ်းသပ်ချက် 366 ခုအောင်ခဲ့သည်။ SQL နှင့် shared/distributed/PITR modes အတွက် သီးခြားလုံခြုံသော reclamation လိုအပ်သေးသည်။ အပြည့်အစုံ production-ready အာမခံချက် မဟုတ်ပါ။

### Real-world validation and relational storage optimization

Public MoMA metadata and normalized artist links (354,029 rows) exposed previously expensive medium-row overflow and numeric singleton posting pages. Native encrypted compaction verified all logical rows and index entries while reducing 1,289,646,120 bytes to 194,780,744 bytes through the two changes. Aliased bounded multi-table equijoins, multi-key ORDER BY, bounded descending ordered-index queries and streaming sorted bulk SDK are implemented. The public Lahman SQLite archive (27 tables, 610,197 rows) was migrated with explicit data mapping; all 78 compatible source index definitions were recreated and every row verified again. Exact-equality hash index semantics differ from general source B-tree order. Do not confuse these scoped real-data tests with production certification or full SQL compatibility.

မြန်မာ။ Public database အစစ်များနှင့် စမ်းသပ်၍ medium row overflow၊ singleton numeric index၊ multi-key sorting၊ alias JOIN နှင့် migration စနစ် အားနည်းချက်များကို ပြင်ထားသည်။ MoMA 354,029 rows exact စစ်ပြီး 194.8 MB ထိ ချုံ့နိုင်သည်။ Lahman 27 tables၊ 610,197 rows နှင့် source index 78 ခုကို native DB အဖြစ် ပြောင်း၍ ထပ်စစ်ထားသည်။ Full SQL အားလုံး၊ လုံခြုံရေး certification၊ platform runtime အားလုံး ပြည့်စုံသည်ဟု မဆိုလိုပါ။

Validation evidence for the storage/SQL changes: prior singleton/SQL checkpoint 111 passing Rust tests (15 deliberate ignores; full library and relevant integration), 31 additional index/TLS tests and one explicit aliased three-table ACL test passed. Exact medium-inline changed-scope regression: 24 integration tests passed, one deliberate ignore; 17 relational library tests passed, no-default compile check passed, and old reader read 1,000 new medium-inline rows exactly in a database without new-format singleton indexes. These are scoped development gates; do not represent every previous platform or distributed workload as retested on this exact change.

မြန်မာ။ Medium-inline ပြောင်းလဲချက်အတွက် integration 24 ခု၊ relational unit 17 ခု အောင်ပြီး no-default compile check နှင့် reader အဟောင်းဖြင့် medium row 1,000 exact ဖတ်ခြင်း စစ်ထားသည်။ ယခင် singleton/SQL checkpoint နှင့် TLS/index regression သက်သေများလည်း QA logs ရှိသည်။ OS နှင့် workload အားလုံးကို လက်ရှိ commit တွင် ပြန်စမ်းပြီးဖြစ်သည်ဟု မဆိုလိုပါ။

Small numeric postings (2–8 IDs): verified 19 focused Rust integration tests, 18 targeted relational unit tests including valid-CRC malformed small posting rejection, no-default compile, public MoMA exact logical compaction to 139.6MB and actual indexed update/insert/delete/rollback exact copied-database test. NYC public 3,475,226 trip records exact on reopen with six matching group counts. The scope does not certify general production readiness; analytical projection/grouping, batch SDK overhead and text/composite posting compactness remain measurable opportunities.

မြန်မာ။ Small numeric posting အတွက် integration 19 ခု၊ relational unit 18 ခု၊ no-default check နှင့် public MoMA compaction/CRUD တိကျစွာ စစ်ပြီးဖြစ်သည်။ NYC Taxi အစစ် 3,475,226 records နှင့် group ခြောက်ခု အတိအကျတူသည်။ အခြား workload အတွက် query speed၊ SDK overhead နှင့် text/composite indexes ကို ဆက်လက် profile လုပ်ရန်လိုသည်။

### NYC taxi optimization gate

Implemented lossless compact relational ATROW003 rows (legacy reader path retained), exact verified repacking compaction, committed descriptor/primary query template caches, checked projected scan, authenticated numeric posting count aggregation and low-cardinality streaming index creation. Final exact release integration gate: `cargo test --offline --locked --release --features server-pq --test analytics --test relational --test encrypted_compaction --test nonunique_index --test sql_sort -- --test-threads=1`: **27 passed, 0 failed, 1 deliberate crash-child helper ignored**. `cargo check --offline --locked --no-default-features` passed. The separate pre-final codec/relational unit gate has 33 passing tests; the final integration gate exercises the later low-cardinality index changes. On the real NYC dataset 3,475,226 rows were preserved exactly through encrypted compaction; see BENCHMARKS.md for both wins and remaining slower query shapes.

မြန်မာ။ Packed row၊ အားလုံး exact ပြန်စစ်သော compaction၊ schema cache နှင့် လိုအပ်သော column ကိုသာ ဖတ်သည့် group count၊ index metadata count နှင့် key အမျိုးအစားနည်းသော index build ကို တကယ်ထည့်ပြီး final integration tests 27 ခု အောင်သည်။ Crash helper တစ်ခုကို ရည်ရွယ်ချက်ရှိရှိ ignore လုပ်ထားသည်။ Native database အစစ်အမှန် 3,475,226 rows တိကျပြီး size သေးလာသည်။ ပိုနှေးနေသေးသော query များကို BENCHMARKS.md တွင် ဖော်ပြထားသည်။

### Generic hash-posting and cross-dataset verification

Shared bound of eight inline IDs added for text/composite/full-text, preserving legacy hash tags and exact collision/unique/token semantics. Full logical compaction verification passed on public MoMA (354,029) and Lahman (610,197 records, 27 tables, 78 mapped indexes). Actual Lahman packed-row file 436.08MB → 196.24MB encrypted; MoMA unchanged at 115.95MB. Exact changed-scope release integration: 27 passed / 0 failed across text, composite, full-text, UUID, Decimal, JSON, nonunique and partial index and encrypted compaction tests. Exact relational unit gate: 34 passed / 0 failed including forced hash collision, seeded hostile descriptor and valid-CRC malformed inline hash posting. No-default-features check passed. Evidence in qa_reports/real-world-broad-hash-*.log.

မြန်မာ။ Text/Composite/Full-text index ပုံစံအသစ်သည် key တူခြင်းနှင့် hash တူခြင်းကို ခွဲခြားထားပြီး ID အစဉ်/အရေအတွက် တိကျမှုကို ထိန်းသည်။ Real public dataset နှစ်ခုတွင် logical index နှင့် rows အားလုံး exact ဖြစ်သည်။ Integration 27 ခု၊ relational unit 34 ခု အားလုံးအောင်ပြီး no-default-features check အောင်သည်။ အခြား workload များအတွက်လည်း benchmark သီးသန့်စစ်ရမည်။

### General medium postings, SDK budgets and extended Python typed CRUD

Implemented generic bounded delta-varint hash postings for 9–128 row IDs with 256-byte cap and tree fallback, legacy tags retained and all exact row/type/collision checks. Added exclusive local C ABI/Python buffer config, native direct/prepared cache profiler and actual C matched-cache comparison; Python local extended typed methods negotiate all supported native values, preserve exact Decimal/JSON, and enforce read-only query behavior. Exact candidate integration 43 passed / 0 failed (11 affected suites); relational unit 35 passed / 0 failed, including malformed delta/CRC and forced collisions; no-default compile check passed. Python typed SDK unit passed, all three real DB typed full-row reads and buffer changes verified. Public MoMA/Lahman compact and query results exact; durable mixed 300-operation test on each copy passed, exact reopened values for changes, full native indexes/row counts, explicit rollback, originals unchanged. Actual COW write amplification and several slower query shapes remain documented, not production-ready certification.

မြန်မာ။ Medium hash delta posting၊ အရွယ်အစားကန့်သတ်ထားသော SDK cache setting၊ Python extended typed SQL အပိုင်းများကို တကယ်ရေးပြီး final integration 43 ခု၊ relational unit 35 ခု အကုန်အောင်သည်။ Python typed test နှင့် public database သုံးခုအတွက် full-row query/cache ပြောင်းစစ်မှု အောင်သည်။ MoMA/Lahman မိတ္တူပေါ်တွင် update/delete/insert/rollback သုံးမျိုး exact ဖြစ်ပြီး မူရင်းဒေတာ မပြောင်းပါ။ Relational write amplification နှင့် အချို့ query နှေးခြင်း ဆက်ပြင်ရန်လိုသည်။

### Experimental ordinary relational page reuse

Added a read-only two-header reachability census and opt-in bounded free pool for ordinary exclusive relational local handles. Typed allocation scopes preserve row/index/catalog/posting root order; unhandled scopes remain append-only. Relational savepoints do not use the raw incremental retired-page promotion. A conservative semantic root fence also covers unchanged inherited metadata leaves. Per-frame cache invalidation on actual reuse preserves hot read-only query cache. Journaled/PITR/managed/rotatable/shared handles are fenced; no on-disk format change, no default enable. C ABI/Python expose explicit enable and actual stats. Exact initial scoped gate 52 tests passed (three intentional crash helpers); final cache/snapshot/MVCC/FFI affected gate 66 passed, three intentional helpers ignored. Process abort before and after durable header on actual reused frames verified both current and prior-generation rows through recovery. No-default checks passed. The public real mixed write benchmark documents growth reduction, enable cost and workload-specific timing; not a claim of universal performance or complete production readiness.

မြန်မာ။ Relational exclusive ordinary local mode အတွက် authenticated header နှစ်ခုစလုံး၏ reachable pages ကိုထိန်းပြီး bounded free pool နှင့် opt-in page reuse တကယ်ရေးထားသည်။ Raw mode incremental အစီအစဉ်ကို relational savepoint အတွက် မသုံးဘဲ အကာအကွယ်ရှိသော descriptor root အစဉ်ကို ထိန်းသည်။ Page အစစ်ကို ပြန်ရေးချိန်မှာသာ cache entry ကို invalidate လုပ်သဖြင့် read-only query များ၏ hot cache ဆက်ထားနိုင်သည်။ Final gate 66 tests အောင်ပြီး crash မတိုင်မီ/commit ပြီးနောက် current/fallback data exact စစ်ဆေးသည်။ Journaled/PITR/shared/managed/rotatable များ သီးခြားဖြစ်ပြီး default ဖွင့်မထားပါ။

### Indexed point UPDATE catalog coalescing

Actual implementation in src/relational.rs (indexed_change_resolved, update_many, update_many_mapped), src/sql.rs (execute_update_run). Retain latest private row/index roots within a same-table run, publish the catalog descriptor once, and keep sequential membership, typed constraints and exact unique collision checks. Affected release suite: 62 passed and two deliberate ignored helpers; two additional targeted snapshot/journal/PITR cases passed, 64 total executed passes. No-default portability check passed. Real-world benchmark runner and evidence in BENCHMARKS.md; not whole-index bulk mutation or universal speed certification.

မြန်မာ။ Indexed point UPDATE အစုတစ်ခုအတွင်း row/index root အသစ်ကို သီးသန့်ထိန်း၍ catalog တစ်ကြိမ်သာရေးသည်။ မူလ row၊ type၊ unique/foreign-key constraint နှင့် index စစ်ဆေးမှုအားလုံး ထိန်းထားသည်။ သက်ဆိုင်ရာ release test 62 ခု၊ ထပ်ဆောင်း snapshot/PITR test နှစ်ခု၊ စုစုပေါင်း 64 ခု အောင်သည်။ No-default build check အောင်ပြီး universal performance/production-ready အာမခံချက် မဟုတ်ပါ။

### Contiguous INSERT and DELETE catalog coalescing

Implemented in src/relational.rs and src/sql.rs: insert_many keeps resolved descriptor roots for indexed batches; insert_many_events streams statement boundaries and row values; delete_many_mapped groups same-table point deletes, with staged unindexed rows and private indexed descriptor, without skipping exact constraints or affected events. Tests in tests/batch_update.rs include auto-ID/default/multiple column lists, immediate unique and FK rollback, iterator/callback/cancellation/work limits, repeated/missing deletes and no-op generation, encrypted reopen. Exact local release gate: 51 actual passed, zero failed, two intentional helper ignores; the server-gated suite was not enabled in this local invocation and is tested separately. Public projected-table DML runner compares exact logical rows and indexes using identical source copies, old/new encrypted native builds, SQLite plain WAL FULL.

မြန်မာ။ Indexed insert_many နဲ့ SQL same-table INSERT/DELETE အစုများမှာ private descriptor ကို ဆက်လက်သုံး၍ catalog ထပ်ရေးမှု လျော့ချသည်။ Batch unit tests မှာ auto ID၊ default၊ foreign key၊ unique၊ cancel၊ callback၊ work limit၊ repeated/missing delete၊ no-op generation နှင့် encrypted reopen စစ်သည်။ Local release မှာ test 51 ခု တကယ်အောင်ပြီး helper နှစ်ခုသာရည်ရွယ်၍ ignore လုပ်ထားသည်။ Server feature မဖွင့်ခဲ့သော local run ကို remote test အောင်ပြီဟု မတွက်ပါ။

The separate server-pq release gate executed all 19 relational TLS tests successfully, and the no-default-features compilation passed. Total affected executed tests: 70 passed, zero failed, two deliberate local crash helpers ignored. Real-workload performance remains an open gate: the projected NYC combined INSERT/DELETE result regressed while MoMA/Lahman improved, and native write growth remains excessive. This is an intermediate verified development checkpoint, not release readiness.

မြန်မာ။ Server-pq သီးခြား run တွင် relational TLS test 19 ခု အောင်၊ no-default compile အောင်သည်။ စုစုပေါင်း တကယ်စမ်းသော test 70 ခု အောင်၊ helper နှစ်ခုသာ ignore လုပ်သည်။ NYC ပေါင်းစပ် write အချိန်ကျဆင်းခြင်းနှင့် file grow များခြင်းကြောင့် production-ready ဟု မဆိုပါ။ နောက်အဆင့်တွင် feature အသစ်မတိုးဘဲ write amplification ကို ဦးစားပေးဖြေရှင်းမည်။

### Transaction-private COW recycling and bounded read cache

src/lib.rs and src/relational.rs now allocate a bounded run-local pool only for pages created above the immutable start high-water mark and made obsolete within the same contiguous indexed DML run. Pending retirements are promoted only after the current row and all index roots are updated and staged pages flushed. Physical child/semantic root ordering remains enforced; previous committed headers and savepoint roots remain outside the pool. Reuse invalidates the exact physical cache frame and encryption uses the existing fresh, authenticated page write path. The private read cache shares the existing configured CLOCK capacity, is active only inside the run, and evicts post-fence cache IDs on normal end or Tx Drop/unwind. Read-only recovery, journal and credential-rotation Db constructors initialize the private cache scope disabled. Journaled and rotatable paths retain their former allocation behavior. No storage format or public API change.

The exact default local targeted release test ran 15 passes and one deliberately ignored child helper, including before/after commit process abort with verified physical overwrite of private bytes, fallback-generation recovery, callback unwind cache invalidation and reuse of abandoned addresses, savepoint and held shared snapshot correctness. No-default compilation passed. Additional feature-gated tests and performance evidence are recorded separately.

မြန်မာ။ Indexed DML အစုတစ်ခုတွင်သာ အသစ်ဖန်တီးပြီး မလိုတော့သည့် private page ကို bounded pool ထဲ ပြန်ထည့်သည်။ ယခင် commit/fallback/savepoint အတွက် page များ မထိပါ။ Row နှင့် index root အားလုံး update ပြီးမှ retired page ပြန်သုံးခွင့်ပေးပြီး physical/semantic root အစဉ်အဆက်၊ encryption nonce နှင့် cache invalidation ကို ထိန်းသည်။ လက်ရှိ CLOCK cache သတ်မှတ်ချက်ထက် မတိုးဘဲ run တစ်ခုအတွင်းသာ private read cache ဖွင့်ပြီး ပြီးဆုံးလျှင်၊ callback panic/unwind ဖြစ်လျှင် post-fence entry များ ဖယ်သည်။ Journaled/rotatable mode က ယခင် allocator အတိုင်း ကျန်သည်။ Storage format အသစ် မလိုပါ။ Targeted လက်တွေ့ test 15 ခုအောင်ပြီး process abort မတိုင်မီ/ပြီးနောက် recovery၊ fallback၊ snapshot၊ savepoint နှင့် panic ပြီးနောက် address reuse စစ်ဆေးမှု အောင်သည်။

Final server-pq affected release gate: 18 suites, 111 actual passed, zero failed, one intentionally ignored crash helper. Together with the separate default targeted gate (15 passed, one deliberately ignored helper), this is 126 executed passes. The reproducible three-data public DML first acceptance gate is achieved; full read timing and 64KiB overflow-row growth remain open. No claim of production completion or independent certification.

မြန်မာ။ Server-pq final regression suite 18 ခုတွင် test 111 ခု အောင်၊ တမင် crash child helper တစ်ခုသာ ignore လုပ်သည်။ Default targeted test 15 ခုနှင့် ပေါင်း၍ 126 ခု တကယ်အောင်သည်။ Public projected data သုံးခုအတွက် write space/time target အောင်ပြီး 64KB overflow row file-growth နှင့် read timing အားနည်းချက်များ ဆက်ပြင်ရန် ရှိသည်။ Production-ready ဖြစ်ပြီဟု မဆိုပါ။


### Adaptive encrypted group counts

General single-column COUNT(*) group keys and partial counts spill through the existing encrypted sorter when group accounting approaches the in-memory limit. No database format changes or scan repetition. Numeric indexed and unindexed, Unicode/NULL, exact duplicate aggregates, checked count, ordering, HAVING, LIMIT/OFFSET, work budget, callback rollback and encrypted reopen are exercised. Default targeted release 14 passed/0 failed (analytics 6 + sql_sort 8), separately repeated under server-pq together with query_control and relational_tls_server: 36 passed/0 failed, including 19 actual TLS/PQ ACL tests. Total 50 executed passes across the two gates. Actual test and benchmark reports are in qa_reports/group-count-spill-public.json. This does not implement spilling for all aggregate shapes or production certification.

မြန်မာ။ High-cardinality COUNT(*) အတွက် row များ ထပ်ဖတ်စရာမလိုဘဲ encrypted partial run အသုံးပြုသည်။ Numeric index၊ index မပါသော query၊ မြန်မာစာနှင့် NULL၊ cancellation၊ rollback၊ reopen နှင့် integrity စစ်သည်။ Default release test 14 ခု၊ server-pq suite 36 ခု (TLS/PQ ACL 19 ခု အပါအဝင်) အောင်သည်။ General aggregate spill နှင့် production certification မပြီးသေးပါ။


### Direct local SDK row lookup

Additive ABI 1 symbol `atomdb_relational_get` and Python `Database.get` use the native primary-key row lookup directly. No format changes; remote handles explicitly refused. An actual authenticated remote test verifies public/private point calls are denied through the local symbol with no callback; authorized SQL remains functional. Default FFI 15 passed, feature server-pq FFI/TLS 35 passed (20 TLS), C ABI smoke compiled and executed, two Python tests passed, including all typed fields, actual local managed data-key rotation and reopening under the new credential. Exact public projection benchmark: three repeated trials over 5,000 IDs per dataset/cache/mode, all values matched SQLite; direct API P95 lower in all six dataset/cache controls. See BENCHMARKS.md and qa_reports/sdk-point-public.json. Other language-specific direct-helper wrappers not yet provided; C symbol available without changing ABI struct layouts.

မြန်မာ။ Local primary-key row ကို SQL parse မလုပ်ဘဲ ဖတ်နိုင်သော C ABI နှင့် Python method ထည့်ထားသည်။ Remote handle အစစ်ဖြင့် စမ်းရာ local symbol သုံး၍ public/private row ကို မဖတ်နိုင်၊ သက်ဆိုင်ရာ remote SQL API သာ ဆက်အလုပ်လုပ်သည်။ Default FFI 15 ခု၊ server-pq FFI/TLS 35 ခု၊ C smoke နှင့် Python test နှစ်ခု (managed key rotation/reopen အပါအဝင်) အောင်သည်။ Data format မပြောင်းပါ။ Public dataset သုံးခု၏ exact result နှင့် cache နှစ်မျိုးစမ်းသပ်ချက် BENCHMARKS.md တွင် ရှိသည်။


### Portable embedded SDK packaging gate

Local Linux x86_64 archive for source 67b40fb was assembled and actually extracted; every packaged file checksum verified, bundled Python (including managed data-key rotation and exact extended types) 2/0 passed, CLI create/put/get/check returned matching values, and compiled C ABI smoke passed. The workflow packages Windows/Linux/macOS only after core tests and packaged runtime checks; upload is limited to main pushes, archive retention 14 days. Other OS package runtime claims require the completed corresponding CI job. The archive is a developer preview, not a Studio installer or server distribution.

မြန်မာ။ Linux x64 package ကို အမှန်တကယ် ထုတ်၊ archive ဖြည်၊ checksum အားလုံး စစ်ပြီး bundled Python 2 ခု၊ CLI create/put/get/check နှင့် C ABI smoke အောင်သည်။ Windows/macOS archive အတွက် CI အောင်မှသာ verified ဟု ပြောနိုင်မည်။ Core test နှင့် package test အောင်ပြီးမှ main run တွင် upload လုပ်သည်။ Preview SDK ဖြစ်ပြီး production Studio installer မဟုတ်ပါ။


### PostgreSQL discovery and automatic migration entry point

Implemented `tools/migration/postgres_to_atomdb.py`, `tools/migration/migrate.py` and opt-in full typed sorted streaming in `sdk/python/atomdb.py`. Real disposable PostgreSQL 17.12 integration: 7 tests passed (schema/default/CHECK/FK and read-only transaction, all typed fields exact, unsupported view/expression/GIN/partial detection, synthetic PK unique equality, oversized row rejection, nonfinite/negative mapping failure, no-clobber and typed rollback). Python typed SDK 3 tests, existing sorted bulk 1, mapped SQLite 1, automatic dispatch 3: all passed locally against exact native core 67b40fb. Native Rust ABI/storage unchanged. CI PostgreSQL validation and SDK artifact publication are separately tracked. No claim of full cross-database SQL/index equivalence or production cutover.

မြန်မာ။ PostgreSQL 17.12 စမ်းသပ် database အစစ်ဖြင့် source ဖိုင်မပြင်ဘဲ migration လုပ်၍ native schema၊ supported constraints နှင့် တန်ဖိုးများ တိုက်စစ်သည်။ 7 integration tests၊ Python SDK 3၊ sorted bulk 1၊ SQLite mapped 1၊ auto dispatch 3 အောင်သည်။ SQL dialect အားလုံးနှင့် index semantics ပြည့်စုံသည်ဟု မဆိုလိုပါ။


### Unified database migration expansion (verified development checkpoint)

Added real MySQL/MariaDB InnoDB connector and MongoDB replica-set BSON connector; unified CLI detects and dispatches SQLite, PostgreSQL, MySQL/MariaDB and MongoDB. MariaDB 11.8.9: 7/7 actual fixture tests, including snapshot/read-only, FK/default/CHECK, exact native typed rows, oversized/non-InnoDB refusal and required-TLS downgrade rejection before authentication. Unified 1,000-row actual migration: 0.960s, 169,536-byte encrypted target, all reopened values exact. Oracle MySQL 8.4 runtime CI pending; no runtime claim yet. MongoDB 7.0.50: 6/6 actual tests with replica-set snapshot and concurrent source writer, exact BSON types and >8 MiB overflow, opaque BSON ID lookup, plus actual verified CA/hostname TLS migration and untrusted source rejection. Unified CLI: 3 documents, 1 overflow, 4 native rows, 8,569,752 bytes, exact reopened. MongoDB 8 server startup was unavailable in isolated cloud (missing sysfs CPU data), not treated as pass. PostgreSQL 17.12: 9/9 tests after supported numeric partial and unique INCLUDE index detection, nondeferrable NO ACTION FK mapped to explicit stronger RESTRICT, and remote verify-full policy. Synthetic 100k typed PostgreSQL actual CLI import+verify: 19,538,424 bytes; run 53.540s (23.793s import, 3.068s index/integrity, 26.274s exact reopen verification); another run 67.894s under concurrent workload. All rows exact, no comparative speed claim. Python SDK 3, automatic dispatcher 3, sorted bulk 1, mapped SQLite 1 tests passed. No source user data in tests. See qa_reports/postgres-auto-migration-tests.log and qa_reports/cross-db-migration-tests.log.

မြန်မာ။ PostgreSQL 9၊ MariaDB 7၊ MongoDB 6၊ Python SDK 3၊ auto dispatch 3၊ sorted bulk 1၊ SQLite mapped 1 စုစုပေါင်း 30 tests အောင်ထားသည်။ MariaDB နဲ့ MongoDB server အစစ်များကို အသုံးပြုထားသည်။ MySQL 8.4 သီးခြား runtime CI ကို စစ်ရန်ကျန်ပြီး MongoDB native query/validator semantics ပြည့်စုံမှုကို မဆိုလိုပါ။ PostgreSQL 100,000 rows တန်ဖိုးတိုင်း အတိအကျ တိုက်စစ်ပြီး encrypted ဖိုင် 19.54 MB ထွက်သည်။


Cross-database CI on main 323dec63: actual GitHub run 52123255675 passed MariaDB 11.8.10 (6 passed, 1 TLS-availability skip), Oracle MySQL 8.4.13 (6 passed, 1 same explicit skip), MongoDB 7.0.50 (6 passed), unified detector (3 passed). PostgreSQL run 52123255685 passed. The initial failures were fixture packet limit and Oracle MySQL reserved catalog alias, now resolved without weakening source row bounds. Scoped native mapping remains, not general SQL/dialect compatibility.

မြန်မာ။ GitHub Actions တွင် Oracle MySQL 8.4.13 အစစ်နှင့် MariaDB၊ MongoDB အစစ် စမ်းသပ်မှု အောင်သည်။ Fixture အခြေအနေကြောင့် TLS no-downgrade test ကို skip လုပ်ထားကြောင်း စာရင်းပြသည်။ Local MariaDB non-TLS fixture တွင် downgrade test အောင်ပြီးဖြစ်သည်။


Embedded developer SDK ZIP/tar packaging passed on Windows x64, Linux x64 and macOS ARM64, exact 323dec63 core GitHub run 52123255645. Independent download verified inner archive and each bundled file SHA-256. Package includes C ABI, native CLI/static library, Python and optional-source-driver migration scripts; not the Studio installer, iOS device runtime or every SDK language release. See QA report for artifact IDs/checksums.

မြန်မာ။ Windows x64၊ Linux x64 နှင့် macOS ARM64 အတွက် SDK package အစစ် ထွက်ပြီး GitHub artifact များကို download ပြန်လုပ်၍ checksum တိုင်း စစ်အောင်သည်။ Studio installer သို့မဟုတ် iOS device runtime အပြည့်အစုံဟု မဆိုလိုပါ။

### Bounded native JSON path queries

Implemented JsonPath in src/json_type.rs, typed JSON scalar/fragment projection and WHERE equality/IS NULL in src/sql.rs with ordinary index residual predicates, existing snapshot/read-only authorization and streaming query bounds. No storage/catalog format or ABI version change. Verified 64 final distinct local tests: JSON integration 5, JSON unit 2, complex join 1, join 5, sort 8, snapshot 5, FFI 15, actual TLS 20 on isolated full rerun, Python SDK 3. An initial combined TLS run had one authentication BrokenPipe on a previously existing cancellation test; isolated retry and complete 20-test rerun both passed without changing logic/timeouts. Default and portable no-default cargo checks passed. Real synthetic JSON path comparison 100k records verified exact results; path-only scan slower than SQLite plaintext in this scoped run, persistent path indexes/semantic JSONB structural equivalence remain missing. New PQ/query CI trigger and package builds pending.

မြန်မာ။ JSON column ထဲက value ကို JSON_VALUE / JSON_EXTRACT ဖြင့် ထုတ်ယူပြီး WHERE တွင် ရှာနိုင်သည်။ Native storage format မပြောင်းထားပါ။ JSON test၊ SQL joins/sort၊ snapshot၊ FFI၊ TLS နှင့် Python SDK စုစုပေါင်း 64 distinct tests အောင်သည်။ အရင် combined TLS စမ်းသပ်မှုတွင် BrokenPipe တစ်ကြိမ် ဖြစ်သော်လည်း သီးခြား ပြန်စမ်းပြီး TLS suite 20/20 အောင်သည်။ Path-specific index မရှိသေးသဖြင့် path-only query က table scan ဖြစ်ပြီး စမ်းသပ်မှုတွင် SQLite plaintext ထက် နှေးသည်။

### Additional OS verification workflows

Added native Android AAR/package-consuming emulator QA, Apple macOS Intel/ARM64 package and iOS XCFramework/simulator consumer QA, plus Linux ARM64 and Windows ARM64 native build/test/package workflows. YAML/bash/Python and existing C smoke syntax checked; actual latest OS CI pending. Earlier verified packages and emulator results are not claims for new source, physical devices or distribution signing. No version bump and no bypass of native locking.

မြန်မာ။ ကျန်သည့် OS/architecture များအတွက် Android AAR, iOS XCFramework နှင့် simulator, macOS Intel, Linux/Windows ARM64 build/test/package စနစ်များ ထည့်ထားသည်။ CI အစစ်အမှန် ရလဒ်ကို ဆက်စစ်မည်။

### Verified additional OS checkpoint — 2026-12-27

- Android run [52128228399](https://github.com/mratom1/ATOM-DB/actions/runs/52128228399) succeeded. AAR contains ARM64-v8a and x86_64 core and JNI ELF binaries, Java classes and R8 rules. Downloaded AAR and QA APK checksums verified. API36 emulator actual PASS for encrypted relational/raw CRUD/reopen, invalid credentials, u64 max, Myanmar/blob/savepoint. Managed capability was observed, not exercised; physical ARM64 untested.
- Native [Linux ARM64 and Windows ARM64](https://github.com/mratom1/ATOM-DB/actions/runs/52127138316) both passed. Downloaded inner archives and 103/96 individual file SHA-256 checksums verified. Native [macOS Intel](https://github.com/mratom1/ATOM-DB/actions/runs/52127138404) passed, downloaded archive and 101 individual file SHA-256 checksums verified. Older macOS ARM64 9041dc4 core passed.
- iOS static libraries all three target architectures compiled. Xcode lipo packaging failed because input archive was positioned after -verify_arch; script corrected to use input first, with a fresh actual CI run required. No simulator or device pass claimed yet.
- WASI host-lock proof of concept compiled but refused actual DB create because the WASI guest's virtualized inode/device identity did not match the host. No ineffective lock fallback was enabled.
- Apache-2.0 selected for the project; source license, notices, package metadata and binary packaging updated. New license-bearing binaries require actual successful CI; previous binary artifacts are historical test evidence only.

မြန်မာ။ Windows/Linux ARM64၊ macOS Intel တို့တွင် native SDK runtime နှင့် archive တစ်ခုလုံး၊ ဖိုင်တစ်ဖိုင်ချင်း checksum စစ်ဆေးအောင်မြင်သည်။ Android AAR တွင် architecture နှစ်မျိုးပါပြီး x86_64 emulator အစစ်တွင် encrypted CRUD၊ Myanmar၊ password/key မှားခြင်းတို့ကို စစ်အောင်ထားသည်။ Android ARM64 ဖုန်းအစစ် မစမ်းရသေးပါ။ iOS static library အားလုံး compile အောင်ပြီး packaging အမှားပြင်ထားသော်လည်း simulator စစ်ဆေးချက် မပြီးသေးပါ။ WASI သည် host lock မသေချာလျှင် လုံခြုံစွာ ရပ်တန့်ထားသည်။ Apache-2.0 license တရားဝင် ထည့်ထားပြီး package အသစ်များကို CI အောင်သည့်အခါမှ အတည်ပြုမည်။

### Licensed native SDK verification — 2026-12-27

All eight explicitly scoped embedded SDK packages completed actual CI and were independently downloaded, outer SHA-256 verified, and internal archive checksums/notices verified. Desktop native packages: Linux and Windows x64 ([52130776411](https://github.com/mratom1/ATOM-DB/actions/runs/52130776411)), Linux and Windows ARM64 ([52130776456](https://github.com/mratom1/ATOM-DB/actions/runs/52130776456)), macOS Intel and ARM64 ([52130776453](https://github.com/mratom1/ATOM-DB/actions/runs/52130776453)). Apple iOS XCFramework same successful run: static ARM64 device and ARM64/x86_64 simulator slices; actual ARM64 iPhone simulator reported **C ABI smoke passed** in the shipped archive. Android license ZIP metadata corrected for pre-1980 third-party notice timestamps (bytes preserved), run [52131615195](https://github.com/mratom1/ATOM-DB/actions/runs/52131615195) passed APK consuming AAR on API36 x86_64 emulator; checked ELF both ABIs, project/dependency notices, both APK/AAR SHA-256 and runtime marker. Android physical ARM64 and iOS physical device, iOS x86_64 simulator runtime, full remote/managed/mobile Studio/runtime parity and browser OPFS/WASM remain unverified or unimplemented. No production certification. All eight archives have Apache-2.0 and applicable dependency notices; exact package source commits and artifact digests are recorded by the release verification manifest.

မြန်မာ။ Windows/Linux x64၊ ARM64၊ macOS Intel၊ ARM64၊ Android AAR နှင့် iOS XCFramework စုစုပေါင်း native embedded SDK package ၈ မျိုးစလုံး CI အောင်ပြီး archive checksum၊ ဖိုင်တစ်ခုချင်း checksum နှင့် license/notice များကို စစ်ပြီးဖြစ်သည်။ Android API36 x86_64 emulator နှင့် iPhone ARM64 simulator အစစ်တွင် run စမ်းအောင်သည်။ ဖုန်းအစစ်၊ iOS Intel simulator runtime၊ production signing၊ Studio/server ပါဝင်သော full deployment နှင့် browser WASM ကို သီးခြားမပြီးသေးပါ။ Native SDK အောင်မြင်ခြင်းကို full production certification ဟု မသတ်မှတ်ပါ။


### Python wheel CI milestone — 2026-12-27
Six platform wheel jobs [52134547913](https://github.com/mratom1/ATOM-DB/actions/runs/52134547913) passed real isolated installation and encrypted CRUD/reopen plus incorrect password/key. Both manylinux_2_28 wheels built in appropriate native containers and auditwheel-repaired. Downloaded all six archives, validated complete RECORD, exact source 3c181c4, license and pinned artifact hashes. Node Windows/macOS native compile succeeded but npm pack failed; deterministic npm-compatible tarball repair, consumer install retained. Public npm scope @mratom/atomdb. No registry publication until verified account trust.

မြန်မာ။ Python wheel ၆ မျိုးလုံး runtime အစစ်အောင်၊ Node package archive ထုတ်ခြင်းအဆင့်အမှားကို ပြင်ပြီး ပြန်စမ်းနေသည်။


### Public PyPI publication — 2026-12-27
User configured pending OIDC publisher; [52137442120](https://github.com/mratom1/ATOM-DB/actions/runs/52137442120) prepare and publish succeeded. Public PyPI API returned six wheels, all pinned SHA-256 identical to independently verified CI and GitHub release assets. Fresh venv installed atomdb-sdk==0.4.0 directly from pypi.org and actual encrypted CRUD/reopen PASS. Source uses Apache-2.0, native embedded scope. npm registry pending.

မြန်မာ။ PyPI public registry တွင် wheel ၆ မျိုး တင်အောင်မြင်ပြီး pip တိုက်ရိုက် install နှင့် encrypted CRUD/reopen စစ်အောင်ထားသည်။

### Public npm publication — 2026-12-27

All six Node-API platform consumers and universal package passed [CI](https://github.com/mratom1/ATOM-DB/actions/runs/52139323293); fresh Linux consumer installed the published 0.4.0 from npm and verified encrypted CRUD, UINT64 max, Myanmar Unicode/emoji, blobs, savepoints, wrong password, reopen, and embedded-only remote rejection. Published universal tarball SHA-256: `b3c9f4de2bb8363c31d4be47c601463ed2ec1ea15f45e153e1534f4371627f4a`. The public package is embedded-only. GitHub release universal tarball was downloaded and separately installed/tested.

မြန်မာ။ npm registry တင်ပြီး native platform ၆ မျိုးနှင့် public install အစစ်၊ encrypted CRUD၊ မြန်မာစာ၊ password မှားလျှင် ပယ်ချခြင်း၊ database ပြန်ဖွင့်ခြင်း စစ်အောင်သည်။ ပြည့်စုံသော production readiness သို့မဟုတ် mobile physical runtime ဟု မဆိုလိုပါ။

### 2026-12-29 authenticated JSONL snapshot resume

Native encrypted relational batch data and authenticated checkpoint are
committed in one transaction; separate HMAC anchor pin, exact immediate
successor repair after process death, independently verified immutable source
and no-clobber final publication. Scoped Unix CLI and 15 actual published-SDK
integration tests, including seven deliberate process termination boundaries,
source/key/anchor corruption, valid old stage replay, changed target,
SQL literal injection, duplicate ID, empty input and ordered/unordered
unsigned boundary cases. Actual 1M synthetic variable-width ordered JSONL
abrupt child resume verified on tmpfs and virtual ext4;
[BENCHMARKS](BENCHMARKS.md#authenticated-jsonl-snapshot-resume--2026-12-29).
The current source-built CI is distinct from the published wheel tests.
No physical LSN binding, remote connector resume, general 1B or independent
monotonic anchor service claim.

Current checkout built with Rust 1.90.0, release locked native lib; 15/15 resumable tests and 8/8 preexisting record import/export tests passed against that source-built library. See qa_reports/resumable-jsonl-source-linux.txt and qa_reports/resumable-existing-records-source-linux.txt.

### 2026-12-29 detached ML-KEM owner recovery / OS and rekey capacity

Actual native ATOMENC2 DEK sealed in an authenticated detached
ML-KEM-768/HKDF-SHA-256/XChaCha20-Poly1305 owner envelope. Raw and
relational Rust anchored owner-open APIs verify both credential slots,
identity, current generation and exact ciphertext anchor. Strict Linux
core/dump controls and optional fail-closed memlock before server secrets;
managed fresh-DEK rekey now checks available disk for additional ciphertext
and reserve. Actual scoped tests, commands, and caveats in
[TEST_REPORT_SECURITY](TEST_REPORT_SECURITY.md#2026-12-29-actual-detached-pq-dek-recovery-and-runtimedisk-hardening).
Legacy formats/password path unchanged. No HSM, forced PQ-only format,
successful strict memory lock on this 8 MiB host, or billion-scale rekey
certification implied.

### 2026-12-29 local typed atomic batch and larger snapshot rows

New optional embedded Rust/C/Python typed batch interface; previous APIs
remain unchanged. Parser binds every value before opening the native
transaction and bounds total bytes/statements. The resumable JSONL importer
uses the new typed batch for data/checkpoint atomicity, retaining explicit
legacy library compatibility. Raw JSONL lines are hashed immediately,
not accumulated in a batch; raw byte work has an independent 32 MiB cap.
Actual source-built native test: 18 passed, 0 failed, 0 skipped
(includes 2 MiB BLOB interrupt/resume, literal injection rejection by
binding, rollback of already-applied statements, binding count error, 
precommit callback cancellation, raw input rewind). Existing record
migration 8/8 passed, older published wheel: 16 passed and 2 optional ABI
tests explicitly skipped. Source build and real native C/Python bindings,
not a registry release or claim of arbitrary-size records.

Native Rust atomic batch integration passed 1/1 and no-default-features check passed. Separate prior source-built 10M snapshot abrupt-resume benchmark exact-verified every value (ext4 551.24s, file 1.817 GB). See BENCHMARKS.md.

### 2026-12-29 strict multi-table SQLite immutable snapshot resume

Read-only consistent SQLite backup capture with explicit protected-plaintext
snapshot consent, authenticated native typed checkpoint including table
ordinal/keyset cursor and per-table counts, atomic index/table transition,
exact native verification and no-clobber publication, source auto-dispatch
opt-in. Source-built library: 7/7 integration tests passed, real WAL backup
and four actual subprocess interruptions. Original live data not modified.
Mapped SQLite and remote-source resumable snapshots still require their
own compatibility and consistency gates.

### 2026-12-29 actual committed generation binding and concurrent variable-width data

C ABI and Python expose the actual native committed relational header
generation. New JSONL/SQLite checkpoints bind the expected next generation
in the same atomic data/metadata transaction, verify the committed generation
after execution, and reject valid checkpoint blobs presented with later
out-of-band commits even when the logical values were restored. Metadata-drop
recovery requires the expected subsequent generation. Legacy checkpoints
without this field retain the old scope until a new authenticated generation
is committed. Source-built JSONL 19/19 and SQLite 8/8 tests passed; original
auto-detect 3/3 and SQLite 5/5 passed before the generation change.
This is native COW header generation, not a full logical WAL LSN.

Actual high-entropy variable-width encrypted SQL workload: 1M indexed rows,
10,000 updates + 10,000 deletes + 10,000 inserts in 100 atomic batches,
two overlapping immutable snapshot readers (20,000 exact lookups) and
1M final rows exact after reopen. 48.83s overall, 78.7 MiB peak RSS.
File grew 398.95 MB to 1,706.87 MB during shared COW mutations; ongoing
snapshot-aware reclamation remains an important bottleneck. No 1B general
workload or parallel physical writer claim. See BENCHMARKS.md.

### 2026-12-29 local shared snapshots and mandatory PQ owner path
Ordinary shared relational pin-aware opt-in reuse protects both durable
roots and active snapshot generation leases. 21 regression tests passed
(two intentional child-process ignores); mixed workload exact at 1M rows,
30k changes, 20k old-snapshot reads. File and time tradeoffs in BENCHMARKS.
Mandatory ATOMENC3 local raw/relational owner-only envelope implemented;
15 Rust security tests passed, one intentional child-process ignore;
actual Python and Node native integration passed. New SDK package workflows
must pass across the platform matrix before publication. No external
monotonic anchor, managed PQ-only rekey, HSM, billion-row mutable/rekey or
general remote live resume proof yet.

### 2026-12-29 general mixed-write performance
Mixed indexed point DML runs now update one private catalog descriptor;
bounded deferred numeric nonunique memberships, staged primary/outer index
trees, adaptive shared census backoff and bounded compact pair sorting are
implemented. Local and prior remote ACL semantics remain preserved (new
remote CI gate must pass). Measured 1M plaintext index build 0.545s vs SQLite
0.681s, native plaintext write 2.821s vs SQLite 1.051s; native encrypted
write 5.631s vs prior 21.171s. All actual source rows, final rows/indexes,
and old snapshot reads exact. New 100k file regression gate passed.
Fresh PQ copy into a new destination creates independent random DEK and
identity, reopens/compares exact data/indexes and denies no-clobber violations.
Not a managed online PQ rekey or production-readiness determination.
