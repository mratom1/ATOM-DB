# Experimental .atomdb format v1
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
