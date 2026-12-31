# SQL, data types, indexes and schema details

Historical SQL checkpoints below retain their original product versions and test scope. Current product source is 0.4.2; consult SQL_COMPATIBILITY.md for the supported subset.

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
Range predicates and numeric aggregates on whole JSON values are not supported. Raw byte ordering is not semantic JSON ordering. Application logic
should select a stable serialization when exact equality is desired.
Bounded JSON path extraction is implemented below. Containment, persistent path indexes and canonical structural comparison remain future features. Don't interpret stored JSON as SQL or code.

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
### Bounded native JSON path projection and filtering

`JSON_VALUE(doc, path)` yields decoded scalar text (including exact number
lexemes and booleans). JSON null, missing paths, arrays and objects yield SQL
NULL. `JSON_EXTRACT(doc, path)` yields a typed JSON fragment with its original
spelling and internal whitespace. Only missing paths/SQL NULL yield SQL NULL;
JSON null is still a JSON value. Equality on extracted JSON compares exact
fragment bytes; it is **not** PostgreSQL JSONB structural equality.

```sql
SELECT id, JSON_VALUE(metadata,'$.language') FROM messages;
SELECT JSON_EXTRACT(metadata,'$.items[0]') FROM messages WHERE id=1;
SELECT id FROM messages WHERE JSON_VALUE(metadata,'$.language')='မြန်မာ';
SELECT id FROM messages WHERE JSON_EXTRACT(metadata,'$.sequence')='12345678901234567890';
SELECT id FROM messages WHERE JSON_VALUE(metadata,'$.missing') IS NULL;
```

Paths start at `$`, with ASCII dot-identifiers, bracket JSON-quoted UTF-8
keys (including escapes), and nonnegative canonical array indices. Maximum
4 KiB path, 64 steps and u32 array index. Existing 1 MiB JSON and depth 128
bounds remain. Wildcards, recursive descent, negative indices, JSON mutation,
path containment, expression ORDER BY/GROUP BY, and persistent path indexes
are not implemented. Duplicate decoded keys choose the last occurrence; a
missing child of the last occurrence does not fall back to older duplicates.
The validated document is traversed once without building a DOM; exact
source bytes never change. A row containing JSON projections has a 16 MiB
result payload bound. Bound text paths and values are supported. Path filters
support equality and IS NULL, including AND with eligible ordinary indexed
predicates. Without a usable ordinary index, the planner reports TABLE SCAN,
not a fictional path index. Legacy single-statement remote JSON path syntax
is denied; explicit authorized batch/snapshot query uses existing table ACL and
query limits. Projection inside aggregate/sort/join is rejected rather than
silently rewritten. No change to the JSON storage format.

မြန်မာ။ JSON_VALUE သည် JSON အတွင်း string ကို decode ပြီး scalar text
ထုတ်ပေးသည်။ JSON_EXTRACT သည် အတွင်းရှိ JSON အပိုင်းကို မူရင်းစာသားအတိုင်း
ထုတ်ပေးသည်။ Path ဖြင့် record ရှာခြင်း၊ NULL စစ်ခြင်းနှင့် ordinary index
predicate တွဲသုံးခြင်း ရရှိသည်။ JSON null နှင့် SQL NULL ကို JSON_EXTRACT
တွင် ခွဲခြားထားသည်။ Unicode key နှင့် array index ရနိုင်သည်။ Path index,
wildcard, full JSONB structural equality တို့ မထောက်ပံ့သေးပါ။
