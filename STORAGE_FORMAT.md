# Experimental .atomdb format v1

Product source version 0.4.2 retains existing native formats and adds the authenticated adaptive opt-in relational format for new PQ-only databases; old readers fail closed. Existing databases are not silently converted. See ADAPTIVE_PQ_COMPRESSION_CANDIDATE.md. References to 0.4.0 identify when specific formats were introduced or tested, not a new on-disk format version.
All integers unsigned little endian. Offsets and IDs use checked u64 arithmetic. No encryption in v1. CRC32C uses standard Castagnoli polynomial, detects accidental corruption only.

Two 4096-byte header slots at offsets 0 and 4096. Data region starts at 8192. Page ID 1 maps to 8192; `offset = 8192 + (id-1)*page_size`. Supported page sizes 4096, 8192, 16384, 32768, 65536. ID 0 is empty root/null pointer.

Header offsets: 0–7 ASCII `ATOMDB01`; 8–11 format version=1; 12–15 page size; 16–23 generation; 24–31 root ID; 32–39 committed page count; 40–47 logical record count; 48–4091 reserved zero; 4092–4095 CRC32C over bytes 0–4091. Both initial headers generation zero. Later generation g lives in slot g mod 2. Highest valid header selected; a single valid slot is flagged degraded and mutations blocked. Valid committed header with a truncated file or corrupt root fails. Unreachable pages beyond committed page count are never visible and can be overwritten on later normal transactions.

Page CRC u32 at 0, covering bytes 4..end; kind byte at 4 (1 leaf, 2 inner, 3 blob); u32 count/length at 8; u64 first child/next pointer at 16; bytes not specified are reserved. Payload begins 24.

Leaf slots 24 bytes: key u64, value length u32, inline offset u32, first overflow ID u64. Entries sorted strictly ascending. Inline bytes pack backward from page end, no gaps. Values up to 512 bytes inline; larger values use overflow pages. Maximum supported value 16 MiB. Zero-length value legal. Inner slots 16 bytes: right-subtree lower fence key u64 and child page ID u64, with leftmost child stored at offset 16. A singleton inner page is legal during sorted bulk loading; all leaves share depth. Upper fence exclusive; deletion leaves empty nodes rather than merging. Blob header points to next (lower) ID, payload exactly length bytes. Chains must total declared length. All pointers to earlier pages; maximum tree depth 64.

Commit: write private immutable pages; sync_data; write alternate header; sync_all; only then report success. Rollback never publishes root. A failed sync or header write is uncertain, close and reopen; not safe to retry without reconciliation. The old snapshot remains reachable until removed by a future explicitly implemented compaction. File creation directory-entry durability and power-loss behavior of actual devices are not certified. Logical WAL and online page recycling/free-space reclamation remain pending; authenticated commit intents and physical PITR are separate implemented mechanisms; opt-in authenticated page backing is separately specified in SECURITY_DETAILS.md; preserve v1 test fixtures and avoid production data until compatibility is stabilized.

## Logical export stream (.atomrows)
Experimental plaintext, versioned stream (`ATOMEX01` 8-byte magic, u64 row count, u32 CRC32C of those 16 bytes). Each record: u64 key, u32 byte length, u32 CRC32C of key+length+payload, payload. Strict ascending keys, exactly declared count, no trailing bytes. Import into a newly created empty DB builds a sorted tree, publishes only after full validation; errors do not commit. Export verifies tree before streaming, CLI creates new files only. A failed import/export can leave an empty logical destination or partial stream file; never delete or overwrite source automatically. No encryption or cryptographic authenticity. Export/import to a fresh DB is a manual non-destructive copy-compaction path, not online vacuum.

0.2.0 keeps the same v1 disk format. Virtual IDs in the transaction-local overlay are never encoded or persisted. Postorder materialization produces lower-ID children and preserves the v1 physical layout. The old file must be reopened after upgrade; backward reading verified with both released binaries. No automatic format migration needed for this checkpoint.

0.3.0 preserves the exact v1 format. CRC32C slicing-by-eight is mathematically identical to existing byte-wise checksum; old v1 file readers remain compatible. Offline copy-compaction produces a new v1 file with only reachable rows in sorted packed leaves; old file and existing target are never modified. No in-place free-page reuse yet.

