# ATOM DB architecture (historical foundation 0.1.0, evolved to unreleased 0.4.0)

**Current architecture and scope:** CURRENT_FEATURE_MATRIX.md, STORAGE_FORMAT.md, SECURITY_DETAILS.md, SQL_DETAILS.md, SECURITY.md and TEST_REPORT_ENGINE.md. The foundation below records how the engine began; subsequent independently implemented layers are not absent merely because they were future work in this foundation.

ATOM DB is an independent Rust storage engine, not a wrapper around any existing database. It starts with an embedded, binary-keyed record layer, with a stable boundary for the future catalog, relational query executor, transaction manager, SDK and network server.

## Implemented foundation
- `Db` owns one file and an exclusive OS lock. This first release deliberately serializes access and blocks other processes. Each transaction holds a Rust mutable borrow. `Tx` holds a private root, allocated page count and record count.
- Immutable copy-on-write pages, checksummed dual superblocks, ordered data sync then header publication and full sync. Acknowledgment comes after sync succeeds. A failed commit poisons the handle; reopen and inspect. No WAL yet: shadow paging is the current experimental commit strategy.
- Fixed-size physical pages (4/8/16/32/64 KiB), slotted variable-length leaf entries, overflow pages, persistent B+ tree with `u64` keys, separators and offsets. Child and overflow IDs point to lower page IDs, enforcing acyclic pointer chains. No page or record collection proportional to database size.
- Random point read via binary search, range scan via bounded-depth traversal with callback cancellation, transactional insert/update/delete/upsert. Sorted bulk load builds balanced levels bottom-up with only one pending group per level, amortizing disk writes. New data is never published before commit.
- `check` traverses reachable pages, verifies checksums, balanced tree depth, fence constraints, value length and count. On a degraded superblock, reads may recover the prior snapshot explicitly flagged in stats; writes are blocked. Corruption in the selected valid header's tree is an error, not a silent fallback.

## Planned boundaries
1. Page cache with configurable byte budget, transaction-local page allocation/recycling, online vacuum/compaction, overflow streaming, native import/export and crash-safe format migration.
2. Catalog and typed row serializer, B+ secondary/composite indexes, uniqueness and metadata statistics. SQL tokenizer/parser/AST, plan and bounded operators (iterator/batch, spill, joins, aggregates, prepare).
3. WAL with recovery and bounded checkpoint, MVCC snapshots/version reclamation, locking/deadlocks, configurable concurrency. Formal transaction semantics and crash matrices before calling ACID complete.
4. Audited authenticated page/log encryption, independent key management, KDF, key rotation, backup/restore and threat-model tests. Authentication and RBAC for server mode with TLS.
5. C ABI (explicit handle lifetime and errors), CLI, embedded SDKs, remote protocol with framed bounded messages, cancellation and resource profiles. Flutter Studio consumes paginated results, never an entire table.
6. Replication and consensus semantics, partition routing, failure testing, distributed transactions only with defined verified consistency. Keep embedded mode independent.

No existing database engine is embedded or linked. No external crate is required for this checkpoint. Do not mistake this record layer for a complete relational, server or distributed DBMS.

## Borrow the best ideas, not the engines
Keep features modular and independently measured. Embedded mode targets SQLite-style single-file convenience and offline portability; transactional server mode targets PostgreSQL-style explicit correctness, SQL semantics and rich indices; document fields target MongoDB-style mixed structured/flexible data; cache extension targets Redis-style low-latency caching without weakening database durability; analytics extension targets ClickHouse-style columnar/vectorized execution and partition pruning. Optional modules should not bloat the embedded runtime. LSM/write-optimized storage, vector search, TTL and changefeeds are candidates only after the core is stable; compare tradeoffs on the same workload. No brand or feature implies compatibility or equivalent performance.

