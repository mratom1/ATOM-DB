# ATOM DB 0.4.1 SQL subset (experimental)

Current consolidated scope: CURRENT_FEATURE_MATRIX.md and TEST_REPORT_ENGINE.md. Feature-specific sections below extend the initial SQL subset; later verified capabilities supersede earlier checkpoint limitations.
Independent Rust tokenizer/parser and evaluator, no existing SQL engine. `atomdb rel-create FILE.atomdb`, `atomdb sql FILE.atomdb 'SCRIPT'` or `sql-file FILE.atomdb SCRIPT_PATH`, `rel-check FILE.atomdb`. Raw v1 commands remain separate. CLI emits tab-separated values/events; output during a script is provisional until `transaction=commit`.

Implemented:
- `CREATE TABLE name (id INTEGER PRIMARY KEY, column TEXT NOT NULL, ...)`; first ID column mandatory, `INTEGER`/`UNSIGNED` primary IDs are unsigned u64; non-ID types INTEGER (i64), UNSIGNED (u64), REAL (finite f64), BOOLEAN, TEXT (UTF-8), BLOB, NULL, NOT NULL. Up to 256 non-ID columns, 128-byte ASCII identifier; case-insensitive canonical names. Explicit u64 IDs and opt-in persistent AUTOINCREMENT (see SQL_DETAILS.md). Separate table B+ roots, duplicate primary ID fails.
- `INSERT INTO table VALUES(id,...),(id,...)` (all columns in declared order).
- `SELECT *`, named columns, `COUNT(*)`; optional single `WHERE id = N` (indexed point query) or column `= literal`, `LIKE 'prefix%'` (case-sensitive prefix scan), `IS NULL`; optional `ORDER BY id [ASC]`, `LIMIT N`. Other column filters may use verified secondary, composite, partial, covering or exact-token index paths when eligible; otherwise bounded streaming scans. NULL equality yields no match. Results streamed through callbacks; no unbounded result collection by engine.
- `UPDATE table SET column=literal,... WHERE id=N`, `DELETE FROM table WHERE id=N`. Updates to `id`, missing update target and unsupported statements error. Duplicate insert errors roll back the script. Consecutive point UPDATE statements on the same unindexed table are coalesced inside one local script or explicit remote prepared batch. Each statement is still validated, authorized on remote, charged against its work budget and emits its own provisional affected-row event. Repeated IDs read the previous staged row; SELECT, savepoints, DDL and other tables form boundaries. Indexed updates retain per-row index maintenance, and failure or cancellation before commit rolls the transaction back.
- One `BEGIN [TRANSACTION]; ...; COMMIT;` or `ROLLBACK;` wrapper, or ordinary script as one atomic transaction. Parse entire script before changes; 1MiB and 100k-token limits. No interactive cross-call transaction state. A post-commit output error is not permission to retry blindly. Single-quoted strings with doubled quote escape, numeric, boolean TRUE/FALSE, NULL, hexadecimal `X'00ff'` BLOB.

Example:
```sql
BEGIN;
CREATE TABLE terms (id INTEGER PRIMARY KEY, word TEXT NOT NULL, meaning TEXT NOT NULL, favorite BOOLEAN);
INSERT INTO terms VALUES (1,'hello','မင်္ဂလာပါ',TRUE),(2,'water','ရေ',FALSE);
SELECT word, meaning FROM terms WHERE word LIKE 'he%' LIMIT 10;
COMMIT;
```

Current implementation extends this initial subset: restricted transactional ALTER/DROP, typed Decimal/Date/Time/Timestamp/UUID/JSON, bounded analytical queries and joins, flat AND, text/composite/partial/covering/full-text indexes, FK/DEFAULT/CHECK, explicit remote atomic batches and scoped point/range MVCC are documented below and in the current feature matrix. Unsupported syntax is rejected, not silently simulated. General expressions/predicates, arbitrary ALTER, broad joins, composite/deferred/cascading foreign keys, named parameters and reusable physical plans, full cost optimizer and general logical WAL/SQL MVCC remain incomplete. Plain execute_script rejects unbound parameters; use PreparedStatement or execute_prepared. No production SQL compatibility claim.

