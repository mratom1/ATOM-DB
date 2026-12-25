# Persisted typed DEFAULT and CHECK constraints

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
