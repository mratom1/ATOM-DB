# ATOM DB 0.4.2 stable SDK source (Rust and native language SDKs)

> **Published stable SDK 0.4.2** — [GitHub release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2), [npm](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2), [PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/). Exact tested source `616673b`; eight native targets and Chromium/Firefox offline browser packages verified. Authenticated adaptive PQ compression is explicit opt-in for new PQ-only databases; old readers reject the new format at OPEN. Server/physical-device/other browser certification is separate.
Use rustc 1.90 or newer. No external database engine. Standard audited cryptographic and OS-integration dependency crates are used. Offline build: `cargo build --release --offline`. Include via path dependency `atomdb = { path = "../ATOM-DB" }` (not published).

```rust
use atomdb::Db;
let mut db = Db::create("example.atomdb", 4096)?;
let mut tx = db.transaction()?;
tx.insert(42, "မင်္ဂလာပါ".as_bytes())?;
tx.commit()?;
assert_eq!(db.get(42)?.unwrap(), "မင်္ဂလာပါ".as_bytes());
db.scan(0, u64::MAX, |id, value| { println!("{id}: {}", value.len()); Ok(true) })?;
Ok::<(), atomdb::Error>(())
```
`Db::open` existing database, `Db::create` refuses overwrite. `Tx::rollback` or dropping a transaction discards unpublished updates. `bulk_load_sorted` takes an iterator of `Result<(u64, V)>`, strictly ascending keys, empty store, no bulk collection; one commit publishes all records. `scan` callback false stops traversal. Values are bytes; CLI output uses hex. Inspect `stats().header_degraded` before mutations. Errors implement std Error. A failed commit has uncertain outcome; reopen and query/check before retrying. C ABI, Dart FFI, JNI, Python, JS/TS, C#, Go sources and verified Linux native packaging are available; see DEVELOPER_QUICKSTART.md and current test reports.

Logical export/import: `atomdb::record_stream::export(&mut source, writer)` and `atomdb::record_stream::import(&mut fresh_db, reader)`. Bounded single pass, checksums, strict record count/order, no trailing bytes, no commitment on bad data. Plaintext. CLI `export` and `import` never replace files.

0.2.0: `Db::configure_buffers(read_bytes, dirty_bytes)` adjusts separate logical page budgets (default 8 MiB each; maximum 64 MiB; read=0 disables caching; dirty>=page size). `Tx::buffered_pages()` is staged count, not byte memory. `Db::verify_each(|key, bytes| ...)` invokes a caller validator for *every* reachable record during uncached integrity checking; a failed validator aborts verification without mutation. `Stats` reports point cache hits/misses and cached pages.

0.3.0: `Db::cursor()` yields ordered `Result<(u64, Vec<u8>)>` incrementally while holding the source snapshot under exclusive lock, with terminal error surfaced once. `atomdb::compact::copy_to_new(&mut db, "new.atomdb")` creates a genuinely compacted verified copy, atomically publishes only a never-existing destination, and returns source/destination bytes plus live record count. No mutation of the old file. `atomdb compact old.atomdb new.atomdb` exposes this via CLI. An existing file is rejected. Keep the old file until application-level validation and backup are complete.

## Relational Rust API (introduced in 0.4.0; retained in 0.4.2)
Use `atomdb::relational::RelDb::create(path,4096)` for v2. `transaction()` returns RelTx: `create_table(name, Schema{columns:vec![Column{name, data_type:Type::Text, nullable:false}]})`, `insert(name,Row{id,values})`, `insert_many`, `bulk_insert_sorted`, `update`, `update_many`, `delete`, `get`, `scan`, then commit or rollback. Full `RelDb::check()` returns `(tables, total_rows)`. Raw v1 `Db` API unchanged; v2 not accepted by raw API. `atomdb::sql::execute_script(&mut db, script, visitor)` streams typed `Event` values; supported subset in SQL_COMPATIBILITY.md. Typed Rust API avoids constructing SQL from user strings; prepared typed SQL is implemented.


For bulk replacements of existing rows, use `RelTx::update_many` in one
transaction (or `SharedRelDb::write` on the shared owner):

```rust
use atomdb::relational::{Row, Value};
// db is an open RelDb; accounts has the target IDs and one integer column.
let mut tx = db.transaction()?;
let changed = tx.update_many("accounts", (1u64..=1000).map(|id|
    Ok(Row { id, values: vec![Value::Integer(42)] })))?;
assert_eq!(changed, 1000);
tx.commit()?;
```

This streams full replacement rows, in input order, with the existing
bounded dirty-page staging. Missing IDs, iterator/validation errors and
index conflicts abort the transaction; repeated IDs are sequential. A valid
empty batch writes nothing. Other-table FKs and CHECK/NOT NULL constraints,
savepoints and journal/PITR remain enforced. Unindexed tables use one
catalog descriptor update and coalesce row tree paths; indexed tables
retain per-row index maintenance. Clients whose bindings already support a local multi-statement script or
the existing explicit remote SQL batch receive this SQL coalescing without
a new native ABI symbol. Single-statement-only wrappers remain unchanged. This optimization does not implement arbitrary predicate
UPDATE, parallel writers, logical WAL or general MVCC reclamation.

## Native ABI v1
See NATIVE_ABI.md and TEST_REPORT_SDK.md. Native embedded C-compatible shared/static library supports raw and relational encrypted opens, bounded typed SQL bindings and synchronous streaming callbacks. Rust core remains independent, ABI/version and storage compatibility distinct. Other language wrappers and optional native remote SDKs are described below.

Dart/Flutter FFI source binding implemented in sdk/dart (ABI 1), full u64 BigInt, copied typed SQL events, encrypted opens, raw streaming, explicit close. See sdk/dart/README.md and TEST_REPORT_SDK.md.

Java/Kotlin-callable standard JNI source SDK implemented at sdk/android; actual Linux JVM smoke passed with -Xcheck:jni. Android JNI cross-build/runtime and packaged AAR pending. See TEST_REPORT_SDK.md.