## Format v2 — relational mode (0.4.0)
V2 uses the same page storage and superblock CRC layout, with version field = 2. The header root is the **catalog B+ tree** and its count is the number of active tables, not row count. Catalog keys are nonzero u64 table IDs; catalog value begins `ATCAT002`, u64 table-root ID, u64 table-row count, u16 name length/name (canonical ASCII), u16 column count, and per-column u16 name length/name, u8 type tag (1 signed integer, 2 unsigned integer, 3 finite real, 4 bool, 5 UTF-8 text, 6 bytes), u8 nullable flag (0/1). Table roots are earlier physical IDs than catalog root; root 0 implies empty table. Each table has a separate B+ tree, keys u64 row IDs, values `ATROW002` then one marker per schema column (0 null, 1 present). Non-null integers/real 8 bytes LE, bool one byte 0/1, text/blob u32 length + bytes. Text UTF-8 checked; row total <=16MiB. The record ID is implicit primary key named `id`, not a duplicate value in row bytes.

Materialize private table roots before updating the catalog descriptor; append catalog pages before publishing the one alternate superblock. Multi-table changes are atomic under existing COW sync assumptions. No table pages or schema become visible before commit. Aborts preserve previous catalog and table roots. Raw `Db::open` and relational `RelDb::open` explicitly reject the other mode. V1 files remain unchanged and supported; old readers reject v2. No automatic raw v1-to-relational v2 conversion; explicit migration/export tools are documented in MIGRATION_GUIDE.md. V2 is experimental and not guaranteed stable yet. The original v2 catalog lookup scanned at most 65,536 active tables; current schema DROP RESTRICT and durable non-reused table identity are described in SQL_DETAILS.md; rows per table use u64 keys, not a packed keyspace. No destructive or automatic v2 compaction implemented.

Android 0.4.0 uses Bionic POSIX `flock` exclusive/nonblocking (`LOCK_EX|LOCK_NB`) and explicit unlock for local private files because Rust 1.90 std `File::try_lock` does not include Android. The Android-specific OS FFI is small, fail-closed and tested for lock conflict/release semantics on Linux; final Android device test pending. Other platforms keep std file lock. No format change to v1.

## Opt-in ATOMENC1 encrypted backing
The unchanged logical v1/v2 format is stored in independently authenticated random-access frames. See SECURITY_DETAILS.md for physical offsets, envelope, credentials, nonce/AAD, migration and threat model. Legacy files remain readable and writable without conversion; protected files require explicit credentials and cannot silently downgrade.

## Indexed relational table descriptors (ATCAT003)
Unindexed ATCAT002 descriptors retain exact previous bytes. Numeric unique indexed tables use an explicitly versioned descriptor with names, column positions, roots and entry counts. Independent persistent index B+ trees are published atomically with data/catalog roots; leaf numeric key encodes signed order or unsigned directly, value exactly 8-byte row ID. See SQL_DETAILS.md for complete layout, compatibility and archive/compaction/recovery semantics.

## Numeric posting-index descriptors (ATCAT004)
Mixed/nonunique index tables use distinct explicit descriptor marker ATCAT004 (ATCAT002 and unique-only ATCAT003 unchanged). Outer numeric B+ values are 16-byte posting root/count; posting B+ keys are full u64 row IDs and payload empty. See SQL_DETAILS.md for exact layout, authentication and compatibility.

## Text equality indexed descriptor ATCAT005
TEXT hash indexes extend existing indexed descriptor with key kind; native v2 and older ATCAT002/003/004 retain exact formats. BLAKE2b-512 truncated routing, inline singleton full row ID and separate persistent collision/duplicate posting B+ trees. Exact row UTF-8 byte verification; no ordered text index. See SQL_DETAILS.md for format and lifecycle.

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

## Dedicated quorum-applied raw native version 3