## Typed prepared-statement API

A single statement can be prepared once and executed repeatedly with positional `?` parameters. The lexer recognizes placeholders outside quoted strings, and execution replaces placeholder tokens with typed values, not SQL text. The parser rejects identifier substitution and multiple statements, exact parameter count is required, and input SQL and total bound values are bounded. Type mismatch and invalid non-finite numbers fail. Execution streams events and uses existing transaction handling; no reusable physical query plan or named parameters yet.

```rust
use atomdb::{relational::{RelDb, Value}, sql::PreparedStatement};
fn insert(db: &mut RelDb) -> atomdb::Result<()> {
    let stmt = PreparedStatement::prepare("INSERT INTO terms VALUES (?, ?, ?, ?)")?;
    stmt.execute(db, &[
        Value::Unsigned(1),
        Value::Text("hello' ; DELETE FROM terms".into()),
        Value::Text("မင်္ဂလာပါ".into()),
        Value::Boolean(true),
    ], |_| Ok(()))
}
```

The example value containing quotes/SQL is stored as data, not executed. This provides an injection-safe value binding API; do not build untrusted SQL identifiers or fragments through string interpolation.

Numeric unique secondary B+ indexes now supported: CREATE UNIQUE INDEX name ON table(column), DROP INDEX name, REINDEX name, EXPLAIN SELECT. SQL equality and numeric single-column comparisons (<, <=, >, >=) use indexed lookup/range when appropriate; explicit ORDER BY id on secondary range uses table scan to preserve order. See SQL_DETAILS.md. CREATE INDEX now supports nonunique numeric posting trees; see SQL_DETAILS.md. Other secondary index types added later are described in SQL_DETAILS.md.

CREATE INDEX and CREATE UNIQUE INDEX also support TEXT exact UTF-8 hash equality with actual row verification (TEXT HASH B+ EQUALITY LOOKUP plan). Text prefix LIKE remains a scan; lexical range unsupported. No normalization/collation or ordered text search implied. See SQL_DETAILS.md.

### Bounded embedded SQL analytics