## 0.2.0: bounded transaction-local staging and point cache
On-disk format remains v1. A transaction uses an in-memory tree overlay of virtual IDs >= 2^63, which never appear in physical files. Only private nodes may be overwritten in-memory. Committed pages remain immutable. Dirty nodes are resolved postorder, child before parent, into append-only physical pages on budget threshold or commit. No physical page references a virtual ID; all immutable pointer ordering and checksum validations are preserved. Spill writes are uncommitted until alternate-superblock publication. Rollback and process abort do not publish the staged root. Old physical pages remain allocated; this is write-amplification reduction, not automatic free-list recycling.

Default read cache and dirty staging each use 8 MiB logical-page budgets, independently configurable via `configure_buffers` (0 disables read cache, dirty >= page size, each cap <=64 MiB). Decoded data uses additional Rust container overhead; a single edit may temporarily exceed staging budget by a bounded tree path. Committed immutable point pages cached in bounded FIFO map; no uncommitted/reusable physical IDs cached. Integrity traversal bypasses cache, clears previous cache, and `verify_each` permits exact streamed record validation. All storage checks are independent of the cache.

## 0.3.0 — portable checksum acceleration, LRU and verified offline copy compaction
CRC32C is computed by a portable slicing-by-eight lookup table, tested against byte-wise v1 CRC for every length 0..2048 and split chunks. No on-disk checksum or format change; no unsafe instruction or special CPU capability. Point cache uses a bounded map + LRU timestamp set (both at most cache capacity); recently touched index roots remain hot and stale clocks cannot cause unbounded growth.

`RecordCursor` traverses one leaf plus one bounded child-ID iterator per tree level and yields values lazily under a mutable handle borrow. `compact::copy_to_new` validates the source, bulk-builds a new database in a unique same-directory temporary file, checks the new tree, compares all key/value pairs by two cursors, commits and closes it, then publishes a new path with an atomic no-replace hard link. The source is never mutated; only the program-owned temporary link is removed. On Unix directory entries sync before/after temp removal. A failed verification never publishes a destination; a publication sync error may leave a valid destination and must be inspected before retry. Filesystems without hard links fail rather than overwrite. A crash may leave a private temporary file; explicit cleanup/recovery planned. Windows/macOS physical execution not tested. This is offline copy-compaction, not an in-place vacuum/free-list allocator.

## 0.4.0 — separate relational roots and SQL bootstrap
V2 relational databases use an independent catalog B+ tree and one ordered row-ID B+ tree per table, all sharing one physical append-only page store. Each table's typed descriptor records root, count and named columns. `RelTx` switches private tree root for a table operation, materializes the modified private root, restores private catalog, updates the descriptor, then eventually publishes one durable superblock; other tables and committed catalog remain untouched until commit. Batch paths coalesce edits; sorted bulk inserts into fresh tables stream directly. V1 raw mode remains compatible and intentionally distinct. `RelDb::check` validates catalog and every table's fences/row decode/count; duplicate names/roots fail. Initial SQL grammar uses a bounded independent tokenizer/parser and direct streaming executor, with indexed `WHERE id` and scans for other predicates. No old engine used. Next: efficient primary string/composite and secondary indexes, full catalog indexes, typed constraints/expressions and WAL/MVCC/security.

In-process shared owner and raw/relational immutable snapshots implemented. Physical I/O serialized, snapshot metadata retained via Arc; no page reclamation, multi-process readers, parallel writer I/O or WAL yet. See DISTRIBUTED_DETAILS.md.

## မြန်မာလို အနှစ်ချုပ်

Rust core ထဲတွင် disk page storage၊ B+ Tree၊ cache၊ SQL parsing/planning နှင့် transaction စနစ်တို့ သီးခြားရှိသည်။ UI နှင့် SDK များသည် C ABI သို့မဟုတ် ထောက်ပံ့ထားသော network API မှ core ကို ခေါ်သုံးသည်။ Data အားလုံးကို RAM ထဲ တစ်ခါတည်း မတင်ရန် ရည်ရွယ်ထားသည်။ Embedded တွင် internet မလိုဘဲ self-hosted remote mode တွင် မိမိပိုင် endpoint များသာ သုံးသည်။