The opt-in replicated raw engine uses ATOMENC1 envelope mode 3 with the same
authenticated page/header mechanism and native paged COW layout; standard
raw v1 and relational v2 readers reject it. Only the authenticated
`ReplicatedRawDb` wrapper may mutate it. Native record key 0 is reserved for
a 168-byte encrypted `ATDBAPL1` marker: 8-byte magic, 64-byte membership
pin, 16-byte node identity, big-endian u64 applied term, big-endian u64
applied index, and 64-byte exact applied entry digest. The genesis
position is zero. User records use nonzero u64 keys. The marker and all
record mutations share the same native COW commit, and are authenticated
through the encrypted backing. Ordinary v1/v2 database formats remain intact.
See [distributed details](DISTRIBUTED_DETAILS.md#authenticated-raw-batch-membership-and-quorum-only-native-application).

## မြန်မာလို အနှစ်ချုပ်

.atomdb သည် ကိုယ်ပိုင် binary file format ဖြစ်သည်။ v1 raw၊ v2 relational နှင့် quorum-proven raw application အတွက် သီးခြား encrypted v3 ရှိသည်။ Checked 64-bit record/page ID နှင့် offset အသုံးပြု၍ data page ရေးပြီး sync ဖြစ်မှ alternate header publish လုပ်သည်။ Encrypted mode တွင် page/header authentication ပါသည်။ Mode မကိုက်သော API မှ ဖိုင်ကို ပြင်ခွင့်မပေးပါ။

## မြန်မာဘာသာဖြင့် native file format အသေးစိတ်

ATOM DB သည် SQLite သို့မဟုတ် အခြား engine ၏ database file မဟုတ်ပါ။ `.atomdb` ဖိုင်၏ header မှ format version၊ page size၊ root page ID၊ committed generation နှင့် record count တို့ကို စစ်ဆေးပြီး မူရင်း native B+ tree ကို တိုက်ရိုက်ဖတ်သည်။ Page size 4၊ 8၊ 16၊ 32၊ 64 KiB ရွေးနိုင်သည်။ Value သေးလျှင် slotted leaf ထဲသိမ်းပြီး ကြီးလျှင် overflow page အစဉ်လိုက် ချိတ်သိမ်းသည်။ Page ID၊ offset နှင့် row count ကို 64-bit checked arithmetic အသုံးပြုသည်။ Tree node မမှန်ခြင်း၊ pointer လွန်ခြင်း၊ size/CRC မမှန်ခြင်းကို reject လုပ်ခြင်းဖြင့် malformed file ကြောင့် engine မတော်တဆ မှားဖတ်ခြင်း ကာကွယ်သည်။ CRC ကို encryption authentication ဟု မယူဆပါနှင့်။

- **Format v1 (raw):** u64 primary key နှင့် variable value bytes သို့မဟုတ် blob ကို တိုက်ရိုက်သိမ်းနိုင်သည်။ `.atomrows` stream သည် transferable raw record export ဖြစ်၍ encrypted database ဖိုင်နှင့် တူညီခြင်းမဟုတ်ပါ။
- **Format v2 (relational):** Catalog metadata မှ table ID၊ column type၊ constraint/index descriptors နှင့် table root တို့ကို သီးခြားစီ ထိန်းထားသည်။ Primary records နှင့် secondary B+ / hash posting structures တို့ တစ်ခုတည်းသော commit generation အဖြစ် publish ဖြစ်သည်။ Catalog descriptor version အသစ်ကို အဟောင်း engine မသိလျှင် safely reject ဖြစ်ရမည်။ Unsupported engine ဖြင့် write မလုပ်ပါနှင့်။
- **Encrypted backing ATOMENC1:** Logical page များအား external authenticated physical frames အဖြစ် သိမ်းပြီး password/optional key file မှ derived key၊ random nonce နှင့် address/identity AAD ကို သုံးသည်။ File size သည် framing ကြောင့် logical bytes ထက် အနည်းငယ်ပိုနိုင်သည်။
- **ATOMENC2:** Wrapped data key ကို credential rotation/rekey scope တွင် သုံးသည်။ External manager/checkpoint/backup policy ကို SECURITY_DETAILS.md အတိုင်း ထိန်းပါ။
- **Format v3 (quorum-applied raw):** Fixed membership quorum proof အရ raw batch ကို native root သို့ apply လုပ်သည့် marker ပါသော dedicated mode ဖြစ်သည်။ Native raw v1 သို့မဟုတ် relational v2 ဖြင့် ordinary write မလုပ်နိုင်စေရန် mode ခွဲထားသည်။ Replicated log နှင့် native data file သည် သီးခြား encrypted files ဖြစ်သည်။
- **Compatibility:** Versioned format တစ်ခုကို သက်ဆိုင်ရာ SDK/engine ဖြင့်သာ ဖွင့်ပါ။ Migration၊ rekey၊ restore၊ compaction တို့အတွက် new destination file ထုတ်ပြီး exact verification ပြုလုပ်ပါ။ Original ဖိုင်ကို ပြင်မီ backup သိမ်းပါ။

## Dedicated encrypted native dense mode4

Specialized fixed-width contiguous-key snapshots with atomic existing-value overwrites; no arbitrary insertion/deletion. Native header version 4 and authenticated envelope mode 4 distinguish it from ordinary mode1/raw, mode2/relational and mode3/quorum. Older readers and ordinary raw/relational opens reject mode4.

In dense leaf page type 4, after normal page CRC and type/reserved bytes, offset 8 contains u32 count, offset 12 contains u32 width, offset 16 contains u64 base key; packed values begin at offset 24, no per-row slot or redundant key. Key of row i is base+i with checked arithmetic. Width 1..512 bytes, count bounded by page size, canonical zero padding; standard B+ interior pages use full u64 separators. Empty and high-u64 datasets tested, no overflow. Native encrypted backing uses existing authenticated random-access frames and durable alternate root publication. Point lookup uses inner search and direct packed leaf offset; streaming verification checks exact key continuity and width across leaves. Arbitrary insert/update/delete/SQL not offered in this checkpoint. See `src/dense.rs` and `examples/dense_bench.rs`.

မြန်မာလို — Record တစ်ခုချင်းစီ၏ key နှင့် slot metadata ကို မထပ်သိမ်းဘဲ base ID + row offset နဲ့ တွက်နိုင်သဖြင့် အရွယ်အစား 75% ခန့်သက်သာသည့် 8-byte synthetic workload ကို စမ်းခဲ့သည်။ Data value ကိုတော့ အပြည့်အဝ သိမ်းထားသည်။ Width တူညီမှု၊ ID အစဉ်နှင့် overflow ကို စစ်ဆေး၍ native encrypted page ထဲ pack လုပ်သည်။ Ordinary raw/relational SDK ဖြင့် ဖွင့်မရစေရန် mode ခွဲထားသည်။ စမ်းသပ်မှု သီးသန့် scope ကို BENCHMARKS.md တွင် ကြည့်ပါ။

### Opt-in compact raw mode 5 (development)
The file header identifies mode 5; mode 1/2/3/4 readers refuse it. Native kind-5 leaf uses canonical unsigned LEB128 deltas, 16-bit inline lengths (0–512), and the 0xffff overflow marker plus u64 earlier-page ID and u32 bounded length. Logical record keys remain u64. CRC32C and authenticated encrypted backing are unchanged. Leaf updates, insert/delete, overflow, durable COW, rollback and explicit verified new-file copy are supported and tested. This is not a relational/journal/PITR format upgrade; separate mode prevents silent older-reader writes. No in-place upgrade. Optional accelerated CRC reproduces the portable checksum; no crypto algorithm changed.

**မြန်မာ။** Mode 5 တွင် key အကြားကွာဟချက်နှင့် record length ကို ချုံ့၍ metadata လျော့သိမ်းသည်။ Key သည် 64-bit အတိုင်း၊ data သည် မူလ bytes အတိုင်းဖြစ်သည်။ မူလ format မဖျက်ဘဲ အသစ်တစ်ဖိုင်သို့ စစ်ပြီးမှ copy ပြုလုပ်နိုင်သည်။ Mode 1/2/3/4 ကို မပြောင်းဘဲ ဆက်ဖတ်နိုင်သည်။ SQL relational အတွက် အလိုအလျောက် format မပြောင်းပါ။

### Optional compressed raw mode 6 (development)
Mode 6 is explicitly selected and never silently upgrades a mode 1–5 file. Its B+tree uses the mode-5 delta-coded keys/compact raw leaves, with inline values up to 512 bytes optionally stored as an independently decoded lossless tail-run or LZ4 block. A compressed descriptor identifies the codec, stored length and original length; raw storage is retained unless encoding is smaller. Overflow values retain the existing overflow representation. Bounds and canonical key/order checks remain enforced; authentication in encrypted mode continues to bind the mode, page and database identity. Unknown modes/codecs, malformed lengths and decompression failures return errors. The native raw storage mode is not a SQL table format.

မြန်မာ။ Mode 6 ကို ရွေးချယ်ဖန်တီးမှသာ အသုံးပြုသည်။ 512 byte အထိရှိသော record တန်ဖိုးကို lossless compression ဖြင့် ချုံ့နိုင်ပြီး မချုံ့နိုင်လျှင် မူရင်း byte များကို သိမ်းသည်။ မူလ mode 1–5 ဖိုင်များကို အလိုအလျောက်မပြောင်းပါ။ Encrypted mode တွင် page authentication၊ format version နှင့် database identity တို့ကို မပြောင်းလဲဘဲ ဆက်စစ်သည်။ SQL table များအတွက် သီးသန့် format မဟုတ်ပါ။

### Numeric nonunique posting singleton payload

Numeric posting indexes now recognize the existing 16-byte little-endian root/count descriptor and an 8-byte little-endian full unsigned row ID for a singleton bucket. The index metadata distinguishes nonunique numeric postings from unique indexes. A singleton needs no independent posting-tree page. Inserts adding a second ID promote it to a sorted tree; deletion reducing a tree to one ID may inline it. Compaction reads legacy singleton trees and validates exact logical IDs when converting; existing files are not silently rewritten. Older readers lacking the 8-byte nonunique posting encoding reject that descriptor; do not open new-format databases with older binaries. Authenticated page/row-key/count and corruption checks remain necessary.

မြန်မာ။ Numeric nonunique index တစ်ခု၏ key တန်ဖိုးတွင် row ID တစ်ခုတည်းရှိလျှင် ထို ID ကို 8-byte payload အဖြစ် တိုက်ရိုက်ထား၍ posting tree တစ်ခုလုံးအတွက် page မလိုတော့ပါ။ ID ထပ်ဝင်လျှင် tree အဖြစ် ပြောင်း၍ ပြန်တစ်ခုတည်းဖြစ်လျှင် inline ပြန်လုပ်နိုင်သည်။ မူလ 16-byte descriptor ဖိုင်များကို reader အသစ်က ဖတ်နိုင်သည်။ Reader အဟောင်းတွင် format အသစ် မထောက်ပံ့ပါ။ Compaction ကို ဖိုင်အသစ်ဖြင့် exact IDs စစ်၍ ပြောင်းသည်။

### Relational medium inline values

Legacy relational mode 2 leaf descriptors already support bounded inline values larger than 512 bytes. The new allocation policy uses up to half of the available leaf payload budget (minus one slot) instead of sending every row above 512 bytes to its own overflow page. Larger values still use the existing checked overflow chain. No new leaf encoding is required; legacy relational leaf decoding accepts these lengths. Packed/compressed raw, dense and replicated raw formats retain their existing rules. New singleton posting descriptors still require an updated reader, independently of this inline allocation change.

မြန်မာ။ Relational mode 2 တွင် 512-byte ကျော်၍ အလယ်အလတ်အရွယ်ရှိသော row များကို page တစ်ခုလုံး သီးသန့် overflow မသိမ်းတော့ဘဲ leaf page အတွင်း အန္တရာယ်ကင်းစွာ ထည့်နိုင်သည့် အရွယ်အထိ သိမ်းသည်။ တကယ်ကြီးသော value ကိုသာ overflow chain ဆက်သုံးသည်။ မူလ leaf format ပြောင်းရန်မလို၊ packed/raw mode များ မပြောင်းပါ။

### Small numeric posting payloads

A nonunique numeric index additionally accepts a bounded inline posting payload for 2–8 row IDs: one count byte followed by exactly count little-endian unsigned 64-bit IDs in strictly increasing order. Its encoded length (17–65 bytes) differs from the prior 8-byte singleton and 16-byte root/count descriptors. Count, payload length, strict ordering, row membership, key equality and total cardinality are validated. Larger groups use the existing tree. Promotion/demotion, including the full u64 ID range, and legacy tree-to-inline compaction preserve logical order. Older readers reject the new payload; the new reader accepts both earlier formats. Never downgrade a file that has newly encoded small postings.

မြန်မာ။ Numeric posting index တန်ဖိုးတစ်ခုနှင့် ချိတ်ထားသော row ID 2 မှ 8 ခုအထိကို count byte နှင့် အစဉ်လိုက် 64-bit IDs အဖြစ် တိုက်ရိုက်သိမ်းနိုင်သည်။ ပိုများလျှင် မူလ tree ကိုသုံးပြီး လျော့လာလျှင် inline ပြန်လုပ်နိုင်သည်။ ID အစဉ်၊ ထပ်နေမှု၊ count နှင့် row key ကို စစ်သည်။ Reader အသစ်က singleton နှင့် root/count အဟောင်းများကို ဖတ်နိုင်သော်လည်း reader အဟောင်းဖြင့် small-posting ဖိုင်အသစ် မဖွင့်သင့်ပါ။

### Packed relational rows (ATROW003)

The legacy ATROW002 row format remains readable. ATROW003 uses a bounded NULL bitmap, canonical unsigned varints and ZigZag signed varints, variable-length text/blob/JSON lengths and lossless real encodings (zero sign, exactly round-trippable integer or hundredths, otherwise raw IEEE-754 bits). Exact IEEE-754 bit equality is required before a shorter real representation is selected. UUID/Decimal retained fixed canonical bytes; temporal values use validated ranges and signed/unsigned varints. The existing logical row size limit is validated before encoding. A shorter packed row is chosen only if smaller than the legacy encoding. Projection validates the complete row encoding, including unselected field bounds and types, and still enforces CHECK constraints. Compaction repacks into a new verified file without changing the source. Logical canonical legacy serialization is compared for every row so negative-zero, text/JSON bytes and all other scalar values remain exact. Old readers lacking ATROW003 reject the new row representation; do not downgrade a file with packed rows.

မြန်မာ။ ATROW003 သည် NULL bitmap နှင့် variable-length integer encoding သုံးပြီး မူလ ATROW002 ဖိုင်များကို reader အသစ်က ဖတ်နိုင်သည်။ REAL တန်ဖိုးကို အတိုကောက်သိမ်းမှသာ မူရင်း IEEE-754 bits ပြန်ရနိုင်ကြောင်း စစ်ပြီး အခြားတန်ဖိုးကို raw bits ဖြင့် သိမ်းသည်။ Field မရွေးထားသော်လည်း row encoding တစ်ခုလုံး၏ မမှန်သော bounds/type များကို စစ်သည်။ Compaction ပြုလုပ်ရာ၌ source ကို မပြောင်းဘဲ ဖိုင်အသစ်ထုတ်ကာ row အသီးသီး၏ logical value တိကျကြောင်း စစ်သည်။ Reader အဟောင်းကို downgrade မလုပ်သင့်ပါ။

### Bounded inline hash index posting payloads

Text, composite (including UUID, Decimal and JSON where supported) and full-text hash index buckets retain tag 0 + 8-byte row ID for a single row, and tag 1 + the legacy 16-byte tree descriptor for larger postings. Tag 2 + one-byte count + exactly count little-endian unsigned 64-bit IDs encodes two to eight strictly increasing row IDs directly. Count/length/order/cardinality are checked before use; exact typed tuple or token membership is still verified against the row, and unique indexes never infer equality from a hash alone. Promotion/demotion preserves full u64 IDs. Verified compaction reads legacy small posting trees, compares every logical ID, and writes the shorter descriptor only into a new file. Old readers containing only tags 0 and 1 reject tag 2; do not downgrade a newly written database.

မြန်မာ။ Text၊ composite နှင့် full-text hash index များ၏ bucket တစ်ခုတွင် row ID 2–8 ခုပါလျှင် tag 2၊ count byte နှင့် အစဉ်လိုက် 64-bit ID များကို တိုက်ရိုက် သိမ်းသည်။ ID တစ်ခုအတွက် tag 0၊ ကြီးသော posting tree အတွက် tag 1 format အဟောင်းကို ဆက်ဖတ်နိုင်သည်။ Count၊ length၊ ID အစဉ်နှင့် row တွင် အမှန်တကယ် တူညီသော key/token ရှိမရှိ စစ်ထားသည်။ Hash တူခြင်းကို unique key တူသည်ဟု မသတ်မှတ်ပါ။ Compact file အသစ်ကိုသာ ဖန်တီးပြီး ID တစ်ခုချင်းစစ်သည်။ Tag 2 မထောက်ပံ့သော reader အဟောင်းကို ပြန်မသုံးရပါ။

### Delta hash postings

For text, composite and full-text hash indexes, tag 3 + one-byte count (9–128) + canonical unsigned varints representing the first full u64 ID and strictly positive differences between subsequent IDs. The delta body is bounded to 256 bytes. Decoders reject invalid count, truncation/trailing bytes, noncanonical varints, zero differences and checked-add overflow. If the count or byte cap cannot be met, the existing tag 1 posting tree is used. Tags 0, 1 and 2 remain readable; tag 2 still uses fixed little-endian IDs for 2–8 entries. The representation is independent of table schema and data values. Hash equality is never evidence of exact text, tuple or token equality. New readers compact old trees to this form only when eligible; old readers cannot interpret tag 3 and must not open files containing new tags.

မြန်မာ။ Text/composite/full-text hash index တစ်ခု၏ row ID 9 မှ 128 ခုအတွက် tag 3 ဖြင့် ပထမဆုံး u64 ID နှင့် နောက် ID များအကြား positive difference များကို canonical varint အဖြစ် သိမ်းသည်။ 256 bytes ကန့်သတ်ထားပြီး မဆံ့သည့် ID အုပ်စုကို မူလ tree ဖြင့် ဆက်သိမ်းသည်။ Count/length/truncation၊ zero delta နှင့် overflow များကို reject လုပ်ပြီး hash တူသည်ဆိုရုံဖြင့် တန်ဖိုးတူသည်ဟု မသတ်မှတ်ပါ။ Tags 0၊1၊2 ကို reader အသစ်က ဖတ်နိုင်သော်လည်း tag 3 မထောက်ပံ့သော reader အဟောင်းဖြင့် ဖိုင်အသစ် မဖွင့်ရပါ။

### Experimental exclusive relational reuse (no new on-disk format)

Both authenticated/validated generations are traversed through the physical page graph and semantic catalog/index/posting roots. Only pages unreachable by either header are eligible. The bounded pool is refreshed at transaction boundaries and never promotes retired relational pages incrementally (savepoints may retain roots). Each eligible page ID is removed on allocation. The allocator preserves the physical parent-greater-than-child rule and explicit semantic-root fences: ordinary data/unique/covering/posting-child trees, catalog descriptor roots, and numeric/hash posting parent descriptors are identified by typed mutation contexts, defaulting to append-only when a context is unknown. A new semantic root retains the older root's upper bound for unchanged inherited leaves. Reused encrypted frames receive fresh AEAD nonces. Write/rollback/crash tests verify current and prior-generation exact data, with process abort before and after header publication. This is opt-in, memory-only, ordinary exclusive local relational mode. Shared snapshots, journal/PITR, managed and rotatable handles are excluded. It is not secure erase, guaranteed zero growth, file truncation, or proof against all power-loss models.

မြန်မာ။ Header နှစ်ခုမှ မရောက်နိုင်သော page ကိုသာ ရွေး၍ transaction အစတွင် bounded pool ပြန်စစ်သည်။ Relational savepoint သက်တမ်းကို မထိခိုက်စေရန် raw mode ပုံစံ incremental retired-page promotion မသုံးပါ။ Table row၊ catalog descriptor၊ index posting parent/child စသည့် နေရာအမျိုးအစား သေချာသတ်မှတ်ပြီးမှ page ကို ပြန်သုံးနိုင်သည်။ Parent ID သည် child ID နှင့် descriptor အတွင်း root ID များထက် ကြီးရမည်။ အဟောင်း root ၏ fence ကိုလည်း ထိန်းသည်။ Fresh encryption nonce ကို သုံးထားသည်။ Crash မတိုင်မီ/ပြီးနောက် data မဆုံးရှုံးကြောင်း စမ်းသပ်သော်လည်း ဤ feature သည် exclusive local အတွက် opt-in ဖြစ်ပြီး shared/JOURNAL/PITR/managed/rotatable များ မပါဝင်ပါ။

### ATOMENC3 mandatory owner-only envelope (local opt-in)
Two 2,048-byte credential slots precede the same authenticated data-frame
format. Slot: bytes 0..8 ATOMENC3; 8 slot index; 9..16 zero; 16..1280
ATPQDEK1 owner envelope; 1280..1304 random XChaCha nonce; 1304..2032 zero
padding; 2032..2048 authentication tag over all preceding slot bytes.
Slot generations must match or differ by exactly one; both authenticated
slot seals are checked, newest recipient required. Ordinary password open
and credential rotation refuse ATOMENC3. An independent trusted exact
112-byte ATANCH01 ciphertext anchor is mandatory; it hashes the committed
physical prefix (linear disk I/O, not O(1) incremental authentication).
See SECURITY.md for anchor retention, rewrap vs fresh DEK, and crash limits.