Shared snapshot isolation implemented for Rust raw/relational API; C/Dart/JNI bindings, network transactions, parallel I/O, reclamation and WAL remain separate milestones.

Remote raw Rust client and CLI via optional server feature now implemented; relational remote query and four language-specific SDKs implemented; connection pooling remains pending. See SECURITY_DETAILS.md/test report.

### Relational TLS checkpoint

Optional default-off `server` feature: authenticated TLS 1.3 relational single-statement prepared access, parsed AST persistent table-ID ACL, separate ALPN from raw mode, bounded typed streaming, read-only/writer/admin enforcement and local cancellation. See [relational TLS protocol and limitations](SECURITY_DETAILS.md#doc-secure-relational-tls-server). This is not connection pooling, distributed SQL, full role/privilege administration, or arbitrary-query cancellation; see scope and actual test report.

### Bounded embedded SQL analytics

Implemented streaming single-table COUNT(column), SUM, AVG, MIN/MAX, aggregate projections, single-column GROUP BY, projected-expression HAVING, grouped-key ORDER BY ASC/DESC, LIMIT and EXPLAIN with existing index paths. Scope, checked arithmetic, null rules and group memory budget: [SQL_DETAILS.md](SQL_DETAILS.md#doc-sql-analytics). Legacy remote command 16 restricts expanded AST. Explicit batch command 17 checks permissions for supported analytical/join/sort queries. Scoped JOIN, DISTINCT and external spilling implemented; generalized SQL and analytical execution remain incomplete.

### Bounded indexed embedded INNER JOIN

Actual qualified-column two-table equi-join against right primary B+ ID, typed single WHERE, left.id ASC and LIMIT, bounded range batches and streamed results. See [SQL_DETAILS.md](SQL_DETAILS.md#doc-sql-join). Legacy command 16 denies join AST; explicit command 17 checks BOTH table IDs before executing. broader joins, aliases, arbitrary ordering, composite and distributed join planning remain pending.

### Bounded embedded ORDER BY / DISTINCT with encrypted spill

Real typed single-table ordinary projection ORDER BY (one projected column ASC/DESC) and tuple DISTINCT, bounded 4 MiB runs, authenticated ephemeral encrypted temporary spill, bounded 8-way multi-pass merge and 4 GiB temporary budget. See [SQL_DETAILS.md](SQL_DETAILS.md#doc-sql-external-sort) for semantics, threat limits, partial result rules and unsupported syntax. Legacy command 16 denies sort AST; explicit command 17 authorizes its table before executing.

### Composite exact tuple hash index checkpoint

ATCAT006 persistent composite (2–8 ordered typed columns) unique/nonunique equality routing with exact collision-safe singleton/posting B+ trees, transactional DML and lifecycle preservation. Embedded flat typed WHERE AND (up to 16), complete-tuple planner/EXPLAIN, residual checks; remote new AND AST denied. See [SQL_DETAILS.md](SQL_DETAILS.md#doc-composite-hash-index). Composite ordered range/left-prefix, covering/partial/full-text and full optimizer pending.

### Partial numeric equality-predicate index checkpoint

ATCAT007 persistent partial single numeric UNIQUE/nonunique B+ index with exact one-column typed equality predicate. Atomic eligibility entry/removal, conservative exact WHERE implication and named lookup, complete checks and lifecycle preservation. See [SQL_DETAILS.md](SQL_DETAILS.md#doc-partial-numeric-index). Broader/compound predicates, partial range planner, text/composite partial, covering/full-text pending.

### Numeric UNIQUE covering index checkpoint

ATCAT008 typed bounded INCLUDE payloads and actual index-only equality projection, atomic same-key covered-field updates, exact payload/table integrity check, encrypted lifecycle. Uncovered projection uses regular path. See [SQL_DETAILS.md](SQL_DETAILS.md#doc-covering-numeric-index). Nonunique/composite/text or partial covering, range index-only, schema alterations and full planner pending.

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-fulltext-index) for the current persistent exact-token index, supported syntax, format compatibility and explicit limitations.

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-constraints) for persisted typed DEFAULT, scalar CHECK, engine enforcement, column-list INSERT and catalog compatibility.

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-foreign-keys) for the ATCAT011 immediate unsigned foreign keys, bidirectional dependency metadata, RESTRICT semantics, and remote ACL requirements. Composite/self/cascade/deferred and ALTER/DROP support remain pending.

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-schema-rename) for transactional metadata-only table and column rename, reserved historical table names, backward compatibility and explicit ACL re-provisioning on restart. See [actual tests and benchmark](TEST_REPORT_ENGINE.md#doc-schema-rename-test-report).

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-schema-add-column) for transactional append-only column migration, canonical fill/default/CHECK, preserved index/FK metadata, bounded COW rewrite and limitations. [Actual tests and benchmark](TEST_REPORT_ENGINE.md#doc-schema-add-column-test-report).

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-schema-drop) for explicit transactional DROP TABLE RESTRICT, durable identity/name history, logical counts, ACL safety, compaction and limitations. [Actual tests and benchmark](TEST_REPORT_ENGINE.md#doc-schema-drop-test-report).

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-uuid-type) for exact fixed 128-bit UUID storage, strict typed bindings, unique/nonunique equality index, ABI v2 opt-in and compatibility. [Executed tests and benchmark](TEST_REPORT_ENGINE.md#doc-uuid-type-test-report).

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-decimal-type) for 38-digit exact decimal, hash equality, precise SUM and terminating AVG, capability-negotiated C ABI and documented limits. [Actual tests and benchmark](TEST_REPORT_ENGINE.md#doc-decimal-type-test-report).

## Developer kit checkpoint

See DEVELOPER_QUICKSTART.md and DEVELOPER_QUICKSTART_MM.md for tested package install/import commands and examples. Native shared ABI v1 now has optional remote_open, remote_sql, remote_query and remote_capability. Linux x86-64 developer bundle includes actual strict hybrid TLS native .so, static library, CLI/server, Python local wheel with bundled native library, Node local npm tarball with N-API addon, .NET 10 local NuGet package with Linux RID native asset, Go cgo module, Java JAR/JNI adapter, Dart FFI package, C header, C/C++/Rust and app/backend examples, third-party notices and SHA-256 checksums. No public registry publication. Python, Go, Node and C# actual embedded + strict remote tests passed; Java JVM and Dart JIT/AOT embedded latest library smoke passed. Android/Windows/macOS/iOS native package/runtime validation and full extended types/async/pooling remain staged future work, no production-readiness assertion.

For explicit atomic remote prepared batches, optimistic generation-validated writes, and strict ML-DSA certificate clients, see SQL_DETAILS.md and SECURITY_DETAILS.md.

Managed encrypted journaled Unix relational storage: use `connect_managed` Python or new `atomdb_managed_open/checkpoint/rotate` C ABI; managed handles support existing SQL/check/backup, separate management key and optional trusted minimum epoch. See SECURITY_DETAILS.md. Prior remote SDK clients continue to work when the managed server rotates its storage key; no change to account identity.

## Native generation recovery and point concurrency (development)
- Rust `SharedDb::begin_points` / `SharedRelDb::begin_points` provides tracked explicit-primary-key reads/writes, exact stale conflict outcomes and bounded reservations. See [DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-mvcc-point-transactions). Current API Rust-only; regular SQL/other SDK calls remain supported but do not expose this precise point transaction API yet.
- Unix `atomdb pitr-*` / `rel-pitr-*` CLI and Rust `pitr` module provide encrypted base/physical COW page deltas, explicitly selected generation restore to new native file, and externally retained exact checkpoints. Use a dedicated archive-aware open for an associated source; ordinary modern open/recovery rejects the marker. See [DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-physical-pitr-archive). The strict-PQ relational server accepts a pre-initialized archive with `--rel-journal --pitr-archive-dir DIR --pitr-key-file FILE --pitr-minimum-file CHECKPOINT --require-owner-keys --strict-pq-certs`; optional local trusted `--pitr-checkpoint-stdin` exports exact checkpoints, can share AUTH3 local control. No managed DEK/PITR combined cutover, external checkpoint service, logical WAL, or Windows PITR guarantee.
- [DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-distributed-range-routing) covers the native Rust strict-PQ range routing example, authenticated node probes and immutable client route map. The certificate pin is independently configured and verified before account authentication. This is static raw partition routing, not consensus, replication, failover or distributed transactions. The legacy map alone does not constrain direct clients; opt-in signed topology enrollment and dedicated Unix raw server enforce assigned ranges as described below.

## Signed static topology continuation

Native raw RF=1 signed static ownership is now implemented in `src/topology.rs`,
`src/server.rs`, and `src/distributed.rs`; see [DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-signed-static-topology)
for its exact trust model, actual CLI and Rust integration, evidence and
remaining gates. Unix ownership only; not replication, quorum consensus,
failover, dynamic rebalancing, distributed SQL or transactions.

## Authenticated recorded-time physical PITR

New v2 archives authenticate a bounded Unix millisecond observation in every
segment header, enforce a nondecreasing timeline and allow exact native
generation restore selected by recorded time under one archive lock. Old v1
archives remain generation-only and writable without conversion. See
[DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-recorded-time-pitr) for API, CLI and limitations.
This is still physical COW redo, not a complete logical WAL or independently
trusted timing service.

## Exact bounded primary-key range MVCC

Native Rust `begin_ranges/read_range` validates original inclusive raw and
relational primary-key intervals, including empty gaps, exact row bytes,
read-your-writes, and stable table descriptors before staged publication.
See [DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-mvcc-range-transactions). General SQL
predicate MVCC, old-version GC and distributed transactions remain open.

## Authenticated incremental replica archive shipping

Native Unix primary archives now export bounded encrypted bundles to an
independent enrolled read-only replica archive, authenticated against exact
trusted predecessor/target checkpoints. Live trusted-local server export,
independent restore and crash-prefix resumption supported; see
[DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-replica-archive-shipping). The Rust strict-PQ follower API and CLI also watch independently signed exact checkpoint manifests in a bounded private directory, advance an already enrolled replica, and retry transient I/O. A separate Rust verifying authority API and CLI discover bounded checkpoint proposals and authenticate an exact local replica archive before signing. Cross-host artifact delivery and external floor trust remain operator-controlled; see the worked CLI example in the shipping guide. This replica path alone supplies no election, replicated-log consensus or writable promotion. No full distributed production claim.

For Unix opt-in fixed-membership election control, build
`cargo build --locked --release --features pq-identity --bin atomdb-election`
or use the Rust `consensus_election` module. The signed artifact
exchange CLI, independent state floors and historical certificate semantics
are documented in [distributed range routing](DISTRIBUTED_DETAILS.md#durable-fixed-membership-election-control-unix-opt-in-pq-identity).
The server-pq build provides a separate strict-PQ network election
listener and operator campaign as documented in that guide. No C/Dart/
Python/Java election binding or writable leader promotion API is implemented.
The Rust ElectionNode API now supports explicit empty-genesis encrypted
replicated-log activation, durable accepted-entry artifacts and exact
majority commit proofs; see the same guide. The strict-PQ network listener
also supports bounded append/ACK/commit with verified peer receipts and exact
latest-current-term resume. Dedicated encrypted raw native application is available through the Unix Rust ReplicatedRawDb API and trusted node-raw-create/apply/check CLI for separately signed raw-batch membership. [Usage](DISTRIBUTED_DETAILS.md#authenticated-raw-batch-membership-and-quorum-only-native-application). No general SQL or C/Dart/JNI remote apply API.

The Unix Rust election API also exposes `committed_artifact` and
`install_committed_entry` for exact historical majority-proven data.
The trusted node listener's `catchup<TAB>PEER_NODE_HEX<TAB>START_INDEX<TAB>MAX_COUNT`
command pushes at most 64 retained exact proofs to a pinned peer, reporting
verified durable receipts. [Historical catch-up and repair](DISTRIBUTED_DETAILS.md#exact-committed-historical-catch-up-and-older-accepted-suffix-repair).

## မြန်မာလို အနှစ်ချုပ်

Developer သည် offline Embedded SDK သို့မဟုတ် remote Server SDK ရွေးနိုင်သည်။ Rust၊ C ABI၊ Dart FFI၊ JNI၊ Python၊ Node/TypeScript၊ .NET၊ Go wrapper များသည် target-native binary ကို လိုအပ်သည်။ Commit မရေရာသည့် error ရလျှင် ပြန်ဖွင့်၍ စစ်ပြီးမှ retry လုပ်ပါ။ Large query တွေ streaming/cursor ဖြင့် ဖတ်ပါ၊ SQL input တွေ parameter bind သုံးပါ။

The trusted node-serve-raw CLI and ElectionNetwork.attach_native_raw now attach an encrypted raw-policy replica, automatically apply committed entries, and provide explicit local status/native-check. [Usage](DISTRIBUTED_DETAILS.md#online-native-raw-application-on-the-strict-pq-listener). Local operator reads are not a globally linearizable remote SQL API.

မြန်မာလို — server run နေတုန်း quorum commit ပြီးသည့် raw data ကို native database ထဲ အလိုအလျောက်သွင်းနိုင်သည်။

## မြန်မာဘာသာဖြင့် SDK ရွေးချယ်ခြင်းနှင့် ပေါင်းစည်းသုံးစွဲခြင်း

Native developer kit ကို ဖြည်ပြီး သင့် OS/architecture အတွက် build ထားသော binary ကို ရွေးပါ။ Release checksum နှင့် platform ID စစ်ပြီးမှ သွင်းပါ။ Package registry တွင် အားလုံး production publish ဖြစ်ထားသည်ဟု မယူဆပါနှင့်။ DEVELOPER_QUICKSTART.md တွင် စမ်းပြီးသား exact install commands၊ DEVELOPER_QUICKSTART_MM.md တွင် မြန်မာလမ်းညွှန်ရှိပါသည်။

### Rust နှင့် CLI
Rust app မှ native `Db` ကို raw key/value၊ `RelDb` ကို typed relational table များအတွက် ဖွင့်ပါ။ Transaction ဖွင့်ပြီး insert/update/delete လုပ်၍ commit လုပ်မှ durable result ရရှိသည်။ Error ဖြစ်လျှင် commit မလုပ်ပါနှင့်။ Encrypted API မှ password/optional key file ပေးနိုင်သည်။ CLI command ကို help ဖြင့်စစ်ပြီး အထက်ပါ actual examples ကို သုံးပါ။ Database file တစ်ခုကို တစ်ပြိုင်နက် writable handles အများကြီးဖွင့်မည့်အစား supported shared transaction API သုံးပါ။

### C/C++ နှင့် language wrappers
`include/atomdb.h` တွင် handle၊ return status၊ typed values နှင့် callback/lifetime စည်းမျဉ်းများရှိသည်။ C/C++ မှ native shared/static library ကို architecture ကိုက်ညီအောင် link လုပ်ပါ။ Handle ပိတ်ခြင်း၊ error code စစ်ခြင်းနှင့် buffer ownership အတိုင်း free လုပ်ခြင်း အရေးကြီးသည်။ ABI capability မေးပြီးမှ UUID၊ DECIMAL၊ temporal၊ JSON အစရှိသည့် extended types သုံးပါ။ မထောက်ပံ့သော type ကို string/float အဖြစ် မသိမသာ ပြောင်းမသုံးပါနှင့်။

### Flutter/Dart
Dart FFI အသုံးပြုသော local package နှင့် OS အလိုက် native library လိုသည်။ Windows တွင် DLL၊ Linux/macOS native library format၊ Android အတွက် ABI ကိုက်ညီသည့် .so ကို package ထဲ သွင်းရသည်။ UI main isolate ကို block မဖြစ်စေရန် ကြီးမားသော work ကို isolate သို့ရွှေ့၍ bounded results ပြပါ။ Flutter Android/macOS/iOS အပြည့်အစုံ runtime verification မပြီးသေးပါ။

### Android Kotlin / Java
JNI adapter နှင့် Java API wrapper သည် native library ကိုခေါ်သည်။ Java Linux JVM actual smoke ကို စမ်းထားသည်။ Android အတွက် arm64-v8a/x86_64 binary နှင့် supported Android API ချိန်ကိုက်ရန်လိုသည်။ App private storage တွင် database ကိုထား၊ app မှ permission မလိုအပ်သော path သုံးပါ။ Actual ARM64 physical Android runtime၊ AAR distribution နှင့် latest JNI platform verification မပြီးသေးပါ။

### Python
Local wheel ကို သတ်မှတ် platform မှ install လုပ်ပြီး connect/open လုပ်ကာ SQL ကို parameterized values ပေးပါ။ Encrypted local database သည် internet မလိုဘဲ run နိုင်သည်။ Remote mode မှာ user ၏ own endpoint၊ trusted CA/pin/key file နှင့် account credentials ရှိရမည်။ Python native wheel install၊ embedded နှင့် strict TLS remote smoke ကို Linux မှာ စမ်းထားသည်။

### Go
Go cgo module မှ native library/headers ကို architecture အလိုက် ချိတ်ပေးရသည်။ Local handle lifetime ကို ထိန်း၍ transaction နှင့် streaming API သုံးပါ။ Native library မရှိခြင်းကို SQLite fallback မသုံးပါ။ Linux embedded/remote smoke ကို verification report ထဲ ကြည့်ပါ။

### JavaScript / TypeScript
Node N-API local package သည် native binary လိုသည်။ Browser သို့ တန်းယူ၍ အပြည့်အဝအလုပ်လုပ်မည် မဟုတ်ပါ။ Node backend မှ local file သို့မဟုတ် ATOM DB server ကို ချိတ်နိုင်သည်။ Web frontend တွင် backend API ကို သုံးပြီး DB credential/private key ကို client JS ထဲ မထည့်ပါနှင့်။ WASM native storage API အပြည့်အစုံကို မစမ်းရသေးပါ။

### C#/.NET
Linux RID native binary ပါသော local NuGet package ကို developer kit မှ စမ်းသုံးနိုင်သည်။ Handle disposal၊ typed parameter နှင့် streaming result ကို ပါဝင်သော sample အတိုင်း စီမံပါ။ Windows/macOS RID production packages နှင့် extended types အားလုံး runtime gate လိုသေးပါသည်။

### Server SDK နှင့် permission
Remote client က TLS CA/hostname/pin၊ account proof ကို သက်ဆိုင်ရာ developer ပိုင် server နှင့် တိုက်ရိုက်အတည်ပြုသည်။ Password/private key ကို query string၊ browser JavaScript၊ GitHub source တွင် မထည့်ပါနှင့်။ Read-only account ကို user-facing read workload အတွက် သီးသန့်သုံးပါ။ Write ခွင့်ရှိသူများကိုသာ writer role ပေးပါ။ Permission သည် public key ကပ်ထားရုံဖြင့် မပြီးဘဲ server authentication နှင့် ACL အရ စစ်သည်။ Network က ပြတ်သွားသော write ကို အောင်/မအောင် မသေချာလျှင် server state ကို စစ်ပြီးမှ retry လုပ်ပါ။

### Offline application
Embedded mode ကိုရွေးပါက user data အားလုံးကို device ပိုင်ရှင်၏ local .atomdb တွင် ထိန်းနိုင်သည်။ ATOM ပိုင် server သို့ account သွင်းရန်၊ data transfer လုပ်ရန် မလိုပါ။ Backup/export လုပ်လိုမှ အလိုအလျောက်မဟုတ်ဘဲ app/owner policy အတိုင်း ပြုလုပ်ပါ။ Data migration မတိုင်မီ original database backup၊ row count နှင့် type checks အရင်လုပ်ပါ။

### Compact raw CLI / Rust developer example (development)
```sh
atomdb packed-create data.atomdb
atomdb packed-put data.atomdb 42 "မြန်မာ"
atomdb packed-get data.atomdb 42
atomdb packed-check data.atomdb
atomdb packed-copy old-native-raw.atomdb new-packed.atomdb
atomdb --encrypted password.txt packed-copy existing-encrypted.atomdb new-encrypted-packed.atomdb
```
Rust: `atomdb::packed_raw::CompactRawDb::create`, `open`, `create_encrypted`, `open_encrypted`, `transaction`, `get`, `scan`, `verify_each`. Encryption is preserved on copy; existing target is refused and source is unchanged. Mode 5 supports raw KV only, not a drop-in replacement for relational SQL.
မြန်မာ။ အသစ်ဖန်တီးရန် packed-create၊ CRUD အတွက် packed-put/get/delete/scan၊ အတည်ပြုစစ်ဆေးရန် packed-check၊ မူလ raw DB မှ အသစ်တစ်ဖိုင်သို့ ပြောင်းရန် packed-copy ကိုသုံးသည်။ မူလဖိုင် မဖျက်ပါ။

### Optional compressed raw CLI/Rust
```sh
atomdb compressed-create data.atomdb
atomdb compressed-put data.atomdb 42 "မြန်မာ"
atomdb compressed-get data.atomdb 42
atomdb compressed-check data.atomdb
atomdb --encrypted password.txt compressed-copy existing-encrypted-native-raw.atomdb new-compressed.atomdb
```
Rust: `CompactRawDb::create_compressed`, `open_compressed`, `create_compressed_encrypted`, `open_compressed_encrypted`, followed by the same transaction/get/scan/verify APIs. The copy utility accepts healthy mode-1 native raw source only, never overwrites its input or existing destination, and verifies every logical key and value before publishing. The current C ABI and SQL table APIs do not expose mode 6 as a relational format.

မြန်မာ။ Mode 6 အသစ်ကို compressed-create ဖြင့် စတင်ပြီး compressed-put/get/delete/scan/check ကို အသုံးပြုနိုင်သည်။ မူလ raw ဖိုင်မှ compressed-copy ပြောင်းပါက source ကို မပြောင်းဘဲ target အသစ်မှာ record တစ်ခုချင်း တူညီမှု စစ်သည်။ SQL database အစားထိုး mode မဟုတ်ပါ။

### Same-mode offline raw compaction (development)
```sh
atomdb packed-compact old-packed.atomdb new-packed.atomdb
atomdb --encrypted password.txt compressed-compact old-compressed.atomdb new-compressed.atomdb
```
Rust: `CompactRawDb::compact_copy(destination, credentials)`, with optional destination credentials only for an encrypted source. It creates a separate same-format database, verifies all live keys/values and publishes without clobbering; old file is unchanged and the new database has an independent identity/generation history. This reclaims physical size in a replacement *copy*, not automatic in-place page reuse. Applications must close the old file and deliberately adopt the verified new file; preserve the original and any relevant backups, snapshots and references until the owner approves cutover. No automatic deletion.

မြန်မာ။ packed-compact/compressed-compact ဖြင့် မလိုအပ်တော့သော page များ မပါသော database အသစ်ကို ဖန်တီးနိုင်သည်။ မူလဖိုင်နှင့် identity/history မဖျက်ပါ။ Database အသစ်မှ key/value အားလုံးအတိအကျစစ်ပြီးမှ ထုတ်ပေးသည်။ လက်ရှိဖိုင်ကို အလိုအလျောက် အစားမထိုးပါ၊ online page reuse မဟုတ်ပါ။

### Opt-in live raw page reuse (development)
For an exclusive mode-5 or mode-6 native raw handle only:
```rust
use atomdb::{packed_raw::CompactRawDb, packed_reuse::ReusePolicy};
fn update_existing(password: &[u8]) -> atomdb::Result<()> {
    let mut db = CompactRawDb::open_compressed_encrypted("data.atomdb", password, None)?;
    db.enable_page_reuse(ReusePolicy::default())?;
    let mut tx = db.transaction()?;
    tx.put(42, b"updated")?;
    tx.commit()?;
    let stats = db.reuse_stats();
    println!("physical reuse allocations: {}", stats.reused_allocations);
    Ok(())
}
```
This setting is per open handle and opt-in, not stored as a persistent file option. It protects both valid superblocks, scans all reachable page references into bounded bitmaps, retains a bounded free pool, and automatically refreshes after configured committed growth. A newly retired tree page remains in quarantine until a subsequent alternate-header commit is durable; rollback or abort never promotes it. A bitmap budget limit falls back to append-only on the next operation, while damaged reachability fails closed. The API does not apply to relational SQL, shared snapshots, distributed or PITR/journal formats. New writes to available physical pages use fresh authenticated encryption nonces. Old logical file length does not shrink by itself: compact-copy is the separate operation to reduce existing high-water size.

မြန်မာ။ Native packed/compressed raw DB တစ်ခုကို သီးသန့်ကိုင်တွယ်သည့်အခါ enable_page_reuse တစ်ကြိမ်ခေါ်ထားလျှင် မသုံးတော့သော page များကို နောက်ထပ် commit များတွင် အလိုအလျောက်ပြန်သုံးနိုင်သည်။ Superblock နှစ်ခုမှ အသုံးပြုဆဲ page များကို မပြောင်းပါ။ Rollback/crash ဖြစ်သော transaction ၏ page များကို လုံခြုံသော generation အတည်ပြုမှသာ ပြန်သုံးသည်။ SQL/PITR/shared/distributed နှင့် မကိုက်သေးပါ။ ရှိပြီးသား file အရွယ်ကို သေးစေရန် compact-copy သီးခြားသုံးရသည်။

### Optional bounded embedded cache/staging budget

The additive C ABI symbol `atomdb_configure_buffers(handle, read_bytes, dirty_bytes)` sets the existing engine budgets for exclusive local raw or relational handles without changing file format, encryption, or durability. Read may be zero (cache disabled), each budget is at most 64 MiB, dirty staging must fit one configured page. Remote and managed shared handles reject this operation; their server/application resource profile controls resources. Python local Database exposes `configure_buffers(read_bytes, dirty_bytes)`, for example `db.configure_buffers(32*1024**2, 8*1024**2)` for a measured larger working set. The default remains bounded 8 MiB read and dirty, and mobile applications can select smaller limits. Cache populates on demand; these are page/staging budgets, not whole-process RSS limits. A missing new symbol in an old binary reports an explicit upgrade error.

မြန်မာ။ SDK မှတစ်ဆင့် local DB ၏ read cache နှင့် dirty staging ကို byte အရေအတွက်ဖြင့် အကန့်အသတ်အတွင်း ပြောင်းနိုင်သည်။ 64MiB ထက် မပိုရ၊ read cache ကို 0 သတ်မှတ်နိုင်ပြီး dirty staging အနည်းဆုံး page တစ်ခုစာ ရှိရမည်။ Password၊ encryption၊ format နှင့် durability မပြောင်းပါ။ Remote/managed shared handle များအတွက် server/app resource profile ကို သုံးရမည်။ အခြေခံ default 8MiB ဖြစ်၍ mobile တွင် ပိုနည်းစေနိုင်သလို workload ကြီးပါက 32MiB စသဖြင့် တိုင်းတာရွေးနိုင်သည်။ Python တွင် `db.configure_buffers(32*1024**2,8*1024**2)` ဟုခေါ်နိုင်သည်။

Official local Python extended SQL now has `execute_typed`, `query_typed`, and `each_typed` (read-only streaming), preserving legacy base-mask behavior. Explicit Python UUID, Decimal, DateDays, TimeMicros, TimestampMicros and JsonText values negotiate the full native type mask. Exact 38-digit decimal and original JSON text are preserved; invalid parameters and destructive typed read queries fail closed. This is a local SDK capability, not a claim of all remote languages/platforms.

မြန်မာ။ Python local SDK ၏ typed API တွင် UUID၊ exact Decimal၊ date/time/timestamp နှင့် JSON field များ ပြည့်စုံစွာ negotiate လုပ်နိုင်သည်။ `query_typed` နှင့် `each_typed` သည် read-only ဖြစ်ပြီး write query ကို reject လုပ်သည်။ မူလ base method များကို ဆက်သုံးနိုင်သည်။

### Experimental local relational reuse

Exclusive ordinary local relational databases may explicitly call `RelDb::enable_page_reuse(ReusePolicy::default())` (Rust), `atomdb_enable_relational_reuse(handle, bitmap_bytes, free_page_limit, refresh_growth_pages)` (C), or Python `db.enable_page_reuse()`. `reuse_stats()` / `atomdb_relational_reuse_stats` reports eligible pool pages, reused allocations, refreshes, and budget limitations. This opt-in is per open, not persistent, requires an initial complete integrity check and bounded two-header census, and may fall back to append. Journaled, managed, rotatable and shared snapshot handles are refused; do not assume a universal throughput gain. Choose explicit compaction when necessary and preserve backups.

မြန်မာ။ Local relational exclusive handle အတွက် Rust/C/Python မှ page reuse ကို ကိုယ်တိုင် opt-in ဖွင့်နိုင်သည်။ Database ပြန်ဖွင့်လျှင် နောက်တစ်ကြိမ် ဖွင့်ရန်လိုသည်။ အစပိုင်းတွင် full integrity check နှင့် header နှစ်ခု reachability အစစ်အမှန် စစ်ရသဖြင့် အချိန်လိုနိုင်သည်။ Stats မှ ပြန်သုံးထားသော pages နှင့် budget ကန့်သတ်မှုကို ကြည့်နိုင်သည်။ မရောက်နိုင်သော page သက်သက်ကိုသာ သုံးပြီး format မပြောင်းပါ။ Shared snapshot၊ journal/PITR၊ managed/rotatable တွင် ခွင့်မပြုပါ။

### Direct local primary-key row lookup (additive ABI 1 symbol)

`atomdb_relational_get(handle, table_utf8, table_len, id, accepted_type_mask, callback, user)` returns a single borrowed ROW event on success, values are primary ID then declared schema fields. Missing row returns ATOMDB_NOT_FOUND with no callback; an unknown table or malformed input returns ATOMDB_INVALID. A nonzero callback returns ATOMDB_CANCELLED. The handle is local relational (including supported managed relational), not raw or remote. Existing SQL ABI and type masks are unchanged. The C header exposes the additive symbol; Python `Database.get(table, id, typed=False)` is a verified convenience wrapper. Other language wrappers may continue using parameterized SELECT or bind the documented native symbol; do not assume a wrapper-specific method exists before it is implemented and tested.

မြန်မာ။ C ABI မှ column အားလုံးနှင့် primary ID ကို တစ်ကြိမ်တည်း callback ဖြင့် ဖတ်နိုင်သည်။ Row မရှိလျှင် NOT_FOUND၊ table မရှိလျှင် INVALID ဖြစ်သည်။ Python မှ get method အသုံးပြုနိုင်ပြီး အခြား SDK များသည် parameterized SELECT သို့မဟုတ် C ABI binding သုံးနိုင်သည်။ Remote authorization ကို မကျော်လွှားနိုင်ပါ။


### Verified standalone embedded SDK preview archives

The core workflow builds the native embedded engine, stages an OS/architecture-specific archive with commit identity, tests the bundled Python SDK against its bundled library (without a source-tree library override), executes packaged CLI CRUD/integrity checks, and on Unix compiles and executes the C smoke program against the bundled library. Windows C ABI is exercised through the packaged Python ctypes tests; the standalone C compiler smoke is not claimed there. A passing main push uploads the archive and SHA-256 checksum as an Actions artifact for 14 days. The archive also contains individual file checksums and a dependency-license inventory. Download from the [core workflow](https://github.com/mratom1/ATOM-DB/actions/workflows/ci.yml), select a successful run/OS, extract, verify the checksum, and read PACKAGE.json and PACKAGED_TEST_RESULT.txt. The bundled platform library is discovered by the Python SDK: set PYTHONPATH to the extracted sdk/python directory and import atomdb. The preview includes native C ABI, CLI and Python, not all language-specific binary packages, Studio installers or server/distributed deployment packages.

မြန်မာ။ GitHub Actions မှ native embedded SDK archive ကို platform အလိုက် ထုတ်သည်။ Archive ထဲက library ဖြင့် Python test၊ CLI CRUD/integrity နှင့် Unix C smoke ကို အစစ်အမှန် စမ်းပြီးမှ upload လုပ်သည်။ Windows မှာ bundled Python ctypes ဖြင့် C ABI ကို စမ်းသည်။ Archive ကို ဖြည်ပြီး checksum စစ်၊ PACKAGE.json နှင့် PACKAGED_TEST_RESULT.txt ဖတ်ပါ။ Python အတွက် ဖြည်ထားသည့် sdk/python ကို PYTHONPATH သတ်မှတ်ပြီး atomdb import လုပ်ပါ။ ဤ preview ထဲတွင် Studio installer၊ server/cluster distribution နှင့် SDK language အားလုံး၏ binary package မပါသေးပါ။


JSON path extraction uses Rust `atomdb::relational::JsonPath::parse` and
`Json::extract_json` / `Json::scalar_text`. For the typed SQL/Python API:
`db.query_typed("SELECT JSON_VALUE(doc,?), JSON_EXTRACT(doc,'$.n') FROM t WHERE id=?", ("$.name", Unsigned(1)))`.
Text scalar and exact JSON typed fragment are distinct results. See SQL details
for path and legacy-remote constraints.

မြန်မာ။ Rust SDK နှင့် Python typed SQL မှ path တစ်ခု သတ်မှတ်၍ JSON အတွင်း
scalar စာသား သို့မဟုတ် မူရင်း JSON fragment ကို ရယူနိုင်သည်။ JSON_EXTRACT
typed result အတွက် typed SDK method သုံးပါ။

### Additional OS SDK validation

In addition to the verified Windows x64/Linux x64/macOS ARM64 embedded SDK archives, dedicated GitHub workflows test other platforms. [Android SDK and emulator](https://github.com/mratom1/ATOM-DB/actions/workflows/android-abi-validation.yml) builds an AAR containing ARM64-v8a/x86_64 native core/JNI and Java classes, and a disposable consuming APK for x86_64 emulator runtime. [Apple native SDK](https://github.com/mratom1/ATOM-DB/actions/workflows/apple-abi-validation.yml) builds/packages macOS Intel/ARM64 and iOS device/simulator XCFramework and runs the iOS simulator packaged C ABI fixture. [ARM64 desktop SDK](https://github.com/mratom1/ATOM-DB/actions/workflows/arm-desktop-validation.yml) targets native Linux ARM64 and Windows ARM64 testers. The GitHub run must actually pass before a runtime/artifact is marked verified. Android/Apple device signing and physical runtime are distinct from emulator/simulator tests; no automatic App Store/Play Store publishing. Browser frontend can call a trusted backend; browser-native WASM local file storage is not yet production-ready.

မြန်မာ။ Windows/Linux x64၊ macOS ARM64 ပြီးသည့်နောက် Android ARM64/x86_64 AAR၊ iOS device/simulator XCFramework၊ macOS Intel နှင့် Windows/Linux ARM64 အတွက် သီးခြား GitHub Actions workflow များဖြင့် build/test/package ထပ်စစ်သည်။ Emulator/simulator runtime အောင်ခြင်းသည် ဖုန်းအစစ်စမ်းပြီးခြင်း၊ store signing သို့မဟုတ် browser WASM offline database အသင့်ဖြစ်ခြင်း မဟုတ်ပါ။ CI အစစ်အမှန် အောင်မြင်မှ artifact/runtime ကို verified ဟု သတ်မှတ်မည်။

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


### Python native wheel validation

All six OS/CPU wheels passed real pip install and encrypted CRUD/reopen in isolated consumer virtual environments at [52134547913](https://github.com/mratom1/ATOM-DB/actions/runs/52134547913). Linux x86_64/aarch64 are source-built manylinux_2_28 wheels with auditwheel validation; macOS 13.0 x86_64/arm64 and Windows amd64/arm64 native wheels have honest platform tags. Independent download validated SHA-256 and every wheel RECORD member, actual runtime evidence and Apache-2.0 notices. Package name atomdb-sdk, 0.4.0; registry publication requires the owner’s trusted publisher. npm package scope is @mratom/atomdb; six-platform universal gate still running.

မြန်မာ။ Python wheel ၆ မျိုးလုံး platform native CI တွင် pip install နှင့် encrypted CRUD/reopen အောင်မြင်ပြီး SHA-256/RECORD/Apache license အားလုံးကို ထပ်စစ်ထားသည်။ Linux manylinux ABI အစစ် စစ်ထားသည်။ npm ကို @mratom/atomdb အမည်ဖြင့် ဆက်လက်စမ်းနေသည်။


**PyPI live — Python:** `python -m pip install atomdb-sdk`. [0.4.0 on PyPI](https://pypi.org/project/atomdb-sdk/0.4.0/) includes all six Windows/Linux/macOS x64/ARM64 wheels. A fresh venv actually downloaded from PyPI and passed encrypted CRUD/reopen. This is the embedded SDK; server/PQ native builds are separate.

မြန်မာ။ PyPI တွင် Python embedded SDK ကို တင်ပြီးဖြစ်သည်။ pip က ကိုယ့် OS/CPU အတွက် wheel တစ်ခုသာ ရွေးမည်။

### Public npm — Node.js / TypeScript

`npm install @mratom/atomdb` ([npm 0.4.0](https://www.npmjs.com/package/@mratom/atomdb)). All six Node-API platform consumers and universal package passed [CI](https://github.com/mratom1/ATOM-DB/actions/runs/52139323293); fresh Linux consumer installed the published 0.4.0 from npm and verified encrypted CRUD, UINT64 max, Myanmar Unicode/emoji, blobs, savepoints, wrong password, reopen, and embedded-only remote rejection. Published universal tarball SHA-256: `b3c9f4de2bb8363c31d4be47c601463ed2ec1ea15f45e153e1534f4371627f4a`.

မြန်မာ။ npm package ကို public registry တင်ပြီး fresh install၊ မြန်မာစာ၊ encrypted CRUD/reopen စစ်အောင်မြင်သည်။ Windows/Linux/macOS x64/ARM64 library ၆ မျိုးပါဝင်ပြီး ကိုယ့် OS/CPU ကို runtime မှာ ရွေးသည်။ Remote server မပါဝင်ပါ။

### Actual mandatory owner PQ SDK entry points
Source APIs below require a native `pq-identity` build (capability 3).
Previously published 0.4.0 registry binaries do not acquire new APIs.
Linux x86_64 actual native tests exercised all these language bindings.

| SDK | Create/open and owner-key API | Atomic batch / generation |
|--|--|--|
| C | atomdb_pq_only_create/open_anchored, atomdb_pq_owner_keypair | atomdb_sql_batch_with_types / atomdb_relational_generation |
| Rust | Db/RelDb::create_pq_only, open_pq_only_anchored; OwnerKemKey | native atomic APIs / committed generation |
| Python | PqOwnerKeyPair.generate, Database.create_pq_only/open_pq_only | execute_atomic_batch / native_generation |
| Node | generatePqOwner, Database(...pqOnly...) | executeAtomicBatch / nativeGeneration |
| Go | GeneratePqOwner, CreatePqOnly/OpenPqOnly | ExecuteAtomicBatch / NativeGeneration |
| C#/.NET | PqOwnerKeyPair.Generate, Database.CreatePqOnly/OpenPqOnly | ExecuteAtomicBatch / NativeGeneration |
| Dart | AtomDbLibrary.generatePqOwner/createPqOnly/openPqOnly | sql(atomicBatch:true) / nativeGeneration |
| Java/JNI (Kotlin uses Java class) | AtomDatabase.generatePqOwner/createPqOnly/openPqOnly | sqlAtomicBatch / nativeGeneration |

Each has exact rollback anchor capture and owner credential rewrap. The
caller must retain the independently trusted 112-byte anchor outside the
database, and refresh it after commits. Exact capture hashes the entire
committed ciphertext prefix. The 2400-byte private owner secret must stay
separately protected; public key alone is not a read credential. Key rewrap
is distinct from DEK rotation. Linux actual installed npm and pip packages
passed; new Android/iOS and desktop platform artifacts require their CI
runtime checks. Java test ran on desktop JVM, not a physical Android phone.

မြန်မာ။ SDK အကုန်တွင် native implementation ကို တိုက်ရိုက်ခေါ်ထားသည်။
Public key ဖြင့် database ဖန်တီးနိုင်သော် owner private key နှင့်
သီးခြားသိမ်းထားသော နောက်ဆုံး trusted anchor မရှိလျှင် ဖွင့်မရပါ။
Password fallback မရှိ၊ သက်တမ်းကုန် key နှင့် stale anchor တို့ကို
ငြင်းပယ်သည်။ Android/iOS စက်အစစ်နှင့် cross-platform CI အောင်မှသာ
အဆိုပါ binaries ကို release အဖြစ် သတ်မှတ်ရမည်။

Fresh owner-DEK copy methods are additive: C `atomdb_pq_fresh_copy`,
Rust `compact::pq_only_raw/relational`, Python `fresh_pq_copy`,
Node/Dart/Java `freshPqCopy`, Go/.NET `FreshPqCopy`. Supply a **new path**
and locally held owner keypair. Result is the exact new anchor; the old
source remains available unchanged. No existing destination overwrite.
This is not online managed rotation. Guard version/capability and use
actual newly built binaries, not the older registry versions.