## မြန်မာဘာသာဖြင့် အင်ဂျင် တည်ဆောက်ပုံ အသေးစိတ်

ATOM DB ၏ Rust core မှာ binary page store၊ native B+ tree၊ relational catalog၊ SQL parser/validator/executor၊ storage transaction နှင့် optional TLS server ဟူသော အပိုင်းများ ခွဲထားသည်။ Existing SQLite/PostgreSQL စသည်တို့ကို အောက်ခံ engine အဖြစ် မသုံးပါ။ Standard audited crypto/network/OS library များကိုတော့ cryptographic primitive နှင့် system integration အတွက် သုံးခြင်းဖြစ်သည်။

1. **Storage path:** Database open တွင် version/size/generation ကို စစ်သည်။ Point lookup ပြုလုပ်လျှင် root မှ child pointer အတိုင်း B+ tree ကို အဆင့်လိုက်ရှာပြီး တစ် database လုံး RAM ထဲ မဖတ်ပါ။ Cache နှင့် staging memory ကို ကန့်သတ်ထားလို့ large dataset အတွက် bounded page loading ဖြစ်သည်။
2. **Writes:** COW သည် ပြောင်းထားသော leaf/path page အသစ်တည်ဆောက်ပြီး commit အတည်ပြုမှ root/header generation အသစ် publish လုပ်သည်။ Abort/rollback မှာ old generation ကို ဆက်ဖတ်နိုင်သေးသည်။ အပို page များက file size တိုးစေနိုင်သဖြင့် sorted bulk loading၊ staged writes နှင့် verified offline compaction က သက်သာစေသည်။
3. **Relational path:** SQL tokenizer/parser မှ statement ကို AST အဖြစ်ပြောင်း၊ schema နှင့် type/constraint စစ်၊ available index path ကို ရွေးပြီး native storage မှ result stream ပြန်ထုတ်သည်။ General cost optimizer မပြီးသေးသဖြင့် EXPLAIN နှင့် workload benchmark ကို အားထားပါ။
4. **Encryption path:** Page abstraction အောက်တွင် authenticated encrypted backing ထားသဖြင့် ordinary DB operations သည် encrypted-at-rest data ကို လိုအပ်သလောက်သာ ဝင်ရောက်သည်။ Key custody နှင့် rollback anchor ကို engine အပြင် သီးသန့်ထိန်းရန်လိုသည်။
5. **Embedded:** App ထဲ SDK ကို link/import ပြုလုပ်ပြီး developer ၏ device sandbox တွင် native file ကို ဖွင့်သုံးနိုင်သည်။ Internet၊ service account၊ ATOM owner server မလိုပါ။
6. **Server:** Developer/organization ၏ ကိုယ်ပိုင် server တွင် ATOM DB process ကို run ပြီး client များက TLS ဖြင့်တိုက်ရိုက်ချိတ်နိုင်သည်။ Native owner key နှင့် account permissions တို့ကို server ပိုင်ရှင် စီမံရသည်။
7. **Distributed:** Signed range topology၊ replica archive နှင့် quorum replicated raw log တို့သည် သီးခြား scope များဖြစ်သည်။ Data owner က node တစ်ခုစီကို ကိုယ်တိုင် deploy ပေးရမည်။ General relational multi-shard transaction မပြီးသေးပါ။
8. **SDK / Studio:** Rust native library ကို C ABI အဖြစ်ထုတ်၍ Dart FFI၊ JVM JNI၊ Python၊ Go၊ Node နှင့် .NET wrapper များမှ ခေါ်သုံးသည်။ Flutter UI သည် native engine ၏ actual data CRUD/SQL ကို လုပ်ဆောင်ပြီး cursor-based page များသာ ဖတ်ရန် ရည်ရွယ်သည်။ Platform-specific runtime test မရှိသေးသော OS ကို အောင်သည်ဟု မဆိုပါ။