Implemented streaming single-table COUNT(column), SUM, AVG, MIN/MAX, aggregate projections, single-column GROUP BY, projected-expression HAVING, grouped-key ORDER BY ASC/DESC, LIMIT and EXPLAIN with existing index paths. Scope, checked arithmetic, null rules and group memory budget: [SQL_DETAILS.md](SQL_DETAILS.md#doc-sql-analytics). New analytical AST deliberately disabled for remote TLS. This was the initial analytics checkpoint; later bounded JOIN, DISTINCT, multi-key ordering and encrypted external sort are documented below. Full analytical engine remains pending.

### Bounded indexed embedded INNER JOIN

Actual qualified-column two-table equi-join against right primary B+ ID, typed single WHERE, left.id ASC and LIMIT, bounded range batches and streamed results. See [SQL_DETAILS.md](SQL_DETAILS.md#doc-sql-join). The legacy two-table operator remains available; later expanded remote batches enforce all table ACLs and support bounded aliased joins as described below. Arbitrary/distributed joins remain pending.

### Bounded embedded ORDER BY / DISTINCT with encrypted spill

Real typed single-table ordinary projection ORDER BY (one projected column ASC/DESC) and tuple DISTINCT, bounded 4 MiB runs, authenticated ephemeral encrypted temporary spill, bounded 8-way multi-pass merge and 4 GiB temporary budget. See [SQL_DETAILS.md](SQL_DETAILS.md#doc-sql-external-sort) for semantics, threat limits, partial result rules and unsupported syntax. New sort AST remains remote-denied.

### Composite exact tuple hash index checkpoint

ATCAT006 persistent composite (2–8 ordered typed columns) unique/nonunique equality routing with exact collision-safe singleton/posting B+ trees, transactional DML and lifecycle preservation. Embedded flat typed WHERE AND (up to 16), complete-tuple planner/EXPLAIN, residual checks; remote new AND AST denied. See [SQL_DETAILS.md](SQL_DETAILS.md#doc-composite-hash-index). Composite ordered range/left-prefix, covering/partial/full-text and full optimizer pending.

### Partial numeric equality-predicate index checkpoint

ATCAT007 persistent partial single numeric UNIQUE/nonunique B+ index with exact one-column typed equality predicate. Atomic eligibility entry/removal, conservative exact WHERE implication and named lookup, complete checks and lifecycle preservation. See [SQL_DETAILS.md](SQL_DETAILS.md#doc-partial-numeric-index). Broader/compound predicates, partial range planner, text/composite partial, covering/full-text pending.

### Numeric UNIQUE covering index checkpoint

ATCAT008 typed bounded INCLUDE payloads and actual index-only equality projection, atomic same-key covered-field updates, exact payload/table integrity check, encrypted lifecycle. Uncovered projection uses regular path. See [SQL_DETAILS.md](SQL_DETAILS.md#doc-covering-numeric-index). Nonunique/composite/text or partial covering, range index-only, schema alterations and full planner pending.

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-fulltext-index) for the current persistent exact-token index, supported syntax, format compatibility and explicit limitations.

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-constraints) for persisted typed DEFAULT, scalar CHECK, engine enforcement, column-list INSERT and catalog compatibility.

For currently verified immediate unsigned foreign keys, typed DEFAULT/CHECK and column-list INSERT, see [SQL_DETAILS.md](SQL_DETAILS.md#doc-foreign-keys) and [SQL_DETAILS.md](SQL_DETAILS.md#doc-constraints). The consolidated [current feature matrix](CURRENT_FEATURE_MATRIX.md) supersedes historical subset statements.

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-schema-rename) for transactional metadata-only table and column rename, reserved historical table names, backward compatibility and explicit ACL re-provisioning on restart. See [actual tests and benchmark](TEST_REPORT_ENGINE.md#doc-schema-rename-test-report).

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-schema-add-column) for transactional append-only column migration, canonical fill/default/CHECK, preserved index/FK metadata, bounded COW rewrite and limitations. [Actual tests and benchmark](TEST_REPORT_ENGINE.md#doc-schema-add-column-test-report).

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-schema-drop) for explicit transactional DROP TABLE RESTRICT, durable identity/name history, logical counts, ACL safety, compaction and limitations. [Actual tests and benchmark](TEST_REPORT_ENGINE.md#doc-schema-drop-test-report).

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-uuid-type) for exact fixed 128-bit UUID storage, strict typed bindings, unique/nonunique equality index, ABI v2 opt-in and compatibility. [Executed tests and benchmark](TEST_REPORT_ENGINE.md#doc-uuid-type-test-report).

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-decimal-type) for 38-digit exact decimal, hash equality, precise SUM and terminating AVG, capability-negotiated C ABI and documented limits. [Actual tests and benchmark](TEST_REPORT_ENGINE.md#doc-decimal-type-test-report).

## Local transaction savepoints

Within explicit atomic BEGIN ... COMMIT/ROLLBACK scripts, SAVEPOINT name, ROLLBACK TO [SAVEPOINT] name, RELEASE [SAVEPOINT] name (bounded nested stack). Prepared/remote single statement transaction controls are rejected; any execution error still triggers full script rollback. See SQL_DETAILS.md.

Explicit remote command 17 provides an atomic prepared DML/select batch and expanded authorized SQL operators including supported analytics, join, sort, MATCH and AND. See SQL_DETAILS.md. Legacy command 16 retains its stricter single-statement policy. DDL remains local.

## မြန်မာလို အနှစ်ချုပ်

CREATE TABLE၊ INSERT/SELECT/UPDATE/DELETE၊ WHERE၊ index၊ join/aggregation နှင့် စမ်းသပ်ထားသည့် constraints/binding အပိုင်းများ ရှိသည်။ SQL standard အားလုံး၊ PostgreSQL/MySQL dialect အားလုံး ကိုက်ညီပြီးဟု မဆိုပါ။ Unsupported syntax ဖြစ်ပါက ဤစာမျက်နှာ၏ လက်ရှိထောက်ပံ့မှုကို စစ်ပြီး ကိုက်ညီသော SQL သုံးပါ။

### Real-data compatibility checkpoint

Multiple ORDER BY keys (up to eight) are accepted for non-aggregate SELECT, with mixed directions and the existing engine's documented NULL ordering. Aliased two-to-four-table INNER equijoins are supported through indexed equality routes where available, bounded to 4,096 rows and 16 MiB per intermediate/result batch. They still do not support arbitrary join predicates, outer joins, unbounded join materialization, or general aggregate joins. Expanded remote SQL authorization and snapshot dependencies resolve every referenced table before execution. The older unaliased two-table primary-ID join remains intact. Ordered descending numeric posting-index scans may stop early for nonnullable indexed `ORDER BY value DESC,id DESC LIMIT ...` queries; otherwise the ordinary bounded sorter is used.

မြန်မာ။ ORDER BY တွင် အများဆုံး column ရှစ်ခုကို ASC/DESC သီးခြားသတ်မှတ်နိုင်သည်။ Alias ပါသော table နှစ်ခုမှ လေးခုအထိ INNER JOIN သုံးနိုင်ပြီး equality index ရှိပါက အသုံးပြုသည်။ Join အလယ်အလတ် data နှင့် result အတွက် သတ်မှတ်ထားသော memory/row ကန့်သတ်ချက် ရှိသည်။ Remote query တွင် table အားလုံး၏ ခွင့်ပြုချက်ကို စစ်သည်။ NULL မပါသော numeric သို့ timestamp index နှင့် `ORDER BY value DESC,id DESC LIMIT ...` ကိုက်ညီလျှင် index နောက်ဘက်မှ လိုသလောက်သာ ဖတ်နိုင်သည်။ SQL အားလုံး PostgreSQL နှင့်တူပြီဟု မဆိုလိုပါ။

### Checked grouped count paths

For supported single-column GROUP BY with COUNT(*) and no WHERE, the native engine validates projected rows without materializing unrelated fields. Ordinary nonunique numeric posting indexes can answer matching grouped counts from authenticated index descriptors and overall table cardinality; NULL rows, ordering, offsets, limits and aggregates retain the existing SQL behavior. Other aggregate or filter shapes use established execution paths. EXPLAIN identifies the chosen route. Index build uses bounded low-cardinality streaming (up to 16 keys) and falls back to the general sorted build for higher cardinality.

မြန်မာ။ WHERE မပါသော column တစ်ခုအလိုက် GROUP BY + COUNT(*) အတွက် လိုအပ်သော field ကိုသာ ဖတ်ပြီး row တစ်ခုလုံး၏ format ကို စစ်သည်။ သင့်လျော်သော numeric nonunique index ရှိလျှင် authenticated index count metadata ကို သုံး၍ အုပ်စုအလိုက် ရလဒ်ပေးနိုင်သည်။ NULL အပါအဝင် result တိကျမှုနှင့် SQL အမိန့်များကို ထိန်းထားသည်။ Key အမျိုးအစား 16 မျိုးအထိရှိသော index ကို streaming ဖြင့် တည်ဆောက်ပြီး ပိုများလျှင် ယခင် sorted build ကို သုံးသည်။ EXPLAIN ဖြင့် သုံးသောနည်းကို ကြည့်နိုင်သည်။

Consecutive point UPDATE statements against one table within a script or authorized remote batch now coalesce catalog descriptor publication for indexed as well as unindexed tables. The private descriptor is advanced after every row and index mutation. All unique, foreign-key, partial-index, full-text and exact hash-collision checks remain sequential. Query work limits, affected events, rollback and savepoint boundaries are unchanged. This does not add a new SQL syntax or make arbitrary range UPDATE bulk execution available.

မြန်မာ။ SQL script နှင့် ခွင့်ပြုထားသော remote batch ထဲတွင် table တစ်ခုတည်း၏ ဆက်တိုက် point UPDATE များကို index ပါသည့်အခါလည်း catalog descriptor တစ်စုလျှင် တစ်ကြိမ်သာ ရေးသည်။ Row/index ပြောင်းတိုင်း transaction အတွင်း descriptor ကို မွမ်းမံပြီး unique၊ foreign key၊ partial/full-text index၊ hash collision တိကျမှုကို မူလအတိုင်း တစ်ခုချင်းစစ်သည်။ Query အလုပ်ပမာဏကန့်သတ်ချက်၊ affected events၊ rollback နှင့် savepoint များ မပြောင်းပါ။ Range UPDATE အသစ် မရသေးပါ။

Point DELETE and INSERT now also coalesce same-table contiguous statements inside a local or explicit remote batch. Different INSERT column lists and multi-row statements retain per-statement defaults, generated-ID sequence and affected counts. Immediate unique/foreign-key restrictions, index membership checks, callback failures, cancellation, work charging, read-your-writes and savepoint boundaries are maintained. Missing and repeated DELETEs preserve zero affected counts, and all-missing grouped deletes do not publish a new catalog generation. Native indexed insert_many retains one private descriptor across rows. This does not add range DELETE or bulk nonunique-index posting aggregation.

မြန်မာ။ Table တစ်ခုတည်း၏ ဆက်တိုက် point DELETE နှင့် INSERT ကို local/explicit remote batch အတွင်း catalog တစ်ကြိမ်သာပြန်ရေးသည့် စနစ်သို့ ချဲ့ထားသည်။ INSERT column မတူခြင်း၊ multi-row၊ default၊ auto ID နှင့် statement အလိုက် affected count ကို မူလအတိုင်း ထိန်းထားသည်။ Unique/foreign key၊ index စစ်ဆေးချက်၊ callback ပျက်ကွက်မှု၊ cancel၊ work budget၊ savepoint နှင့် rollback အကာအကွယ် မလျော့ထားပါ။ မရှိသော ID သို့မဟုတ် ထပ်ဖျက်သော ID တွင် affected 0 ဖြစ်ပြီး အားလုံး မရှိပါက catalog generation အသစ် မရေးပါ။


### Bounded high-cardinality group counts

Single-column GROUP BY with only COUNT(*) aggregate projections and no WHERE now spills partial counts using the existing authenticated external sorter. Ordinary low-cardinality groups retain the in-memory BTreeMap path. When the conservative 28 MiB group budget is approached, partial counts are moved into bounded 4 MiB runs; an 8-way merge combines identical typed keys with checked u64 addition. Existing 4 GiB temporary disk limit, 1 MiB encoded sort-row bound, cancellation, HAVING, grouped-key ordering, LIMIT and OFFSET apply. This is not a general aggregate spill implementation: filtered GROUP BY, SUM/AVG/MIN/MAX and other shapes still use their documented bounded paths. Results are provisional until successful completion.

မြန်မာ။ WHERE မပါသော column တစ်ခုချင်း GROUP BY နှင့် COUNT(*) အတွက် group အရေအတွက်များသည့်အခါ partial count များကို encrypt လုပ်ထားသည့် temporary disk ပေါ် ရေးပြီး key တူသောအုပ်စုများကို checked arithmetic ဖြင့် ပေါင်းသည်။ အုပ်စုနည်းလျှင် RAM ထဲတွင်သာ တွက်သည်။ 28 MiB group accounting + 4 MiB sort run၊ 4 GiB temporary disk limit နှင့် ရှိပြီးသား query cancellation ကို ထိန်းထားသည်။ ဤသည်မှာ process RAM စုစုပေါင်း၏ hard limit မဟုတ်ပါ။ WHERE ပါသော query၊ SUM/AVG/MIN/MAX တို့၏ general spill မပါသေးပါ။ HAVING၊ ORDER BY၊ LIMIT၊ OFFSET နှင့် NULL တိကျမှုကို ထိန်းထားသည်။


### Native JSON path scalar and exact-fragment functions

`SELECT JSON_VALUE(doc,'$.key'), JSON_EXTRACT(doc,'$.array[0]') FROM t` and
`WHERE JSON_VALUE(doc,'$.key') = ?` / `IS NULL` are supported for JSON columns,
with text path parameters, ordinary index residual filtering and bounded
streaming results. Exact JSON fragment equality is not JSONB structural
comparison. Path extraction in aggregate projections, expression sorting,
wildcards, mutation, containment and persistent path indexes remain unsupported.
See [JSON path details](SQL_DETAILS.md#doc-json-type).

မြန်မာ။ JSON_VALUE/JSON_EXTRACT ဖြင့် JSON column အတွင်း value ကို ထုတ်ယူပြီး
WHERE ဖြင့် ရှာနိုင်သည်။ မူရင်း JSON စာသား မပြောင်းပါ။ Path index မရှိသေးသောကြောင့်
သက်ဆိုင်ရာ ordinary index မပါလျှင် table scan ဖြစ်မည်။

### Direct remote catalog for administration clients

The single-statement remote SQL surface now supports ACL-filtered `SHOW TABLES [LIMIT n OFFSET m]` and table-authorized `DESCRIBE table`, `SHOW INDEXES FROM table`, and `SHOW CHECKS FROM table`. Pagination is applied after authorization, and no table name, identifier or row count is returned for an unauthorized table. `SHOW STATUS` is administrator-only. The read-only native remote query entry point accepts these bounded metadata reads. Foreign-key metadata and remote DDL remain intentionally denied; a scoped writer can perform established parameterized INSERT/UPDATE/DELETE and SELECT on authorized tables only. Old server builds do not implement the new catalog capability; rebuild the self-hosted server from the matching source before using an explorer.

မြန်မာ။ ကိုယ်ပိုင် ATOM DB server နှင့် တိုက်ရိုက်ချိတ်သုံးရာတွင် မိမိခွင့်ပြုထားသော table များကိုသာ မြင်နိုင်ပြီး pagination ကို permission စစ်ပြီးမှ ဆောင်ရွက်သည်။ Table schema/index/check များကိုလည်း သက်ဆိုင်ရာ permission ဖြင့်ဖတ်နိုင်သည်။ Global status ကို admin သာ မြင်နိုင်သည်။ Remote CRUD က ရပြီး DDL/foreign-key metadata ကို မဖွင့်သေးပါ။ Server အဟောင်းက catalog အသစ်မပါသေးလျှင် source အသစ်မှ ပြန် build လုပ်ရန်လိုသည်။

### Embedded atomic typed batch (optional new ABI)

The Rust `sql::execute_local_atomic_batch`, C `atomdb_sql_batch_with_types` and Python `Database.execute_atomic_batch` submit bounded statements in one native transaction. Up to 512 parsed statements and 16 MiB total bound parameter bytes; tokenizer token and text bounds still apply. All statements parsed/bound before transaction; bound values are typed, never reinterpreted as SQL source. Explicit transaction controls in the batch and identifier placeholders are rejected. Failed statement, invalid bind, or precommit callback cancellation rolls back the entire batch. A postcommit notification is not permission to repeat a resolved write. Existing local single-statement prepare, remote authorization and read-only APIs remain unchanged. No remote capability is implied by this embedded symbol.

Adjacent same-table indexed INSERT/UPDATE/DELETE statements now share one
private catalog run in local scripts/typed batches and already-authorized
remote batches. Each statement retains order, checked row semantics, affected
events, cancellation and transaction rollback. SELECT/DDL/table/savepoint
boundaries close the run. For nonunique numeric indexes on tables without FK
dependencies, an independently bounded 16,384-member overlay checks
original/current membership, stages the primary tree within the dirty
budget, and packs grouped index deltas before publishing the catalog.
Other index shapes and FK-dependent tables use the existing ordered path.
Compact fixed-size index-pair sorting uses 4 KiB–16 MiB derived from configured
read+dirty budgets, then falls back to authenticated external sorting. It
does not create plaintext spill or load an entire large database.

Large compact index pair sorts now spill authenticated blocks of packed
pairs rather than one allocated/encrypted row frame per pair. Leveled
eight-way merges retain the original 4 GiB disk limit, bounded memory,
exact order, final tag verification and no plaintext temporary files.
