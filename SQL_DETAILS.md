# SQL, data types, indexes and schema details

Consolidated from the original engineering documents. Detailed evidence, commands and historic scope remain below; current release status is in [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md) and [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md).

## Contents

- [Auto Id](#doc-auto-id)
- [Composite Hash Index](#doc-composite-hash-index)
- [Constraints](#doc-constraints)
- [Covering Numeric Index](#doc-covering-numeric-index)
- [Decimal Type](#doc-decimal-type)
- [Foreign Keys](#doc-foreign-keys)
- [Fulltext Index](#doc-fulltext-index)
- [Hash Index Bulk Build](#doc-hash-index-bulk-build)
- [Json Type](#doc-json-type)
- [Nonunique Numeric Index](#doc-nonunique-numeric-index)
- [Partial Numeric Index](#doc-partial-numeric-index)
- [Remote Atomic Batch](#doc-remote-atomic-batch)
- [Savepoints](#doc-savepoints)
- [Schema Add Column](#doc-schema-add-column)
- [Schema Drop](#doc-schema-drop)
- [Schema Rename](#doc-schema-rename)
- [Sql Analytics](#doc-sql-analytics)
- [Sql External Sort](#doc-sql-external-sort)
- [Sql Join](#doc-sql-join)
- [Temporal Type](#doc-temporal-type)
- [Text Equality Index](#doc-text-equality-index)
- [Unique Numeric Index](#doc-unique-numeric-index)
- [Uuid Type](#doc-uuid-type)


---

<a id="doc-auto-id"></a>
## Auto Id

### Opt-in durable automatic primary IDs (development)

```sql
CREATE TABLE messages(id UNSIGNED PRIMARY KEY AUTOINCREMENT, body TEXT NOT NULL);
INSERT INTO messages(body) VALUES('First'),('Second');
INSERT INTO messages VALUES(DEFAULT,'Third');
```

New tables opt in through `AUTOINCREMENT` (also `AUTO_INCREMENT`) after the
mandatory primary ID declaration. Older and ordinary tables require explicit
IDs; their storage metadata remains unchanged. Generated IDs begin at 1, use
u64 checked addition, and exceed every committed previously assigned ID in that
table. Explicit inserts of unoccupied IDs are permitted and increase the
high-water mark if higher; explicit IDs are not claimed to be permanently
reserved. Generated IDs are not reused after deletion or compaction. Failed
transactions don't commit allocations; an ID from a rolled-back transaction
can be assigned again. Explicit NULL for the ID is rejected; use DEFAULT or
omit it in a column list on an auto table. u64::MAX exhausts automatic
allocation without overflow. No SQL RETURNING / sequence reset presently.

Catalog wrapper ATCAT013 contains u32 LE byte length, existing complete table
descriptor (including indexes, constraints, foreign keys, retired names), then
u64 LE high-water. Non-auto tables use older descriptor unchanged. No recursive
wrapper. A malformed lower-than-row-count watermark fails validation; lookup
checks the bounded B+ range above the watermark to prevent generation with
inconsistent metadata. Row decode/full integrity also rejects an existing row
above the watermark. Copy, encryption, backup/restore, compaction, snapshots,
rename and schema changes retain committed sequence in that snapshot.
Older engines fail closed on the unfamiliar catalog descriptor.

Rust API:
- `create_table_with_options(..., true)` opts in.
- `RelTx::insert_auto(table, Vec<Option<Value>>)` returns the in-transaction ID
  (commit is still required); values omit/default through existing semantics.
- `RelTx::bulk_insert_auto_sorted(table, iterator of Result<Vec<Value>>)` is a
  dense, bounded streaming batch into an empty, nonindexed row tree, using the
  prior high-water even after all rows deleted. Standard constraints/FK apply;
  the transaction fails atomically on any invalid value or exhausted ID.
- Explicit `insert`, `insert_many`, `bulk_insert_sorted` on auto tables retain
  maximum assigned ID, including native non-SQL callers. Indexed tables use
  ordinary insert-many path, not an unsupported bulk-indexed tree build.

C, Dart, Java and remote clients use the same supported SQL features; do not
assume a returned ID event on INSERT. The existing event reports affected rows.


---

<a id="doc-composite-hash-index"></a>
## Composite Hash Index

### Persistent composite hash equality indexes (ATOM DB 0.4.0)

New catalog descriptor ATCAT006 only for tables containing composite indexes. Raw v1, relational v2 and old ATCAT002–005 tables remain readable and unchanged when no composite index exists; older readers reject unknown ATCAT006 metadata when checked or accessed, and must not be used to write composite-bearing databases even if initial file open succeeds. The product version remains unreleased 0.4.0. Each descriptor records ordered 2–8 distinct existing column positions; implicit primary id is not a composite component in this checkpoint. Other single-column indexes may coexist with the same leading component. Exact ordered component lists may not be duplicated. All existing scalar data types supported: signed/unsigned, finite real (signed zero canonicalized), Boolean, UTF-8 TEXT and binary BLOB. NULL in any component excludes the row from the index; SQL equality with NULL is not true. Composite UNIQUE therefore permits multiple rows containing NULL. No locale collation or Unicode normalization.

```sql
CREATE INDEX ix_word_n ON dictionary(word,n);
CREATE UNIQUE INDEX ix_pair ON dictionary(language,word);
SELECT id FROM dictionary WHERE n = ? AND word = ?;
EXPLAIN SELECT id FROM dictionary WHERE n=7 AND word='မြန်မာ';
REINDEX ix_word_n;
DROP INDEX ix_word_n;
```

Independent persistent B+ routing tree uses standard BLAKE2b with domain-separated length-delimited typed tuple encoding and a 64-bit physical routing key; identical strings concatenated differently do not produce ambiguous tuple encoding. Hash is for lookup, not encryption or uniqueness proof. Singleton bucket stores full u64 row ID; duplicates or collisions use separate persistent B+ posting roots, no giant posting list. Actual stored row tuple is verified exactly for every match; UNIQUE checks exact typed component equality even under forced routing collision. If an update changes tuple but not route hash, uniqueness is checked and row membership remains correct. Catalog distinct_values counts physical hash buckets, not exact distinct tuples under collision. No ordered composite ranges, left-prefix index usage, covering or partial index in this checkpoint.

WHERE supports a flat conjunction of up to 16 existing scalar predicates in ordinary embedded SELECT/COUNT/analytics/sort. Planner requires equality on every indexed component, chooses longest complete composite descriptor, preserves residual predicate validation and evaluation, or falls back to actual single-column index/scan. Predicates can appear in any order; component order is persistent. No OR, arbitrary expression or compound UPDATE/DELETE filter support. New AND AST deliberately denied in remote TLS SELECT/EXPLAIN until explicitly authorized. The native Rust RelDb/RelTx scan_composite_eq API takes an index name and typed ordered tuple, rejects wrong arity/type or key byte budget and streams matches.

All row/catalog/index mutations publish in the same COW commit. Create/drop/rebuild, exact integrity checker, existing encrypted full backups/restore, verified offline compaction and selected-generation recovery retain descriptor and postings; source never overwritten by those operations. No independent production safety audit. Build overhead remains an engineering concern: randomized hash keys can cause substantial COW amplification, measured in exact benchmark. No general optimizer, ordered text composite, full-text/vector, distributed index, SQL full compliance or new platform runtime claim.


---

<a id="doc-constraints"></a>
## Constraints

### Persisted typed DEFAULT and CHECK constraints

ATOM DB 0.4.0 adds bounded schema constraints enforced in the embedded relational engine. Existing table data and primary IDs are unchanged.

```sql
CREATE TABLE inventory (
  id UNSIGNED PRIMARY KEY,
  quantity INTEGER NOT NULL DEFAULT 0 CHECK(quantity>=0),
  title TEXT DEFAULT 'မြန်မာ',
  active BOOLEAN NOT NULL DEFAULT true CHECK(active=true)
);
INSERT INTO inventory (id,title) VALUES (1,'Notebook');
INSERT INTO inventory VALUES (2,DEFAULT,DEFAULT,DEFAULT);
INSERT INTO inventory (quantity,id) VALUES (5,3);
```

A named INSERT column list must contain an explicit primary ID; duplicate/unknown column names, incorrect row lengths and default primary IDs are rejected. Omitted or explicit DEFAULT values obtain the typed constant; otherwise nullable columns get NULL, missing required columns fail. Explicit NULL is never silently replaced by DEFAULT. Dense original INSERT syntax remains unchanged. Bound parameters work for values, never substitute SQL identifiers. The same mapping is supported by Rust `TableInfo::materialize_values` (None = omission/default, Some(Value::Null) = explicit NULL) and `RelTx::insert_with_defaults`. Existing dense Rust Row APIs still require complete typed values, and all write paths enforce CHECK and NOT NULL.

Supported CHECK expressions are inline per-column comparisons of that column to a typed non-NULL literal: equality on all existing scalar types, < <= > >= on INTEGER, UNSIGNED and finite REAL. Multiple inline CHECK constraints may be present and all must pass. SQL CHECK UNKNOWN from NULL passes; NOT NULL remains a separate constraint. No arbitrary expressions, multi-column comparisons, function calls, OR/AND inside CHECK, foreign keys, cascades, auto IDs, generated columns, ALTER/DROP TABLE or UPDATE SET DEFAULT yet. Unsupported syntax raises an error. Literal defaults are not functions or computed values. A default violating an applicable CHECK is rejected when inserted; schema creation validates type/nullability independently.

Metadata ATCAT010 wraps the canonical existing ATCAT002–009 descriptor with a u32 length followed by typed defaults and CHECK descriptors. Default entries sorted by column, CHECK entries sorted by column/operator/canonical scalar bytes; nested wrappers, unknown operators, duplicate exact descriptors, noncanonical values, malformed lengths, empty wrappers, nonfinite numbers and trailing bytes are rejected. Constants use existing typed row encoding; scalar encoded length ≤4 KiB, max 256 defaults and 256 checks, aggregate ≤256 KiB. Prior readers reject ATCAT010; do not use old writers for constrained files. Unconstrained catalog encoding is unchanged. Compaction and explicit recovery preserve descriptors; encrypted full backup/restore preserves committed catalog bytes. Integrity validation streams table descriptors instead of collecting all of them. Global catalog uniqueness tracking remains bounded by existing table/index-count limits.

CHECK and typed constraints are enforced for direct single, sparse, batch, sorted bulk, indexed insert/update, prepared SQL, C ABI and authorized remote DML. Invalid mutations poison/rollback their transaction; prior committed generation and rows remain unchanged, though append-only COW may leave uncommitted physical tails. Reads, snapshots and integrity decode stored rows and fail closed on invalid CHECK values. Covering-index-only reads do not decode unrelated base rows; full integrity check validates source row constraints and index consistency. Remote DDL remains denied; authorized writer may use same-table column-list INSERT/DEFAULT, with parsed AST and table-ID ACL unchanged. No credentials or data sent outside local test fixtures.


---

<a id="doc-covering-numeric-index"></a>
## Covering Numeric Index

### Numeric UNIQUE covering index (ATOM DB 0.4.0)

Actual index-only embedded projection for a single numeric INTEGER/UNSIGNED UNIQUE key. INCLUDE 1–8 existing non-key columns of all current scalar types, canonical ordered unique positions. ATCAT008 descriptor only for tables with at least one covering index; old ATCAT002–007 remain readable if no new descriptor, old binaries cannot be used as writers for ATCAT008. Product version remains unreleased 0.4.0.

```sql
CREATE UNIQUE INDEX ix_cover ON dictionary(number) INCLUDE(word,meaning);
SELECT id, number, word, meaning FROM dictionary WHERE number=?;
EXPLAIN SELECT word FROM dictionary WHERE number=1;
```

The persistent B+ numeric key leaf stores full u64 row ID plus strict typed encoded INCLUDE values. Bounded payload 64 KiB; explicit rejection before publication if value too large, including DML when key is non-null. NULL key remains unindexed. Explicit lookup projection bounded 1 MiB including duplicate columns. UPDATE of included columns even when key unchanged rewrites index payload atomically; key update/delete/insert maintain uniqueness, same COW catalog/table/index commit, failed write rolls back. Existing full numeric unique index on same column may coexist; exact included definition duplicate rejected. Full integrity check decodes payload and compares every reachable covering index entry byte-for-byte to exact source row values. Encrypted backup/restore, non-destructive compaction and selected-generation recovery preserve included metadata and data. Ordinary single-index legacy lookup APIs never interpret covering payload as plain ID.

Planner selects only for ordinary equality on one numeric covering key, when every projected field is implicit primary id, the indexed key, or included field; one key yields at most one row. The actual execution reads only the persistent index tree and catalog/schema, not the table-row tree. Column types and payload are checked; projected values from exact equality key and included data. Uncovered projection, compound filter, range, join/aggregate/sort, no proof, or unsupported form uses prior regular index/table scan. EXPLAIN labels COVERING UNIQUE B+ INDEX-ONLY EQUALITY LOOKUP. This deliberately trusts stored index data at read time (index-only behavior): plaintext CRC is not cryptographic authentication, and semantic corruption with valid CRC requires full integrity check. Encrypted AEAD and existing externally trusted rollback anchor protect within documented threat model. No hidden cross-table lookups.

Existing authorized relational TLS ordinary equality may use covering plan after actual table-ID ACL; remote DDL/new compound/analytics AST remains denied. No nonunique covering, covering partial combination, text/composite covering, ordered range covering, generalized cost optimizer, schema alteration migration (beyond preserved old catalog reader/explicit drop), production claim or new platform runtime guarantees.


---

<a id="doc-decimal-type"></a>
## Decimal Type

### Exact DECIMAL type and aggregates (development)

DECIMAL is a distinct exact base-10 type: canonical signed i128 coefficient little-endian followed by one u8 scale, 17 bytes, with at most 38 coefficient digits and scale 0..38. Trailing fractional zeros are normalized, all zero values are canonical coefficient 0/scale 0, and negative zero is not distinct. Wire/storage decoders reject noncanonical data, invalid scale and precision. Strict plain decimal literal (optional sign, digits and optional point with digits both sides), no exponent, NaN, infinity or implicit binary floating-point conversion. SQL numeric or quoted decimal literals are parsed directly from original digits, never f64; bound typed Decimal only. Generic DECIMAL supports variable exact scale; DECIMAL(p,s) and explicit rounding modes are not implemented in this checkpoint.

UUID and existing scalar tags remain unchanged; catalog DECIMAL type tag 8, existing nullable row marker with fixed17 payload. Older database engines reject unknown type descriptors. Rust `Decimal::parse/new/from_bytes/as_bytes` and `Value::Decimal` enforce canonical construction; plain display is exact. Comparisons align magnitude by decimal exponent/digit counts using bounded checked representations, not floating point. EQ/NULL, exact range predicates (full scan unless another usable index), sparse DEFAULT, CHECK equality/ranges, append column, full CRUD, sorting/DISTINCT/GROUP/MIN/MAX supported. Unique/nonunique DECIMAL hash indexes use typed canonical tuple bytes and verify exact values, including equivalent-scale uniqueness and collisions. Ordered decimal range index remains pending.

#### Exact SUM and AVG
Bounded 11 base-10^9 limbs (99 digits) accumulate exact signed magnitudes, aligning scale without rounding and handling cancellation. Inputs at most 38 coefficient digits and scale 38 imply at most 76 aligned digits; u64 row count adds at most 20, fitting the bounded accumulator. Per-aggregate heap state is explicitly charged to query memory quota. SUM returns exact 38-digit/scale38 decimal or explicit overflow error, never a silent rounded float. AVG divides exact accumulated magnitude by u64 count, expands decimal digits while remainder nonzero and representable, and fails explicitly if nonterminating or outside 38-digit precision/scale. NULL rows are ignored and empty aggregate yields NULL; COUNT remains unsigned. This is not unrestricted arbitrary-precision decimal arithmetic and no general SQL arithmetic expressions/rounding policy claimed.

#### Typed ABI capabilities
Existing base `atomdb_sql` (tags 0..6) and UUID `atomdb_sql_v2` (tags 0..7) never emit unsupported typed results; they reject unknown bindings and abort provisional result transactions. The new additive `atomdb_sql_with_types` negotiates bitmask: bit N accepts tag N, base bits mandatory, unsupported bits rejected. Current supported mask 0x1ff includes DECIMAL tag8; 17 canonical bytes in bytes/len. No layout or ABI version change. New Dart `AtomDecimal(BigInt,scale)` and Java `Value.decimal(BigDecimal)` sources use capability-negotiated entrypoint, copy/validate exact payload, and marshal distinct from BLOB/REAL. TLS wire tag8 fixed17, CLI `decimal:<plain>` binding; old clients reject unknown tag. Remote DDL still denied. See [actual verification](TEST_REPORT_ENGINE.md#doc-decimal-type-test-report) for tested platforms.


---

<a id="doc-foreign-keys"></a>
## Foreign Keys

### Immediate foreign key constraints (development checkpoint)

An unsigned, non-ID child column may reference the existing parent table's immutable unsigned primary ID. NULL is permitted only for nullable columns and bypasses the reference lookup. A default is materialized first and then validated. The engine checks direct Rust, dense/sparse SQL, prepared, native and authorized remote writes; the same transaction sees parent rows it already inserted. Parent deletion is restricted until every dependent row is removed or updated. A failing mutation poisons the transaction; no partially committed changes are published.

```sql
CREATE TABLE parent(id UNSIGNED PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE child(id UNSIGNED PRIMARY KEY, parent_id UNSIGNED REFERENCES parent(id) ON DELETE RESTRICT ON UPDATE RESTRICT);
INSERT INTO parent VALUES(1,'example');
INSERT INTO child VALUES(1,1);
```

The child table must reference an existing, different table; one foreign key per child column, no composite, self-references, cascades, deferred checks or ALTER/DROP TABLE. A full numeric single-column nonpartial/noncovering index can accelerate reverse checks; otherwise the engine walks child rows boundedly without materializing a full result. Index corruption is detected by integrity checking, not silently repaired.

#### Catalog compatibility
ATCAT011 wraps the existing canonical catalog descriptor: eight-byte magic, u32 little-endian inner length, inner bytes, u16 forward count, then pairs (u16 child column, u64 parent table ID), then u32 reverse count and sorted u64 referencing table IDs. Both sides are marked, including parents with no forward edges, so legacy code cannot directly mutate an FK participant that appears earlier in the catalog. Nonparticipating table descriptors retain prior encodings. Child creation updates both edges atomically. Integrity checks validate bidirectional metadata and every referencing row. Existing pre-FK database files remain readable by the new engine; older engines cannot open affected descriptors and must not be used to modify FK databases. Backups, explicit recovery and compaction preserve metadata.

#### Server authorization
In addition to normal write permission, insertion/update require read access to referenced parent tables, and deletion requires read access to referencing child tables. Dependencies are checked before execution; forbidden dependencies produce a generic denial independent of target-row existence. No remote DDL support is implied. See the actual regression/compatibility/benchmark report.

The numeric nonunique index builder now sorts bounded fixed-size numeric-key/row-ID pairs in the existing authenticated external sorter, then appends each posting tree and top-level tree once with bounded packed builders. The numeric on-disk descriptor is unchanged. Per bulk/verification operation, an immutable parent snapshot can memoize at most 4096 successful (child column, parent ID) pairs; no cache survives the operation, and misses always perform actual existence checks. These changes eliminate repeated COW build updates and repeated reference lookups for hot keys without weakening integrity. See [actual benchmark](TEST_REPORT_ENGINE.md#doc-foreign-keys-test-report).


---

<a id="doc-fulltext-index"></a>
## Fulltext Index

### Persistent full-text exact token index

ATOM DB 0.4.0 implements a bounded, transactional, inverted token index for a single nullable TEXT column.

```sql
CREATE TABLE documents(id UNSIGNED PRIMARY KEY, body TEXT);
INSERT INTO documents VALUES (1,'မြန်မာ စကားလုံး၊ Hello hello'),(2,'မြန်မာစာ');
CREATE FULLTEXT INDEX ix_words ON documents(body);
SELECT id FROM documents WHERE body MATCH 'မြန်မာ';
EXPLAIN SELECT id FROM documents WHERE body MATCH 'မြန်မာ';
```

This returns only row 1. MATCH searches exactly one normalized token, not a substring. Prepared MATCH accepts a bound TEXT scalar. An unindexed MATCH performs an equivalent table scan. A separate ordinary exact-text index on the same column is supported and selected independently for equality. Flat conjunctions use the supported planner and residual predicates; aggregation and external sort operate on the matching rows.

Tokenization splits at whitespace, ASCII punctuation, and the enumerated common Unicode punctuation in src/fulltext.rs (including Myanmar punctuation U+104A and U+104B). Rust Unicode lowercase conversion is applied to each character. Combining marks, Myanmar text and UTF-8 are preserved. No NFC normalization, full Unicode casefold, linguistic segmentation, stemming, fuzzy search, prefix/substring search, ranking or phrase-search guarantee. Continuous Myanmar prose without delimiters can remain one token. NULL contributes no tokens. A repeated token contributes one membership per row.

Bounds: source text at most 1 MiB, distinct tokens per row at most 1024, normalized token at most 256 UTF-8 bytes, query input at most 1024 bytes and exactly one token occurrence. Invalid indexed rows reject the transaction and never publish partial results. Unindexed MATCH reports the same tokenization limit error on evaluated rows. Limits are explicit rather than silent truncation.

Each normalized token routes through domain-separated BLAKE2b-512 truncated to a u64 key; the routing key is not the token identity. The persisted B+ root maps keys to singleton row IDs or independently bounded u64 posting B+ trees. Multiple tokens of one row with the same routing hash create one route membership; every candidate row is checked against its actual normalized token set. Equality is collision-safe. Metadata counts are route memberships and distinct hash buckets, not unique linguistic token counts. Sorted hash builds reuse authenticated encrypted temporary runs and bounded 1024-element chunks. No plaintext spill. Mutation changes route memberships atomically with the row, including same-route token changes; REINDEX and integrity validation recompute mappings.

Catalog descriptor ATCAT009 adds full-text key kind 3, no partial predicate, uniqueness, included payload or more than one column. Existing catalogs remain readable; pre-ATCAT009 readers reject the new descriptor and must not be used to write it. Explicit DROP removes the descriptor and index, not table rows. Encrypted compaction/backup/restore and explicit selected-generation recovery preserve full-text indexes through existing verified mechanisms.

Remote MATCH and CREATE FULLTEXT INDEX are deliberately denied at the secure server boundary; use embedded SQL or the native Rust API `RelDb::scan_fulltext_match` with a streaming callback. An early-stopped cursor does not prove all index mappings; full integrity check remains necessary. Raw files may use ordinary CRC integrity; for hostile storage use the authenticated encrypted format and independently trusted rollback anchor.


---

<a id="doc-hash-index-bulk-build"></a>
## Hash Index Bulk Build

### Bounded globally sorted hash-index bulk build (0.4.0)

Measured 1M composite/text hash-index construction previously generated large copy-on-write amplification from globally random hash insertion (composite 84.77MB pre-index to 2.868GB immediately after index build). This checkpoint replaces the per-1024-row random hash ordering with an actual globally sorted pair stream, preserving table/index formats and exact equality.

The builder scans a stable source table snapshot in bounded batches, computes existing canonical routing hash and full u64 ID, and feeds only fixed-size numeric pairs (not original text/blob tuples) to the existing verified authenticated external sorter. Sort comparator is unsigned hash then unsigned row ID. At most 4MiB conservative run accounting, 8-way merges, 4GiB accounted active temporary bytes, and bounded run count. Spill records use fresh ephemeral zeroized key, XChaCha20-Poly1305 authenticated run framing, owner-only Unix temp directory/files, no plaintext spill, cleanup on normal return/error. Source scanning completes before index pages are appended.

Sorted hash groups are streamed in at most 1024 IDs per chunk into the existing singleton/posting B+ builder. Long duplicate/collision groups are handled across chunks without unbounded lists; IDs strictly increasing and full u64. Singleton insertion stays at the sorted tree frontier, while exact collision-safe UNIQUE comparison and nested posting mutations remain unchanged. A lookup never trusts a hash hit alone. No change to ATCAT005/006 persisted semantics, query plan, equality, data format or product version. Existing text and composite hash create/rebuild both benefit.

Failed build leaves committed COW generation, reachable rows/index metadata and committed physical prefix unchanged; the existing append-only engine may retain unpublished physical tail pages from work done before an error, not a whole-file byte-equality guarantee for arbitrary I/O failure. Sort and model errors before publication roll back the transaction; no plaintext staging. A temporary disk/row/run budget error is explicit. This is not an unbounded billion-row index-build implementation; future resource profiles and partitioned merge builds are required for larger scales. Existing incremental DML still uses the proven atomic maintenance path; numeric posting build is separate. See TEST_REPORT_ENGINE.md for actual measurements and conditions.


---

<a id="doc-json-type"></a>
## Json Type

### Native JSON document fields (development)

JSON is a distinct typed relational value, stored as length-prefixed validated UTF-8
(tag 12, u32 little-endian byte length followed by exact source bytes).
A single JSON value is limited to 1 MiB and 128 nested containers, in addition
to existing bounded record, binding, query, index and result limits.

The parser accepts a complete strict JSON value (objects, arrays, strings,
numbers, booleans and null); rejects trailing content, invalid syntax/control
characters, malformed Unicode escapes, unpaired escaped surrogates, invalid
UTF-8, excessive nesting or bytes. The engine deliberately preserves the
original source, including whitespace, duplicate object keys, exact large-number
lexemes and exponent notation. No float conversion, lossy key normalization,
or duplicate-key deletion. JSON null is a typed JSON value; SQL NULL is not.
Equality, UNIQUE, composite equality index, ORDER BY / DISTINCT and grouping use
exact source bytes, **not semantic structural equality or canonical JSON**.
Range predicates, numeric aggregates and native JSON path functions are not
supported. Raw byte ordering is not semantic JSON ordering. Application logic
should select a stable serialization when exact equality is desired.
JSON path extraction, containment, path indexes and canonical structural
comparison remain future features. Don't interpret stored JSON as SQL or code.

```sql
CREATE TABLE messages(id UNSIGNED PRIMARY KEY, metadata JSON NOT NULL);
INSERT INTO messages VALUES(1,'{"language":"မြန်မာ","sequence":12345678901234567890}');
CREATE INDEX meta_exact ON messages(metadata);
SELECT id FROM messages WHERE metadata='{"language":"မြန်မာ","sequence":12345678901234567890}';
```

Rust callers construct `Value::Json(Json::parse(raw)?)`. C ABI JSON tag 12
carries a borrowed UTF-8 byte pointer + length and is opt-in with
`ATOMDB_JSON_TYPES` (0x1fff); prior masks remain unchanged. Java and Dart
wrapper code exposes `Value.json` / `AtomJson`. Native validation is
authoritative, including for decoded storage and TLS inputs.
An external standard JSON crate was attempted, but the approved public registry
fetch timed out. This bounded grammar parser is independent, no new dependency,
and not intended as a general-purpose semantic JSON API. No custom cryptography.


---

<a id="doc-nonunique-numeric-index"></a>
## Nonunique Numeric Index

### Persistent numeric nonunique secondary indexes (development)
ATOM DB 0.4.0 remains an independently implemented Rust COW page database. This milestone adds real persistent nonunique INTEGER/UNSIGNED B+ secondary indexes, not an in-memory list or another database engine. Arbitrarily many repeated values are stored in independent disk-aware posting trees with full 64-bit row IDs, bounded traversal, and no giant posting-list allocation.

#### Native descriptor versions
Unindexed table descriptor ATCAT002 and unique-only ATCAT003 retain exact previous layouts. If any nonunique index exists, the table uses explicit marker ATCAT004. Following the same base table/catalog fields and u16 index count, each descriptor has canonical index name, u16 non-ID column position, u64 root page ID, u64 non-null entry count, u8 kind (1 unique, 0 nonunique), u64 distinct-value count. Integer fields little-endian. Unique descriptor entries must equal distinct count. Nonunique distinct count <= total entries <= table rows, no empty posting values. At most one numeric index per column; index names globally unique. Drop last nonunique index explicitly returns descriptor to ATCAT003 if unique indexes remain, otherwise ATCAT002. Older readers reject ATCAT004 during descriptor decode and cannot safely process indexed tables/whole-database integrity operations; unrelated earlier unindexed table lookup may still succeed before marker is encountered. Do not use old binaries to write DBs containing newer descriptors. Native superblock remains v2; no global product version bump.

#### Two nested persistent B+ trees
Distinct numeric key order: unsigned direct u64, signed sign-bit flip (all i64 values preserved). The outer B+ tree maps each distinct value to a 16-byte payload: little-endian u64 posting root and u64 posting count. Each posting root must exist, precede parent index root and lie within committed pages. Each posting B+ tree maps full u64 row ID to empty byte payload. No bit packing of the value and row ID, no truncation, no fixed maximum group size beyond engine/storage resource limits. NULL rows omitted from both unique/nonunique indexes. Outer root recorded count equals distinct values; posting counts sum to total non-null entries. Index root/table/catalog COW commits publish atomically.

CREATE/REINDEX builds by ordered immutable row scan in batches of 1024 records, grouping numeric keys in a bounded map and applying sorted row IDs to posting subtrees; no unbounded per-value vectors. Build and per-value posting updates may create historical COW pages, measured as write amplification, until explicit compaction. Each INSERT/UPDATE/DELETE updates/removes the corresponding posting tree and updates/removes its parent descriptor, maintains both distinct/total counters, and commits table and catalog together. Failure poisons transaction, old roots remain committed. Multiple NULL rows allowed; mixed unique and nonunique indexes each maintained; duplicate unique key still rolls back whole transaction.

#### SQL and API
    CREATE INDEX ix_group ON records(group_id);
    EXPLAIN SELECT id FROM records WHERE group_id=5;
    SELECT * FROM records WHERE group_id=5;
    SELECT * FROM records WHERE group_id>=5;
    SELECT * FROM records WHERE group_id>=5 ORDER BY id;
    REINDEX ix_group;
    DROP INDEX ix_group;

CREATE UNIQUE INDEX remains supported. EXPLAIN uses exact actual plan selector. Nonunique equality traverses one posting tree; range traverses ordered distinct-value interval and each associated posting tree. Query fetches actual rows, verifies each row's indexed key, uses bounded 1024-ID batches and checks full posting count when fully consumed; LIMIT/visitor stop early. Equality naturally returns full row IDs sorted ascending, range returns value then row ID order; explicit ORDER BY id on secondary range stays table scan because arbitrary result buffering would violate current resource design. COUNT and prepared bindings work through same plan. NULL equality/range filters return no matching NULL rows, IS NULL scans. Multiple predicates, joins, arbitrary ORDER BY, nonnumeric ranges remain unsupported. Planner is rule-based, not general cost-based; very broad/skewed queries may not always benefit from an index.
Rust: RelTx::create_index (nonunique numeric), create_unique_index, drop_index, rebuild_index. RelDb::scan_posting_range(table, column, low, high, visitor) inclusive typed range; use equal bounds for equality. IndexInfo exposes unique, entries, distinct_values, name/column. Older API type name UniqueIndex retained as alias; lookup_unique still requires unique index.

#### Integrity and encrypted lifecycle
Each outer index tree and every posting tree receives full structure/checksum/AEAD verification. Posting IDs have empty payload and exact count, per-posting total equals index entry count. Table scan checks each non-null row appears under its exact value in corresponding posting tree; cardinality equality and required membership detect duplicate/extra/missing rows and mismatched descriptor counts. Query verifies actual row against indexed key. Encrypted backup/restore preserve native metadata and all pages and validate. Encrypted compaction/recovery packs each independent posting tree and streams sorted outer descriptors with a bounded tree-level packer, then compares each logical posting membership and descriptor in source/destination. No plaintext posting spill, no giant distinct descriptor collection. No old index silently dropped.
No production or billion-record claim, in-place compaction, general query optimizer, composite/text/hash/full-text/vector, WAL/MVCC/concurrent writers, server/distributed infrastructure. See TEST_REPORT_ENGINE.md for real benchmark and regression evidence.

Subsequent text equality checkpoint uses separate ATCAT005 marker and exact hash collision handling; see SQL_DETAILS.md. ATCAT002/003/004 numeric definitions remain unchanged.


---

<a id="doc-partial-numeric-index"></a>
## Partial Numeric Index

### Persistent conditional numeric B+ indexes (0.4.0)

Actual partial single-column INTEGER/UNSIGNED UNIQUE or nonunique B+ index with one exact non-NULL typed equality predicate on an existing table column. Predicate can be signed/unsigned/finite real, Boolean, TEXT or BLOB. Real signed zero canonicalized; exact UTF-8 and binary predicates, no normalization. Predicate encoded with existing typed row codec, bounded to 4096 bytes. Persisted catalog ATCAT007 only where at least one partial descriptor exists, with validated predicate column/type/canonical payload and descriptor uniqueness. Older ATCAT002–006 tables remain readable unchanged if no partial index. No old writer should write an ATCAT007 file.

```sql
CREATE UNIQUE INDEX ix_active_number ON orders(number) WHERE active=true;
CREATE INDEX ix_region ON orders(number) WHERE region='မြန်မာ';
SELECT id FROM orders WHERE number=? AND active=?;
EXPLAIN SELECT id FROM orders WHERE number=7 AND active=true;
```

Only rows satisfying exact equality predicate and non-null numeric key enter index. UNIQUE applies only to eligible subset; duplicates outside subset allowed. UPDATE of predicate/key can enter or leave partial index; index/catalog/table COW atomic. Eligibility is checked in all integrity and named lookup paths, valid-CRC misdirected ineligible members rejected. Full single-column numeric index may coexist with partial on the same column, and different exact predicates may coexist; exact same column/predicate definition not duplicated. Existing generic legacy lookup_unique/range/scan APIs never silently use partial. Named scan_partial_eq explicitly scans the eligible subset.

Planner requires exact typed equality predicate as a conjunct with equality on indexed column; either order and residual predicates supported. For predicate and key same column, one exact predicate can prove both. Without proof, never uses partial: full index or scan. Bound values use same typed comparer. No inferred inequalities or general theorem prover, no partial range selection, no OR/multi-condition index predicate, no partial composite/text index in this checkpoint. New compound AND remote AST remains denied; already permitted single-table scalar equality may use the partial plan only when proof exists, tested ACL behavior. No remote index DDL.

Rebuild/drop, reopen, full integrity, encrypted backup/restore, verified offline compaction and selected-generation recovery preserve predicates and exact rows. Failed conditional uniqueness mutation rolls back. No version bump or external DB engine. No broad optimizer/production claims.


---

<a id="doc-remote-atomic-batch"></a>
## Remote Atomic Batch

### Atomic prepared remote batches and optimistic local snapshot writes

#### Implemented surfaces

- Distinct TLS command 17 (command 16 retains the prior single-statement policy). Up to 256 nonempty parsed statements within the existing 1 MiB SQL, 1024 parameter and 16 MiB frame limits, cumulative work/deadline/row/byte budgets, one single native relational transaction. Bindings are typed token values; semicolons inside SQL strings are not separators.
- All statements and table dependencies are authorized before execution, including foreign-key dependencies and both tables in joined queries. DDL and transaction control tokens remain denied. In command 17 scoped analytics, sort/DISTINCT, MATCH, AND, join and EXPLAIN ANALYZE are permitted after full table-ID authorization; legacy command 16 retains its prior restrictions.
- On a semantic error or result/work/deadline budget breach, no commit is published. Delivery during execution is provisional; wait for final success. Disconnect/callback cancellation can race committed publication; never automatically retry a write of uncertain outcome.
- For a journal-enabled server the whole batch commits through existing authenticated COW intent journal; no transaction or lock spans requests. It is not general interactive session transactions, long-running server-owned savepoints or full logical WAL.
- RawSnapshot and RelSnapshot expose `commit_if_current`: obtain snapshot, read/compute outside the writer lock, validate exact database generation and commit under lock. Conflict returns `Ok(None)` and never executes the callback; caller must take a fresh snapshot and recompute. This conservatively detects every intervening committed modification including disjoint tables, preventing write skew, phantoms and lost updates. Existing readers retain old committed versions. No parallel physical writers, per-record conflict resolution or background version GC; journaled relational writes retain existing journal ordering.

#### Developer integration

Rust: `RelClient::execute_batch(sql, params, max_rows, max_bytes, visit)`.
C: `atomdb_remote_batch` (see include/atomdb.h). A library missing the symbol is not compatible with this feature. Python:
```python
from atomdb import connect_remote, Unsigned
# Provision your trusted TLS certificate, server account and per-account key
# separately. Variables below refer to the developer's own credentials.
with connect_remote(address, hostname, ca_file, username, password,
                    db_identity=database_id, private_key_der=key_der,
                    require_pq_cert=True) as db:
    rows = []
    db.execute_batch(
        "INSERT INTO items VALUES(?,?); SELECT label FROM items WHERE id=?",
        (Unsigned(1), "မင်္ဂလာပါ", Unsigned(1)), rows.append)
    print(rows)  # only consume as committed after successful return
```
Other language batch convenience wrappers remain pending; existing single statement SDK calls are unchanged.

#### Source and tests

`src/sql.rs`, `src/remote_sql.rs`, `src/server.rs`, `src/snapshot.rs`, `src/ffi.rs`, `include/atomdb.h`, `sdk/python/atomdb.py`. Integration tests: `tests/relational_tls_server.rs`, `tests/snapshot.rs`, and `tools/qa/sdk_remote_e2e.py`. See TEST_REPORT_ENGINE.md for actually executed test results and verified artifacts.


---

<a id="doc-savepoints"></a>
## Savepoints

### Nested relational savepoints (development)

Within one bounded local atomic SQL script, or one Rust RelTx, savepoints preserve relational catalog metadata and immutable COW roots without publishing a committed header. SQL syntax:

```sql
BEGIN;
INSERT INTO items(id,v) VALUES (1,'keep');
SAVEPOINT optional;
INSERT INTO items(id,v) VALUES (2,'discard');
ROLLBACK TO SAVEPOINT optional;
RELEASE SAVEPOINT optional;
COMMIT;
```

The named checkpoint stays valid after ROLLBACK TO; younger nested checkpoints are discarded. RELEASE removes the named checkpoint and younger checkpoints. Repeated names shadow earlier ones. Limit 64 active savepoints; identifier validation matches schema identifiers. Direct Rust methods: RelTx::savepoint, rollback_to_savepoint, release_savepoint. SQL transaction controls only allowed inside one explicit BEGIN ... COMMIT/ROLLBACK script; they are not allowed as prepared one-statement commands, remote SQL across connections, or a standalone script. The overall script stays atomic; any engine error still aborts the entire transaction, not an implicit recovery to a savepoint. Savepoints permit deliberate partial rollback of successful operations. This restriction avoids reviving poisoned/error transactions.

Internally, staged pages materialize at each checkpoint, saved root metadata (including catalog history/auto-ID state) remains immutable, rollback discards younger metadata and staged pages and resets the private allocation frontier. COW committed pages are untouched; physical uncommitted tail may remain (encrypted under selected file mode), reused IDs receive new AEAD nonces. Committing a journaled relational transaction still authenticates the final intended extent and superblock, not discarded logical state. No reclaim/GC or durable logical undo history implied. No cross-session multi-writer savepoint semantics.


---

<a id="doc-schema-add-column"></a>
## Schema Add Column

### Transactional ADD COLUMN migration (development)

Embedded SQL supports append-only `ALTER TABLE t ADD [COLUMN] name TYPE [NULL|NOT NULL] [DEFAULT constant] [CHECK(name comparator constant)]`. Direct Rust `RelTx::add_column` accepts a typed column, optional constant default, and bounded scalar checks. Existing rows receive the canonical typed default, or NULL when nullable and no default. NOT NULL requires a nonnull constant default even when the table is empty. The new default persists for future sparse/named INSERT and explicit DEFAULT; explicit NULL is not silently replaced. Only scalar CHECK against the new column is supported; additional foreign keys on a new column, arbitrary expressions, type changes and DROP are not enabled here.

The existing table ID, column ordinals, index roots/descriptors, FK references, retirement metadata, and prior DEFAULT/CHECK constraints remain unchanged. Old rows are decoded and validated; new rows are encoded and appended to a fresh packed COW row tree. Batch limits are 1024 rows and approximately 4 MiB of retained encoded row data, except one individual row up to the existing 16 MiB value cap; transient decoding/encoding allocations are additional and bounded by per-row size. The old immutable root remains readable to snapshots. Existing FK dependencies are verified before migration and values/IDs remain unchanged. The catalog publishes the new row root and schema in the same atomic transaction. Any failure, including type/constraint/size/cancellation, poisons the transaction; no partial schema is published. An aborted transaction can retain unreachable physical tail pages and previous committed row trees remain until safe compaction. No plaintext spill is introduced in encrypted mode.

The existing canonical row and supported catalog formats remain in use; old engines that already understand the resulting schema and descriptor can read the fully rewritten rows after commit. The name retirement marker from prior rename and FK version markers are unchanged; an engine too old for those descriptors still rejects them. Remote DDL remains denied. Identifier parameters are not supported; embedded typed constant bound parameters are allowed for DEFAULT. See [tests/benchmarks](TEST_REPORT_ENGINE.md#doc-schema-add-column-test-report).


---

<a id="doc-schema-drop"></a>
## Schema Drop

### Transactional DROP TABLE RESTRICT (development)

Embedded SQL `DROP TABLE name [RESTRICT]` and direct Rust `RelTx::drop_table` explicitly remove the table, its rows, and its index descriptors from the current logical catalog in a single COW transaction. Any referencing child table prevents DROP even if the child has no records. Dropping a child atomically removes its ID from every referenced parent's reverse metadata. No CASCADE or IF EXISTS; remote DDL remains denied, including admin. All failure paths poison the transaction, so no partial parent cleanup, dropped catalog, or identity history is published. Previous read snapshots and selected older committed generations may still contain dropped data. Logical DROP is not secure physical destruction; use explicit verified no-overwrite compaction to reclaim unreachable bytes, and retain secure backups as needed.

#### Identity and ACL security
The prior server provisioning format persists table names and resolves to runtime table IDs at bind. Reusing a dropped ID in a live server or name after restart could expose unrelated data to an existing ACL. Therefore the retired identity history never permits the old table name (including every previous rename) to bind a new table, and new IDs are allocated above both the greatest current ID and greatest retired ID. A dropped index name may be reused since permissions do not bind index names. Standard drop/recreate-same-name is deliberately unavailable with this legacy name provisioning format. An updated name-bound deployment must be explicitly reprovisioned; later ID-bound authorization can support securely scoped name reuse after migration. Old ACL files referencing a missing active table fail at server startup.

The first successful DROP inserts key 0 in the catalog, with canonical ATHIST01 descriptor: magic, little-endian u64 highest retired table ID, u32 number of retired names, then u16 UTF-8 byte length and canonical sorted names. Old engines reject key 0 as unknown catalog type before table mutations or catalog creation, preventing accidental bypass. The history does not overwrite or evict names; maximum 65,536 combined historical names (including active table rename histories), bounded to <=8.52 MB of encoded name payload, within 16 MiB value cap. At the limit a new retirement/rename fails safely; normal active-table maximum remains 65,536, no fixed lifetime numeric ID limit except u64 exhaustion and history capacity. History is only rewritten on DROP, not every CREATE. Future persistent name index and identity-bound authorization could remove the current availability tradeoff.

The catalog sentinel is not a table: logical statistics, table list/check and snapshot counts exclude it. Native physical headers/recovery inspection retain native key count including sentinel. Compaction/backup/restore/selected generation and credential recovery preserve exact history. A restored older generation is explicitly a fork of history: do not load newer ACLs against older history without review; independent trusted rollback anchoring remains necessary against malicious snapshot rollback. See [executed tests and benchmark](TEST_REPORT_ENGINE.md#doc-schema-drop-test-report).


---

<a id="doc-schema-rename"></a>
## Schema Rename

### Transactional schema rename (development)

Embedded SQL and direct Rust transactions support `ALTER TABLE t RENAME TO new_t` and `ALTER TABLE t RENAME COLUMN old TO new`. A rename is an atomic metadata update: table ID, physical row root, column types/ordinals, index identity and roots, constraints and foreign-key table IDs remain unchanged. Existing snapshots retain prior names and data. Names are unquoted canonical ASCII identifiers; the primary ID cannot be renamed. Renaming to an active or another table's retired name fails; a failed statement rolls back all earlier statements in the transaction. Prepared statements accept literal identifier syntax, never parameterized identifiers. Remote DDL remains denied, even for an admin.

#### Security and compatibility
A name-based persisted server ACL configuration would otherwise silently rebind when an old name is reused after a rename and restart. ATCAT012 (eight-byte magic, little-endian u32 inner descriptor length, existing canonical catalog descriptor, u16 retired-name count, then u16 length + canonical UTF-8 bytes per sorted retired name) permanently reserves historical table names against other tables. A table may reclaim its own earlier name on the same persistent ID; the prior current name becomes retired. Bound to 64 retired names per table and 65,536 overall; the old name is not a read alias. The catalog integrity checker verifies canonical descriptors, active/retired global name uniqueness, and bounds. Older engines that do not understand ATCAT012 reject participating descriptors and full catalog create, rather than reusing a retired name. Existing catalogs without rename metadata remain in their prior encoding. Column-only rename needs no new descriptor because ordinals are unchanged.

The existing running server ACL resolves table IDs at startup; authorized users retain access to the same table ID after local rename, and may use the new name. Existing offline name-based ACL configuration referring to a retired name must be explicitly re-provisioned to the actual new name before restart; startup rejects missing table names. No name automatically grants access to a different table. DROP TABLE remains unavailable until durable nonreusable table IDs and reserved-name history across deletion are implemented, along with safe backup/restore and ACL behavior. No CASCADE, arbitrary type changes or general migrations yet.

#### Reproducible measured rename
See [TEST_REPORT_ENGINE.md](TEST_REPORT_ENGINE.md#doc-schema-rename-test-report). All metadata changes and row/index results checked independently. Do not equate tmpfs rename timings to durable physical storage latency.


---

<a id="doc-sql-analytics"></a>
## Sql Analytics

### SQL analytics checkpoint (ATOM DB 0.4.0)

Actual single-table aggregate execution in the independent embedded engine, with existing prepared parameters and persistence. No change to storage format. Existing COUNT(*) with no WHERE remains catalog row-count fast path. Other aggregate scans consume streaming rows, reuse the existing primary/numeric/text index planner when suitable, and do not materialize the whole table.

Examples:

```sql
SELECT COUNT(*), COUNT(amount), SUM(amount), AVG(amount), MIN(amount), MAX(amount) FROM sales;
SELECT department, COUNT(*), SUM(amount) FROM sales WHERE amount >= 0
  GROUP BY department HAVING SUM(amount) > 10 ORDER BY department ASC LIMIT 50;
EXPLAIN SELECT department, SUM(amount) FROM sales WHERE amount >= 0 GROUP BY department;
```

COUNT(*) counts all matching rows; COUNT(column) counts non-null values. SUM/AVG/MIN/MAX skip NULL and produce NULL when no non-null value exists. A global aggregate on no matching rows returns one result row (unless LIMIT 0 or HAVING excludes it). GROUP BY on no rows yields no groups. Grouped NULLs form a single group. GROUP BY is one scalar column, exact typed equality; text and blob are binary/UTF-8 byte ordered, not language collation. Finite real values compare numerically, including signed zero equality. MIN/MAX supports the same typed ordering. SUM/AVG are numeric only. Integer sums are accumulated with signed/unsigned 128-bit checked arithmetic and SUM rejects results exceeding the declared 64-bit output type. AVG returns floating point; real summation is finite f64 arithmetic and approximate, not exact decimal. Overflow errors are explicit rather than silent wrap/saturation. No custom SQL engine dependency.

HAVING accepts only a projected expression (group column or exact aggregate expression) and comparison (=, <, <=, >, >=) with a typed literal or prepared value. The aggregate output is filtered after full reduction. Explicit ORDER BY is supported on the group column ASC/DESC; ordinary SELECT keeps prior id ASC behavior. LIMIT applies to emitted groups, after HAVING and order. No alias, multi-column group, DISTINCT, JOIN, general ORDER BY, arbitrary nested expression or external spill in this checkpoint. GROUP BY without an aggregate is explicitly rejected.

Memory: global aggregate keeps one state vector. Grouped queries use a BTreeMap, bounded to 32 MiB conservative accounting of group blocks, vectors and retained text/blob payloads; maximum 65,536 group entries, 32 projected expressions, 1 MiB each retained group key/extremum. The byte limit can stop earlier than the group limit. A row is still subject to existing core maximum value size, plus bounded output/transient allocations; the accounting is not a hard total process RAM ceiling. The original general aggregate path has no spill and explicitly fails oversized state. The later single-column COUNT(*) without WHERE path supports authenticated encrypted spill (see [SQL_COMPATIBILITY.md](SQL_COMPATIBILITY.md#bounded-high-cardinality-group-counts)); no plaintext disk staging. Emitted results are provisional until final transaction event.

EXPLAIN exposes actual selected input path and STREAMING AGGREGATE or BOUNDED B-TREE GROUP AGGREGATE. The new analytical AST is deliberately denied on the remote TLS surface until its authorization boundary and execution deadlines are independently verified for remote use. The existing remote ordinary SELECT (including COUNT(*) fast path) remains available. No claims of production OLAP/parallel execution/distributed analytics.


---

<a id="doc-sql-external-sort"></a>
## Sql External Sort

### Bounded external ORDER BY / DISTINCT (ATOM DB 0.4.0)

Actual embedded single-table ordinary-column SELECT sorting and DISTINCT. Existing id ASC path remains direct and streaming, unless DISTINCT is requested. The new AST is deliberately denied through remote TLS (including EXPLAIN).

```sql
SELECT id, word FROM dictionary ORDER BY word ASC LIMIT 100;
SELECT DISTINCT word FROM dictionary ORDER BY word DESC;
SELECT DISTINCT word, meaning FROM dictionary WHERE word LIKE 'prefix%';
EXPLAIN SELECT DISTINCT word FROM dictionary ORDER BY word DESC;
```

Only one ORDER BY key and it must be a projected column. ASC/DESC, existing single typed WHERE and LIMIT are supported. DISTINCT compares the complete projected value tuple, NULL values group together, real signed zeros equal, finite numeric order, text Unicode/UTF-8 byte order and binary lexicographic order; no locale collation. Sort ties use complete projected tuple then original primary ID for deterministic order; NULL first ASC, last DESC. DISTINCT without order returns deterministic tuple order. Output is streamed after sorting. DISTINCT eliminates adjacent exact tuple duplicates within each sorted run and intermediate merge, reducing duplicate ciphertext writes while preserving final global deduplication. No aggregate DISTINCT, join sorting/DISTINCT, arbitrary expressions, multi-key ORDER BY, aliases, OFFSET, TOP-N optimization or distributed sort.

#### Memory and disk

Retained in-memory run state bounded to 4 MiB conservative accounting of row and per-column overhead and value payloads. Individual projected/encoded row maximum 1 MiB, maximum 257 columns. Projection budget checked before cloning values. If input exceeds run budget, sorted runs written into a unique OS temporary directory (Unix creation-time mode 0700, run files 0600; Windows inherits OS temporary-directory ACL, not independently validated). Maximum 4 GiB accounted active temporary run bytes (includes headers, frames, tags and simultaneously resident old/new merges), 4096 initial runs, fan-in 8; additional merge passes replace groups of old runs only after successfully finalizing the authenticated new run; the next read verifies its frames. Hard disk budget exceeded or allocation/IO/authentication error fails the atomic script; no unbounded spill. Memory also includes core cache, bounded raw input row, 8 run-reader heads/64 KiB buffers, output, previous DISTINCT tuple, cipher buffers and temporary vector allocations; this is not a hard total process RAM limit. No need for existing SQL engine.

#### Encrypted temporary format and threat scope

Use audited XChaCha20-Poly1305 via existing RustCrypto crate, new OS-RNG 256-bit ephemeral key per spilled query; explicit key buffer zeroized on drop. Random 128-bit identity per run, checked uniqueness within query; nonce = run identity || checked 64-bit frame sequence. AAD binds magic, run ID, sequence, frame kind and plaintext length. Every bounded row encoded in memory and encrypted before writing, with 16-byte tag. Run file contains only magic/identity, public frame kind/length, ciphertext and authentication tag. Authenticated zero-length final frame binds final sequence; trusted expected count and file byte length are retained in process; reader checks final frame and EOF. Reordering/replay across rows or identities, truncation, wrong key, modification and trailing data are rejected. Even after LIMIT reached, remaining spill frames are authenticated before final success. No plaintext staging, no disk persistence of ephemeral keys, and no custom cryptographic primitive. Failure/cancellation invokes RAII cleanup, including partial runs. Process crash may leave orphaned encrypted temp files (metadata/size visible, no key recovery by design); no adversarial process memory or OS swap protection, no secure-delete guarantee, no automatic arbitrary temp-file deletion.

Only encrypted spill data written even when source is plaintext. Results emitted before final script commit event remain provisional; a later spill error rolls back script writes. Existing raw/relational encryption/backup formats unchanged. No full analytical optimizer, production OLAP or cross-platform runtime claims.


---

<a id="doc-sql-join"></a>
## Sql Join

### Bounded indexed INNER JOIN (0.4.0)

Actual embedded inner equi-join between two existing tables. The right side is the persistent unsigned primary ID; the left side must be INTEGER or UNSIGNED (including the implicit primary ID). Nonnegative signed keys compare exactly to unsigned primary IDs; negative and NULL keys do not match. Missing right rows do not match. Duplicate left references emit one row per matching left row. The right primary key is unique. Typed values and Unicode text are returned without conversion.

```sql
SELECT people.id, people.name, departments.name
FROM people INNER JOIN departments ON people.department_id = departments.id
WHERE departments.name = ? ORDER BY people.id ASC LIMIT ?;
EXPLAIN SELECT people.id, departments.name
FROM people JOIN departments ON departments.id = people.department_id;
```

Qualified projections required (or SELECT * expands both qualified column sets). Supports one qualified WHERE condition on either table using existing typed filter operators, and LIMIT; explicit ordering only left.id ASC. Prepared values remain typed data. Both ON orientations accepted. Unknown table/column, incompatible key type, unqualified projection, right nonprimary join key, aliases, self joins, more than two tables, LEFT/RIGHT/FULL/CROSS joins, aggregate joins, compound predicates and arbitrary ORDER BY are rejected. New AST is explicitly denied by remote TLS, including EXPLAIN, until both-table ACL and remote resource semantics are approved.

Execution uses bounded left B+ range batches of at most 256 rows and at most 16 MiB accounted batch storage (including conservative per-row overhead). On budget rollover the next scan resumes exactly at the deferred row's key, and u64 overflow is guarded. Right lookup is an actual B+ primary lookup for each uncached eligible key, not a full-table scan; unmatched results are skipped. The right table is immutable within the query; a query-local cache of exact rows and misses is bounded to 1,024 entries and 8 MiB conservative payload/overhead accounting. Oversize rows or entries beyond budget are not cached. Nothing is reused across transactions. A conservative 16 MiB projected-row allocation bound is checked before clones (including duplicate projected columns). One left input row exceeding batch budget is rejected; retained batch plus bounded query cache, transient row, one right row, output and existing engine cache imply this is not a hard process-memory maximum. No plaintext spill, no materialized join result. Results emitted incrementally and remain provisional until the atomic script's transaction event. Callback errors roll back writes in the script. No full SQL JOIN, arbitrary ordering, join optimizer, distributed join or cross-platform runtime claim.


---

<a id="doc-temporal-type"></a>
## Temporal Type

### Native temporal types (development checkpoint)

The relational engine supports typed `DATE`, `TIME`, and `TIMESTAMP` in SQL, Rust,
C and the TLS result/parameter protocol. Java/JNI and Dart wrapper source exposes
the same types; see the platform evidence matrix for executed wrapper tests.

* DATE: proleptic Gregorian years 0001–9999, signed days from 1970-01-01,
  four-byte little-endian payload, tag 9.
* TIME: local time-of-day without zone, unsigned microseconds from midnight,
  eight-byte little-endian payload, tag 10. Range 0 through 86,399,999,999.
* TIMESTAMP: signed UTC microseconds from Unix epoch, eight-byte little-endian
  payload, tag 11; UTC date must remain within 0001–9999. Input includes an
  explicit Z or numeric offset ±HH:MM (maximum ±14:00); equivalent instants
  normalize to the same value. Negative epoch values are exact. Unknown offset
  -00:00, leap seconds, ambiguous zone-free input and excess fractional digits
  are rejected. Time and timestamp display omits redundant trailing fractional
  zeroes. Named timezones, DST rules and interval arithmetic are not implemented.

Example:
```sql
CREATE TABLE appointments(id UNSIGNED PRIMARY KEY, day DATE, clock TIME, starts TIMESTAMP);
INSERT INTO appointments VALUES(1,'2026-12-26','13:00:00','2026-12-26T13:00:00+06:30');
CREATE INDEX ix_starts ON appointments(starts);
SELECT id FROM appointments WHERE starts>='2026-12-26T06:00:00Z' AND starts<'2026-12-26T07:00:00Z';
```

Ordered B+ trees support equality and range for these fixed-width values. Signed
date and timestamp keys use sign-bit mapping, preserving chronological ordering
including earlier-than-epoch values. Numeric index range planning intersects
same-column bounds for the supported nonpartial, noncovering path; residual
predicates are still evaluated. Contradictory and NULL comparisons yield no
matching rows. Native UNIQUE, nonunique, compatible partial and covering indexes
and composite equality work under their existing documented limits. DEFAULT,
scalar CHECK, ADD COLUMN, MIN/MAX, GROUP BY, DISTINCT and sorting support typed
values. Temporal SUM/AVG and arithmetic are rejected.
Old clients cannot receive unknown type tags by default: C ABI capability mask
`ATOMDB_TEMPORAL_TYPES` (0xfff) explicitly enables extended types; previous entry
points retain their previous supported type masks. Older engines reject catalog
types they do not understand. No automatic downgrade or destructive conversion.

Unique numeric bulk build uses the bounded authenticated key/id external sorter,
then packs a sorted B+ tree; duplicate key detection aborts the transaction
rather than publishing a partial index. Covering payloads are fetched from the
stable source snapshot while constructing the index.


---

<a id="doc-text-equality-index"></a>
## Text Equality Index

### Persistent exact UTF-8 text equality hash index (development)
ATOM DB 0.4.0 remains the independent Rust page/COW database. New index supports exact TEXT equality for dictionary-like use including Myanmar Unicode. It is a persistent hash-routed B+ tree, not an ordered text B+ tree and not a full-text search engine.

#### Routing, exactness and compatibility
Use pinned RustCrypto BLAKE2b-512, first 8 digest bytes interpreted little-endian as u64 routing key. This is only routing, not cryptographic integrity; database AEAD/CRC controls unchanged. Every hash hit fetches the original table row, validates its hash matches the bucket, then compares the actual complete UTF-8 string bytes to the requested value. Hash collisions cannot produce false positives or a false unique conflict. No Unicode normalization, case folding, collation/prefix or lexical ordering is implied: canonically equivalent but binary-distinct strings remain distinct. Applications can normalize separately. NULL omitted; multiple NULL values permitted.

Per indexed table marker ATCAT005 extends the previous mixed ATCAT004 descriptor with u8 key kind after existing distinct count (0 numeric order, 1 text hash). All fields LE. Native v2 header and ATOMENC1 encrypted backing unchanged; ATCAT002/003/004 records remain readable and unchanged when no text index is present. Old readers reject ATCAT005 descriptor on decode, not necessarily at native v2 open: do not use old binary to write the newer indexed DB. After last text index removed, descriptor returns to ATCAT004/003/002 according to remaining indexes. Index names globally unique, one per supported column. For TEXT hash descriptors, distinct_values counts physical hash buckets, not distinct UTF-8 strings (collisions can share bucket). A unique text index can have more entries than hash buckets due to legitimate collisions.

Main B+ leaf payload:
- Tag 0, exact 9 bytes: u8 zero then full u64 row ID (inline singleton).
- Tag 1, exact 17 bytes: u8 one then u64 posting root, u64 posting count (at least 2). Posting B+ keys full u64 row IDs, payload empty. Root precedes parent index root and lies within committed pages; bounded 1024-ID traversal across pages.
No unbounded collision vector or truncation of row ID. Ordinary dictionary-like unique value uses inline singleton, not separate page per word; duplicate/nonunique or collision values promote to posting tree, deletion down to one demotes back to singleton and obsolete pages await compaction. Parent B+ tree uses immutable pages and checked 64-bit root/offset arithmetic.
Text build groups bounded 1024-row batches. Common previously unseen singleton path inserts into existing transaction's bounded parent COW staging rather than allocating/flushing a posting page per word. Collision/duplicate buckets maintain posting tree. High write amplification is possible under duplicate-heavy workloads; no claim of optimal construction or strict process RSS.

#### SQL / API
    CREATE INDEX ix_word ON words(word);
    CREATE UNIQUE INDEX ix_unique_word ON unique_words(word);
    EXPLAIN SELECT meaning FROM words WHERE word='မြန်မာ';
    SELECT meaning FROM words WHERE word='မြန်မာ';
    REINDEX ix_word;
    DROP INDEX ix_word;

Rule-based selector and EXPLAIN share actual TEXT HASH B+ EQUALITY LOOKUP path. Hash bucket lookup plus exact row comparison, full row IDs sorted within bucket; equality can support LIMIT and ORDER BY id. Prefix LIKE and IS NULL follow existing table scan; lexical text range operators are explicitly unsupported. No ordered text index or substring search claim. Prepared typed value bindings work unchanged. Rust RelDb::scan_text_eq(table,column,&Value::Text(...),visitor), RelDb::lookup_unique on unique text index. IndexInfo key_kind identifies Numeric versus TextHash, unique flag and bucket/entry counts.

INSERT/UPDATE/DELETE and index maintenance publish atomically with COW table/catalog roots. Unique text build/update checks exact text in candidate bucket, ignoring same row ID and allowing different colliding strings. Updates changing text but retaining the same hash still check uniqueness against actual value; postings do not need movement when hash unchanged. Errors poison whole transaction. Non-null index count, bucket count, posting structure and total membership checked. For unique text collision bucket, compare exact texts by streaming rows, with bounded memory; worst-case maliciously large collision group may require quadratic comparison work (no resource guarantee). No automatic attempt/destruction behavior.

#### Full verification and encrypted lifecycle
Integrity check traverses actual B+ and posting structures (page checksums and AEAD in protected DBs), checks bucket descriptor sizes/counts, verifies each non-null table row belongs to specific hash bucket/member and checks cardinality so extra/missing memberships fail. Unique text real collision groups additionally check actual complete string uniqueness; no false uniqueness from hash alone. Query validates actual row key; whole integrity check detects missing mappings/extras. Encrypted backup/restore retain native bytes and indexes with full integrity validation. Encrypted compaction and selected-generation recovery pack each text collision posting tree and outer hash descriptors, preserving singleton IDs and comparing every bucket's logical membership and all table byte values exactly before publication. No plaintext staging.

Forced collision unit testing deliberately reduces routing to 8 bits in the unit-test-only executable (test seam, never production build) to obtain multiple different Burmese strings at the same hash. It exercises unique creation, distinct colliding text accepted, duplicate actual string rejected, same-hash updates, nonunique exact results and encrypted compaction. Release integration and benchmarks run normal full 64-bit routing. No production security or billion-record text-index claim, no composite index or string range/collation, full-text search, cost-based optimizer, WAL/MVCC/server/distribution. See TEST_REPORT_ENGINE.md for executed evidence.


---

<a id="doc-unique-numeric-index"></a>
## Unique Numeric Index

### Persistent numeric unique secondary indexes (development)
ATOM DB remains an independent Rust storage engine. Product version remains unreleased 0.4.0. This milestone implements a real persistent B+ tree per unique INTEGER or UNSIGNED non-primary column, with transactional maintenance and explicit query selection. It does not implement nonunique/posting lists, composite/string/full-text/hash/vector indexes or a general cost-based optimizer.

#### Storage and compatibility
- Raw v1 unaffected. Relational native superblock format remains v2. A table with no secondary index uses the exact prior ATCAT002 descriptor bytes. A table with indexes uses explicit ATCAT003 descriptor magic and the same base fields, then u16 index count and, for each index, canonical name (u16 UTF-8 length/name), u16 zero-based non-ID column position, u64 root page ID, u64 non-null entry count. All numeric fields little-endian. At most one index per numeric column, schema remains bounded to 256 columns. Index names globally unique. Index roots must be within committed snapshot and earlier than catalog root, distinct from table/other roots.
- Previous ATCAT002 reader rejects ATCAT003 when decoding an indexed descriptor. It cannot silently edit that indexed table or strip its metadata via whole-database validation/backup/compaction. A previous executable may still open the v2 file or access an unrelated prior unindexed table before encountering the marker; it is **not** a global native format bump. Do not use an older binary to write a database containing indexes. New engine reads/writes existing unindexed raw/relational files. Dropping the last index from a table explicitly returns that table descriptor to ATCAT002.
- Index keys are u64: UNSIGNED value unchanged, INTEGER sign bit flipped (signed order preserved across i64 minimum to maximum). Values are exactly 8-byte little-endian u64 row IDs. NULL rows not included; multiple NULLs allowed. A duplicate non-NULL key raises the existing uniqueness/exists error. No giant postings allocated. Nonunique indexes explicitly rejected.
- Table, index trees and catalog roots commit together through existing immutable page/COW alternate-superblock publish. Index create/rebuild scans table rows with bounded 1024-record batches containing only numeric key/row ID; insert/delete/update maintain every affected index before commit. Failed indexed mutation/duplicate poisons the transaction; commit fails and old snapshot remains. INSERT MANY maintains indexes; fast sorted bulk API on an indexed table deliberately rejects, use insert_many or bulk-load before creating index.
- Integrity check authenticates/checks index tree structure and exact payload size/count, then traverses every table row and verifies each non-null key maps to its exact row ID. Count equality rejects extras; duplicate keys cannot both point to themselves. Index lookup validates the hit's row exists and matches typed key. Missing-key lookup assumes a healthy, transaction-maintained index; use full integrity check to diagnose any suspected tampering. Encrypted page AEAD protects indexed pages as other pages; no new adversarial replay guarantee.
- Encrypted full snapshot backup/restore/copy rekey retain the original native index metadata/bytes and validate them. Encrypted relational compaction and selected-generation recovery independently pack every visible index tree as well as tables/catalog, update physical roots, compare descriptor names/columns/counts and every encoded key/payload byte before publication. Unsupported legacy readers do not silently drop indexes.

#### SQL and Rust APIs
    CREATE UNIQUE INDEX ix_number ON items(number);
    EXPLAIN SELECT id FROM items WHERE number=42;
    SELECT id FROM items WHERE number>=42;
    SELECT id FROM items WHERE number>=42 ORDER BY id;
    REINDEX ix_number;
    DROP INDEX ix_number;

CREATE INDEX without UNIQUE fails explicitly. Only single numeric column; ID already primary. EXPLAIN uses the same plan-selection function as actual execution, not a simulated plan. Equality predicates on indexed column perform B+ lookup then primary row lookup; ranges <, <=, >, >= on indexed numeric column perform bounded index traversal and row fetch in numeric order. An explicit ORDER BY id on range falls back to primary table scan to preserve ordering rather than buffer all results. Without ORDER BY, result order is unspecified (numeric order for current indexed range plan). Count with no filter uses catalog count; count/range can use the index. Prepared parameters bind through existing typed value path. NULL equality and numeric range return no matching NULL rows; IS NULL scans table. Multiple predicates, joins, arbitrary ORDER BY, nonnumeric ranges and complex expressions remain unsupported.

Rust: RelTx::create_unique_index(name, table, column), drop_index(name), rebuild_index(name). RelDb::lookup_unique(table,column,&Value), RelDb::scan_unique_range(table,column,&low,&high,visitor) inclusive numeric-value order, TableInfo.indexes exposes descriptors (physical root not public). RelTx indexed point lookup also exists, checks own transactional changes. Table catalog name lookup still scans catalog (not table contents); no global cost planner. Index build uses COW mutations and can leave obsolete pages until compaction; not claimed as optimized bulk index construction.

#### Remaining limitations
No nonunique equality posting trees, composite/partial/covering/hash/full-text/vector indexes, foreign keys, general constraints, complete SQL, multiwriter MVCC/WAL, online compaction, server or distributed consistency. Index build and check use bounded batches of row IDs/keys and existing maximum-record-size/page buffers (not a strict RSS guarantee). No production or billion-record secondary indexing claim. See TEST_REPORT_ENGINE.md for measured workload, OS, commands and remaining release gates.

Subsequent checkpoint: nonunique numeric posting-tree indexes are implemented; see SQL_DETAILS.md for current CREATE INDEX semantics and ATCAT004. Earlier unique-only limitations and benchmark figures remain historical to that milestone.

Subsequent exact UTF-8 unique/nonunique text hash equality checkpoint uses separate ATCAT005 descriptors, inline singleton and collision postings; see SQL_DETAILS.md. Numeric format remains unchanged.


---

<a id="doc-uuid-type"></a>
## Uuid Type

### Native UUID data type (development)

UUID is a distinct fixed 128-bit type (catalog type tag 7). An ATROW002 non-null UUID value stores exactly 16 bytes in network/text order; NULL uses the existing nullable marker. Existing scalar tags 1–6 and row/catalog encodings are unchanged. SQL accepts a quoted canonical-shape UUID string (8-4-4-4-12 hexadecimal); uppercase is normalized to exact bytes, output is lowercase. No whitespace/braces/non-hex/alternate shape accepted. All 128-bit values including nil and all ones remain representable; no generation, version or cryptographically secure randomness claim. Rust `Value::Uuid([u8;16])`, `parse_uuid` and `format_uuid` are explicit typed operations. Bound UUID parameters must use the UUID type rather than implicit TEXT/BLOB coercion.

Examples:
```sql
CREATE TABLE accounts(id UNSIGNED PRIMARY KEY, external_id UUID NOT NULL);
CREATE UNIQUE INDEX by_external_id ON accounts(external_id);
INSERT INTO accounts VALUES(1,'12345678-9abc-def0-1234-56789abcdef0');
SELECT id FROM accounts WHERE external_id='12345678-9abc-def0-1234-56789abcdef0';
```

UUID equality, NULL, typed DEFAULT and equality CHECK, append-only ADD COLUMN migration and full CRUD supported. Standalone exact unique/nonunique UUID hash index uses single-component typed tuple routing with collision-safe exact row verification. Composite hash supports UUID among ordered components, and existing numeric covering index may include UUID payload; partial numeric index predicates can compare a UUID. All existing tuple tags/hashes preserved; UUID hash tag 7 followed by the 16 bytes. UUID GROUP BY, DISTINCT, ORDER BY, MIN/MAX use byte-lexicographic canonical order; encrypted sort spill uses tag7+fixed16 bytes and bounded memory. UUID range predicates, numeric aggregation SUM/AVG, numeric JOIN keys, text LIKE/MATCH are explicitly rejected. No ordered UUID range index or UUID generation is claimed.

#### Transport and backward compatibility
Old database engines reject unknown UUID catalog type tag when reading participating descriptors, not silently treating UUID as a blob. Unchanged legacy tables retain previous encodings. TLS typed query/result frames add tag7 + 16 bytes, with existing strict bounds and existing tags unchanged. Old remote decoders reject unknown tags rather than reinterpret them. Remote DDL still denied.

C ABI struct layout and existing ABI version 1 remain unchanged. Legacy `atomdb_sql` explicitly refuses UUID parameter tags and UUID row results to protect old wrappers, including older JNI implementations which otherwise cannot copy UUID bytes. New additive `atomdb_sql_v2` opts into extended typed values, UUID tag7, exactly 16 bytes in `bytes/len`; callbacks borrow the bytes only during invocation. New C, Dart and JNI/Java SDK source uses explicit v2. Use `AtomUuid` in Dart and `Value.uuid(byte[])` / `asUuid()` in Java; copies and exact lengths validated, not Blob. New wrappers require the new symbol. Do not silently reinterpret unknown types. See [executed results](TEST_REPORT_ENGINE.md#doc-uuid-type-test-report) for platform scope.

The subsequent DECIMAL checkpoint introduces capability-mask SQL entrypoint for future extended types; old v2 remains UUID-only. See [SQL_DETAILS.md](SQL_DETAILS.md#doc-decimal-type).

## မြန်မာလို အနှစ်ချုပ်

Index အမျိုးအစား၊ SQL query၊ Unicode/JSON၊ UUID၊ temporal/decimal type၊ keys/constraints၊ schema ပြောင်းလဲမှုနှင့် savepoint အကြောင်း အသေးစိတ်များကို ဤနေရာတွင် စုထားသည်။ ငွေကြေး data အတွက် binary floating point ထက် သင့်လျော်သော exact decimal ကို သုံးပါ။ Query အမျိုးအစားအလိုက် အကန့်အသတ်ကို သက်ဆိုင်ရာအပိုင်းတွင် စစ်ပါ။

## မြန်မာဘာသာဖြင့် SQL၊ data type နှင့် index အသုံးပြုနည်း အသေးစိတ်

အောက်ပါရှင်းလင်းချက်များသည် အပေါ်က command နှင့် implementation အပိုင်းများကို မြန်မာဘာသာဖြင့် ဖြည့်စွက်ရှင်းပြထားခြင်းဖြစ်သည်။ အဟောင်း checkpoint တစ်ခုတွင် မရှိသေးဟု ရေးခဲ့သည့် feature သည် နောက်အပိုင်းတွင် ပါဝင်လာနိုင်သည်။ လက်ရှိအခြေအနေကို CURRENT_FEATURE_MATRIX.md နှင့် SQL_COMPATIBILITY.md အတိုင်း စစ်ဆေးပါ။ SQL identifier ကို parameter အဖြစ်မသုံးရ၊ value များကို prepared parameter ဖြင့် ပေးပါ။

### Auto ID (AUTOINCREMENT)
Table အသစ်ဖန်တီးရာတွင် `id UNSIGNED PRIMARY KEY AUTOINCREMENT` သတ်မှတ်ပါ။ INSERT column list တွင် id မပေးလျှင် သို့မဟုတ် DEFAULT သုံးလျှင် database သည် 1 မှစပြီး 64-bit အပေါင်းကိန်း ID ကို ဖန်တီးပေးသည်။ Commit ပြီးသား ID အမြင့်ဆုံးကို နောက်တစ်ကြိမ်ဖွင့်လည်း သိမ်းထားသည်။ DELETE လုပ်ပြီးမှ အလိုအလျောက် ID ပြန်မသုံးပါ။ Rollback လုပ်ခဲ့သော ID နှင့် manual id အတွက်မူ စည်းမျဉ်းကွာသည်။ အများဆုံး u64 ကုန်သွားပါက overflow မဖြစ်ဘဲ error ပြန်မည်။ INSERT ၏ affected row count ကို generated ID ဟု မယူဆရပါ။ Rust API တွင် insert_auto က transaction အတွင်း ID ပြန်ပေးသည်။

### Composite hash index
ကော်လံ ၂ ခုမှ ၈ ခုအထိ တစ်စုတည်း သတ်မှတ်၍ equality ဖြင့် ရှာဖွေရာတွင် သုံးနိုင်သည်။ ဥပမာ dictionary တွင် language နှင့် word ပေါင်းစပ် index ဖန်တီးပြီး WHERE တွင် နှစ်ခုစလုံး၏ value များ ပေးလျှင် index သုံးနိုင်သည်။ Hash တိုက်ဆိုင်ခြင်းတစ်ခုတည်းဖြင့် row တူသည်ဟု မယူဆဘဲ typed tuple အတိအကျ ပြန်စစ်သည်။ UNIQUE အတွက်လည်း အတူတူဖြစ်သည်။ ကော်လံတစ်ခုခု NULL ဖြစ်လျှင် index မဝင်ပါ။ ကော်လံတစ်ခုတည်း သို့မဟုတ် range ရှာသောအခါ composite hash index မသုံးနိုင်သေးကြောင်း သတိပြုပါ။ EXPLAIN ဖြင့် အသုံးပြုသည့် scan/index ကို ကြည့်ပါ။

### DEFAULT, CHECK နှင့် NOT NULL
Column list ပါသော INSERT တွင် မပေးထားသည့် value ကို DEFAULT သတ်မှတ်ထားလျှင် ထည့်ပေးသည်။ Nullable column ဆို NULL ထည့်နိုင်သည်။ Explicit NULL ကို DEFAULT အဖြစ် မပြောင်းပါ။ NOT NULL သတ်မှတ်ပြီး value မပါလျှင် error ဖြစ်မည်။ CHECK သည် quantity>=0 ကဲ့သို့ column တစ်ခု၏ typed constant နှင့် စစ်ဆေးပေးသည်။ Constraint မအောင်မြင်လျှင် write commit မဖြစ်ပါ။ CHECK အတွက် ရှုပ်ထွေးသော function/multi-column expression အပြည့်အစုံ မထောက်ပံ့သေးပါ။

### Covering numeric index
Numeric UNIQUE index တွင် ပြသရန်လိုသည့် column များကို INCLUDE ဖြင့် ထည့်နိုင်သည်။ WHERE equality နှင့် SELECT projection တို့ index ထဲတွင်ပြည့်စုံပါက table row ကို ပြန်ဖတ်ရခြင်းလျော့နည်းစေသည်။ Covered value ပြောင်းလဲလျှင် transaction တစ်ခုတည်းအတွင်း index ကို ပြင်ပေးသည်။ Index ထဲမပါသော column ကို တောင်းလျှင် ပုံမှန် table lookup သုံးသည်။ Nonunique၊ text၊ range index-only စသည်တို့ မပြီးသေးပါ။

### DECIMAL
ငွေစာရင်းနှင့် တိကျသော ဒဿမတန်ဖိုးများအတွက် REAL အစား DECIMAL သုံးပါ။ 38 လုံးအထိ coefficient နှင့် scale ကို သိမ်းပြီး trailing zero ကို canonicalize လုပ်သောကြောင့် 1.00 နှင့် 1.0 တန်ဖိုးတူကြောင်း တိကျစွာ စစ်ဆေးသည်။ SUM ကို exact arithmetic ဖြင့် တွက်သည်။ AVG အတွက် အတိအကျဆုံးဖြတ်နိုင်သော ဒဿမရလဒ်သာ ထောက်ပံ့ထားပြီး မဆုံးနိုင်သည့် ဒဿမကို လွဲမှားစွာ round မလုပ်ဘဲ error ပြန်သည်။ DECIMAL(p,s) သီးသန့်စည်းမျဉ်းနှင့် rounding modes တို့ မပြည့်စုံသေးပါ။ SDK v2 typed capability ကို စစ်ပါ။

### Foreign key
Child table မှ unsigned column ကို parent table ၏ primary id နှင့် REFERENCES ဆက်သွယ်နိုင်သည်။ Parent မရှိလျှင် child INSERT/UPDATE မအောင်မြင်ပါ။ Nullable FK သည် NULL ကို ခွင့်ပြုသည်။ Child ကို ရည်ညွှန်းထားသည့် parent row ဖျက်ခြင်းနှင့် referenced table DROP လုပ်ခြင်းကို RESTRICT ပိတ်ပင်သည်။ Parent နှင့် child schema metadata နှစ်ဖက်လုံးကို သိမ်းထားသည်။ Remote မှ ဆက်သွယ်သည့်အခါ referenced table ဖတ်ခွင့်ပါ စစ်သည်။ CASCADE၊ composite၊ deferred foreign key မပါသေးပါ။

### Full-text inverted index
TEXT column တစ်ခုအတွက် Unicode token များအလိုက် posting tree တည်ဆောက်သည်။ MATCH ရှာရာတွင် candidate row ကို မူရင်းစာသားနှင့် exact token ပြန်စစ်၍ hash collision မှ မှားယွင်းသောအဖြေ မပြန်စေရန် ထိန်းသည်။ မြန်မာစာ UTF-8 ကို သိမ်းနိုင်သော်လည်း ဘာသာဗေဒအရ စကားလုံးဖြတ်ခြင်း၊ အသံထွက်ခြင်း၊ fuzzy search၊ ranking၊ phrase search အပြည့်အစုံ မပါသေးပါ။ Full-text သည် ဘာသာပြန်စနစ် မဟုတ်ပါ။

### Hash index bulk build
Row အများကြီးထည့်ပြီး hash index တည်ဆောက်ရာတွင် key များကို ကန့်သတ်ထားသော RAM ဖြင့် စီပြီး authenticated encrypted temporary runs အသုံးပြုနိုင်သည်။ Packed tree တည်ဆောက်ခြင်းဖြင့် COW page အလွန်အကျွံထွက်ခြင်း လျော့နည်းစေသည်။ Index ၏ exact value mappings ကို ပြန်စစ်ထားသည်။ BENCHMARKS.md နှင့် TEST_REPORT_ENGINE.md ရှိ 1M စမ်းသပ်မှုသည် သတ်မှတ်ထားသည့် workload အတွက်သာ ဖြစ်သည်။

### JSON
JSON ကို UTF-8 document value အဖြစ် syntax၊ depth၊ length စစ်ပြီး သိမ်းသည်။ မူရင်း JSON စာသားကို lossless ပြန်ရသည်။ JSON equality/hash index သည် exact source representation ကို စစ်သည်၊ object key အစီအစဉ်/whitespace ပြောင်းထားသည့် JSON နှစ်ခုကို အလိုအလျောက် တူသည်ဟု မယူဆပါ။ JSON path၊ nested containment၊ document query language မထောက်ပံ့သေးပါ။

### Numeric nonunique index
အရေအတွက်၊ ရက်စွဲကဲ့သို့ တန်ဖိုးတူ row များစွာရှိနိုင်သော column တွင် nonunique numeric index သုံးပါ။ B+ tree မှ value နှင့် row ID posting ကို ထပ်ဆင့် ရှာနိုင်သဖြင့် value တူ row အများကြီးရှိလည်း giant memory list မဖန်တီးဘဲ stream လုပ်နိုင်သည်။ Range နှင့် equality scan ပါဝင်သည်။ Index၊ table update/delete နှင့် transaction rollback တစ်ခုတည်းအတွင်း တိကျမှုထိန်းထားသည်။

### Partial numeric index
သတ်မှတ်ထားသော equality predicate (ဥပမာ active=1) နှင့် ကိုက်ညီသော အစိတ်အပိုင်း rows ကိုသာ numeric index တည်ဆောက်နိုင်သည်။ Predicate မကိုက်တော့လျှင် index membership ဖြုတ်ပေးသည်။ Query သည် predicate ကို သေချာအာမခံမှ planner က index ကို ရွေးမည်။ Partial UNIQUE သည် eligible rows ပေါ်တွင်သာ uniqueness စစ်သည်။ Arbitrary predicate/compound/text/composite partial index မရသေးပါ။

### Remote atomic batch
သက်ဆိုင်ရာ developer ကိုယ်တိုင် တည်ဆောက်ထားသည့် ATOM DB TLS server သို့ prepared statement များကို အစုလိုက် တစ်ခုတည်းသော transaction အဖြစ် ပေးနိုင်သည်။ Client မှ authorized account ပြီးသည့်နောက် statement တစ်ခုချင်း၏ table ခွင့်ပြုချက်၊ role နှင့် dependency ကို စစ်ပြီးမှ လုပ်ဆောင်သည်။ အမှားဖြစ်လျှင် အစုလိုက် rollback ဖြစ်သည်။ Network call တစ်ခုချင်းကို ဖြတ်၍ အလိုအလျောက် interactive transaction/session savepoint မပံ့ပိုးသေးပါ။ Success response ပျောက်သော write ကို client မှ အကြောင်းမဲ့ ပြန်မလုပ်သင့်ပါ။

### Savepoint
Transaction တစ်ခုအတွင်း SAVEPOINT နာမည်သတ်မှတ်ပြီး အပိုင်းလိုက် rollback လုပ်နိုင်သည်။ RELEASE ဖြင့် savepoint ကို ဖယ်နိုင်သည်။ Rollback သည် အဓိက transaction commit မဟုတ်ပါ။ သတ်မှတ်ထားသော nested stack အများဆုံး 64 ခု၊ local relational scope ဖြစ်သည်။ အပြည့်အဝ remote interactive savepoints မဟုတ်ပါ။

### ADD COLUMN
ရှိပြီး table တွင် column အသစ်ကို နောက်ဆုံးနေရာသို့ ထပ်ထည့်နိုင်သည်။ DEFAULT/nullable/CHECK စည်းမျဉ်းအတိုင်း row အဟောင်းများကို ဖြည့်ပေးပြီး သတ်မှတ်ထားသည့် memory ဖြင့် COW rewrite လုပ်သည်။ Table ID၊ existing indexes နှင့် FK metadata ကို မပြောင်းဘဲ commit တစ်ခုတည်းဖြစ်သည်။ Existing column ကို အလယ်မှ ဖျက်ခြင်း၊ datatype change စသည် မပါသေးပါ။ မပြင်မီ verified backup ထုတ်ထားသင့်သည်။

### DROP TABLE RESTRICT
Table တစ်ခုဖျက်ခြင်းတွင် အခြား table က ရည်ညွှန်းနေပါက မဖျက်နိုင်ပါ။ Commit ပြီးသည့်အခါ table အသစ်ဖြင့် ID/name ဟောင်းကို အစားမထိုးမိစေရန် retired identity မှတ်တမ်းကို သိမ်းထားသည်။ Logical DROP ဖြစ်သောကြောင့် space အားလုံး ချက်ချင်းမလျော့နိုင်ပါ။ Verified offline compaction ဖြင့် output ဖိုင်သစ် ထုတ်ပြီးမှ စစ်ပါ။ မူရင်းဖိုင်ကို အလိုအလျောက် ဖျက်မည်မဟုတ်ပါ။

### Schema RENAME
ALTER TABLE RENAME TO နှင့် RENAME COLUMN သည် metadata ကို transaction တစ်ခုအတွင်း ပြောင်းပေးသည်။ Data row အကုန် rewrite မလုပ်ဘဲ မူရင်း table ID နှင့် index တည်မြဲသည်။ Remote ACL သည် ID မှာ ကပ်ထားသောကြောင့် rename လုပ်ရုံဖြင့် ခွင့်မဲ့ table မဖွင့်နိုင်ပါ။ Server restart အတွက် trusted configuration ကို name အသစ်နှင့် ပြင်ဆင် provision လုပ်ရနိုင်သည်။

### SQL analytics
COUNT၊ SUM၊ AVG၊ MIN၊ MAX၊ single-column GROUP BY၊ HAVING၊ grouped ordering၊ LIMIT အခြေခံ analytical query များ တကယ် execute လုပ်နိုင်သည်။ NULL စည်းမျဉ်း၊ checked arithmetic နှင့် group-memory limit ကို သုံးသည်။ ရလဒ်တွင် row အားလုံး RAM ထဲသို့ မယူဘဲ callback/cursor ဖြင့် ပေးနိုင်သည်။ Multi-column grouping၊ arbitrary expressions၊ full cost optimizer နှင့် aggregate disk spill မပြီးသေးပါ။

### External ORDER BY / DISTINCT
သတ်မှတ်ထားသည့် projection တစ်ခုကို ASC/DESC စီနိုင်သည်။ RAM ဘတ်ဂျက်ထက်ကျော်လာလျှင် 4 MiB run များကို authenticated encrypted temporary files ဖြင့် စီပြီး bounded merge ကို ဆက်လုပ်သည်။ Temporary space 4 GiB ဘတ်ဂျက်ကျော်လျှင် controlled error ဖြစ်မည်။ DISTINCT သည် သတ်မှတ် projection tuple တူညီမှုအတိုင်း duplicate ဖယ်သည်။ Query error/cancel ဖြစ်သောရလဒ်ကို complete result ဟု မယူရပါ။ Multiple sort expressions အပြည့်အစုံ မပါသေးပါ။

### Indexed INNER JOIN
ဇယားနှစ်ခုကို right-side primary key equality ဖြင့် join နိုင်သည်။ Qualify လုပ်ထားတဲ့ column names၊ supported WHERE၊ LIMIT နှင့် bounded lookup memoization ပါဝင်သည်။ Foreign key တူတူ row များစွာထပ်နေသည့် workload တွင် right row ကို ထပ်ဖတ်မှု သက်သာနိုင်သည်။ OUTER JOIN၊ arbitrary multi-table query၊ distributed JOIN မပါသေးပါ။

### DATE, TIME, TIMESTAMP
သတ်မှတ်ထားသော canonical string syntax မှ native typed temporal value အဖြစ် သိမ်းပြီး numeric order ကိုလိုက်၍ equality/range index လုပ်နိုင်သည်။ မမှန်သည့် ရက်စွဲ၊ အချိန်နှင့် သတ်မှတ် range မကျသော value ကို ပယ်သည်။ Timezone နာမည်၊ daylight-saving time၊ interval arithmetic အပြည့်အစုံ မရသေးပါ။

### Text equality index
မြန်မာ/English UTF-8 string ကို byte အတိအကျတူညီမှုအတွက် unique/nonunique hash index ဖြင့် ရှာနိုင်သည်။ Hash collision ဖြစ်လျှင် မူရင်း string ဖြင့် ပြန်စစ်သည်။ Unicode normalization၊ locale collation၊ prefix range၊ case-insensitive search အလိုအလျောက် မပါ။ တူညီစေလိုသော normalization policy ကို app အဆင့်တွင် တစ်ပြေးညီ သတ်မှတ်ပါ။

### Numeric UNIQUE index
Primary key မဟုတ်သော numeric column တစ်ခုအတွက် ထပ်မဖြစ်စေရန် UNIQUE secondary B+ tree ထားနိုင်သည်။ Duplicate insert/update ကို transaction အတွင်း ပယ်သည်။ Ordered numeric range၊ equality၊ REINDEX/DROP INDEX နှင့် integrity validation ပါဝင်သည်။ Index ဖန်တီးမှုအတွက် ရှိပြီး row များကို scan လုပ်ရသောကြောင့် dataset နှင့် storage အလိုက် အချိန်လိုမည်။

### UUID
UUID ကို 16 bytes အဖြစ် exact binary သိမ်းထားပြီး canonical typed parse၊ equality နှင့် standalone/composite hash index တို့ ပံ့ပိုးသည်။ String သက်သက်နှင့် မတူသဖြင့် UUID value ကို သက်ဆိုင်ရာ typed ABI capability ဖြင့် အသုံးပြုပါ။ Unique index မှ hash collision ကို UUID bytes အတိအကျ စစ်သည်။ UUID တစ်ခုသည် authorization token သို့မဟုတ် encryption key မဟုတ်ပါ။

### Snapshot across requests (development)
Read snapshots hold immutable generation roots with table-level dependency validation; final write batch is atomic only if all touched table/FK metadata and roots remain exact. Other-table writes can proceed. Conflicting changes, cancellation or unauthorized data fail closed; no arbitrary DDL or cross-request staged DML. Actual local and strict-PQ remote Python/C ABI tests passed.
မြန်မာ။ Snapshot ဖွင့်ပြီး ဖတ်ထားသော table ကို အခြားသူ ပြောင်းလဲခဲ့လျှင် commit အချိန်တွင် conflict ပြန်ပေး၍ အမှားအယွင်း မရေးပါ။ မသက်ဆိုင်သော table ပြောင်းလဲမှုသည် အတူတူ ဆက်လုပ်နိုင်သည်။ 

### Prepared primary-key lookup specialization
A simple single-table SELECT with a single unsigned primary ID equality parameter can compile a reusable primary-key template. Binding remains typed and uses the same schema/permission validation path, with other query shapes falling back to the normal parsed statement and planner. It is not a general cost-based optimizer.

မြန်မာ။ Single-table primary key ကို parameter တစ်ခုနဲ့ တိုက်ရိုက်ရှာသော query အတွက် template ပြန်အသုံးပြုနိုင်သည်။ မကိုက်ညီသည့် query များကို ပုံမှန် SQL parser/planner က ဆက်လက်ကိုင်တွယ်ပြီး type နှင့် permission စစ်ခြင်းကို မကျော်ပါ။
