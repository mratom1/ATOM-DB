# ATOM DB native record migration tools (development preview)

## Quick start

These tools call the Rust ATOM DB engine via its C ABI. Python 3.11+ and a matching native library are required. No external database engine or network service is involved in CSV/JSONL import/export. The current SDK tree or installed Python wheel must be available for `import atomdb`.

Run from the repository root with the compiled SDK on Linux:

```sh
export ATOMDB_NATIVE_LIBRARY="$PWD/target/release/libatomdb.so"
python tools/migration/records.py import jsonl \
  tools/migration/records.example.jsonl new.atomdb \
  --schema tools/migration/record_schema.example.json
python tools/migration/records.py export csv new.atomdb exported.csv \
  --schema tools/migration/record_schema.example.json --allow-plaintext-export
python tools/migration/records.py import csv exported.csv imported.atomdb \
  --schema tools/migration/record_schema.example.json
```

Each command prompts for the database password (new for import, existing for export). Use the optional `--key-file FILE` for exactly 32 independent key bytes; use `--password-file FILE` for exact password bytes without terminal input. Protect secret files using OS permissions; never distribute password files. If intentionally using an unencrypted database, use `--plaintext` (explicit opt-out). For Windows PowerShell, set `$env:ATOMDB_NATIVE_LIBRARY` to the actual matching DLL path. On macOS, use the matching dylib. Current runtime evidence is Linux only.

SQLite migration is separate: see `sqlite_to_atomdb.py` and the repository's `MIGRATION_GUIDE.md`. That tool is not used by the CSV/JSONL path.

Python integration:

```python
from records import load_schema, import_records, export_records

spec = load_schema("record_schema.example.json")
result = import_records("input.jsonl", "new.atomdb", spec, "jsonl",
                        password=b"fixture-only password")
print(result)
# The authorization to make a plaintext export is explicit.
export_records("new.atomdb", "out.csv", spec, "csv",
               password=b"fixture-only password", allow_plaintext_export=True)
```

Here `records` refers to this migration script (add its directory to your Python import path). Supply credentials securely instead of embedding the example password. With the normal Python SDK, applications can subsequently call `atomdb.connect("new.atomdb", password=...)` and perform native SQL.

## Precise schema/data contract

- Manifest: one table per operation, lowercase ASCII identifiers of 1–63 characters, first column exactly `id UNSIGNED` non-null, at least one ordinary column, explicit type and nullable Boolean per column. Existing native table columns/type/nullability must match on export. Optional ordinary single-column indexes on TEXT/INTEGER/UNSIGNED are recreated and their metadata checked after import. No inferred schemas. No implicit string/numeric coercion.
- Supported types: INTEGER (signed 64-bit), UNSIGNED (unsigned 64-bit), REAL (finite IEEE 754 double), BOOLEAN, TEXT (strict UTF-8), BLOB, NULL if nullable. IDs may arrive in arbitrary order, including 0 and u64::MAX; duplicates fail. Extended SDK types such as DECIMAL/UUID/JSON/DATE are explicitly not supported here.
- JSONL: each line is exactly one object with exactly the manifest's keys (order independent); values are typed JSON primitives. Duplicate property names, missing/extra fields, blank lines, invalid UTF-8 and nonfinite numbers fail. Numeric REAL values are parsed as finite 64-bit float; integer inputs not exactly representable as double are rejected. BLOB is a canonical base64 string; the empty string means zero bytes, null means SQL NULL. JSON numbers for unsigned 64-bit values must be read by an integer-preserving parser; a generic JavaScript Number parser may lose precision.
- CSV: UTF-8, comma, header exactly matching ordered column names, LF/CRLF, Python's strict CSV parser, double quotes and quoted multiline fields. All values use a typed representation: decimal integers, decimal/exponent finite REAL numbers, `true`/`false` only for BOOLEAN, canonical base64 for BLOB, and literal text for TEXT. The two-character sequence `\N` is NULL (not empty string); escape a leading backslash in TEXT by doubling it. For example literal text `\N` is written `\\N`. Empty TEXT and empty BLOB remain distinct from NULL. CSV export is ordered by primary ID. Export preserves data exactly; spreadsheet programs may interpret text starting with formula characters as formulas, so inspect/import as raw text with formulas disabled, not automatic evaluation.
- This is one-table record interchange, not a whole-database backup/schema dump. Unsupported schema constraints, defaults, foreign keys, generated IDs, complex indexes or triggers are not reconstructed from the source file. Manifest indexes are used only on import. Explicit source table data must conform to the provided manifest.

## Safety and limits

- Encoded CSV logical record/JSONL physical line limited to 16 MiB, raw decoded per-row data budget 8 MiB, normal insert batches up to 1,024 rows and 2 MiB (reduced for wide schemas; a single valid large row can exceed 2 MiB). This bounds the tool's in-memory record parsing/batching, not a guaranteed total process RSS or disk space. No full input/result array is loaded. Input paths must be regular files; trusted directories required. Sorted imports use keyset batch verification; unsorted imports perform individual indexed primary-ID comparisons.
- On import, batches are committed to a private new staging database only. All input is then parsed again, the closed database reopened, every typed row checked exactly (including real bit pattern), native schema and index metadata matched, native tree/index integrity validated, counts checked and source byte hashes compared. Data and directory are synced where supported; hard link publishes a complete, closed, verified destination only if it does not exist. No overwrite fallback. Don't edit the source while migrating; the two full-byte digests detect changes between reads, but cannot prevent edits after validation.
- Export streams via the SDK read-only SQL entry point under the native database handle's exclusive cooperative lock; it serializes one record at a time, syncs the staged output, parses it back and compares each typed record with a second native query, then publishes without overwriting. It does not modify source rows or indexes. Export is plaintext intentionally; `--allow-plaintext-export` is mandatory even for an unencrypted input. On Linux staged outputs and final files are user-only (0600). Don't expose plaintext files, including abandoned stages, to other users. Windows permissions depend on directory ACLs and require target validation.
- A failed import/export, parse error, duplicate primary/unique key, schema mismatch, ordinary exception or cancellation does not publish an incomplete destination. Cancel via Ctrl-C or Python `cancel=lambda:...` checked between records/batches/verification and publication; native synchronous index creation/check/sync cannot currently be interrupted mid-call. Sudden power/process termination can leave staging directories; do not reuse them blindly. A failure after publication (for example parent directory fsync failure) can leave a complete verified file. No in-place cutover, no resume, no hard-link fallback on unsupported filesystems.
- Independent security certification, power-loss testing, broader data types, cross-platform verification and connectors for PostgreSQL/MySQL/MongoDB/Parquet remain separate work. Export of very large rows beyond the declared bounds intentionally fails, rather than truncate.

## Tests and benchmark

```sh
ATOMDB_NATIVE_LIBRARY="$PWD/target/release/libatomdb.so" \
  python tools/migration/test_records.py
python tools/migration/benchmark_records.py --count 100000 \
  --library target/release/libatomdb.so --workdir /path/on/test/disk
```

The benchmark generates a synthetic fixture, performs encrypted import and native reopen/every-row verification, then plaintext CSV export and every-row roundtrip verification. It reports the input/output hashes, physical sizes, elapsed times, and process max RSS where the OS exposes it. Files live in an isolated temporary directory and are removed after normal completion. Results are workload/platform-specific; not database-wide throughput or production certification.

## မြန်မာလို အနှစ်ချုပ်

မူရင်း database ကို overwrite မလုပ်ဘဲ ဖိုင်အသစ်ထဲ ပြောင်းရွှေ့ပါ။ Record count/value/constraint များ ပြန်စစ်ပါ။


## Automatic database detection and PostgreSQL connector

`migrate.py` uses the SQLite magic header or PostgreSQL connection syntax, provides `--plan`, and dispatches to a verified native importer. PostgreSQL 15+ requires optional psycopg 3 and a trusted read-only source connection; use `--source-env ATOMDB_POSTGRES_DSN` to avoid logging credentials. Add `--profile-values` for the row-size/JSON preflight. See [the migration guide](../../MIGRATION_GUIDE.md) for the strict/explicit mapped contract. MySQL/MariaDB and MongoDB have source-specific native migration connectors; see the migration guide for their exact scope and source TLS/snapshot requirements. Tests: `ATOMDB_POSTGRES_TEST_DSN=<disposable source connection> ATOMDB_NATIVE_LIBRARY=... python tools/migration/test_postgres_migration.py -v`; never point the integration fixture tests at production. `test_auto_migrate.py` also tests header detection and actual SQLite dispatch. Reports are schema metadata and should stay private.

မြန်မာ။ `migrate.py` ဖြင့် source database အမျိုးအစား အရင် detect လုပ်ပြီး plan ထုတ်ပါ။ မူလ database မှာ data မပြင်ဘဲ supported schema/indices ကို native ဖိုင်ထဲ တည်ဆောက်သည်။ မကိုက်ညီသော semantic များကို report ပြပြီး explicit mapped mode သာ သုံးနိုင်သည်။ Test DSN ကို production database မသုံးရ။


The same `migrate.py` command recognizes and dispatches MySQL/MariaDB and MongoDB connections. Source-specific tests are `test_mysql_migration.py` (disposable, initially empty `migration_fixture` loopback server) and `test_mongodb_migration.py` (disposable loopback MongoDB 5+ replica set). MySQL/MariaDB preserves native mapped scalars and supported constraints; MongoDB preserves exact BSON bytes and IDs, not native MongoDB query semantics. Tests require explicit fixture DSNs; never point them to production.

မြန်မာ။ MySQL/MariaDB နှင့် MongoDB ကို common migration entry point က detect လုပ်ပြီး သက်ဆိုင်ရာ connector ဖြင့် ပြောင်းပေးနိုင်သည်။ MongoDB query/index/validator semantics မပြည့်စုံသေးသောကြောင့် explicit mapped mode သုံးရန်လိုသည်။ Test fixture များကို live database မှာ မသုံးပါနှင့်။

## Authenticated resumable JSONL snapshot import (opt-in)

This Unix-only path uses the existing encrypted native ATOM DB engine. It
does not change the storage format or the ordinary migration tools. It
requires immutable UTF-8 JSON Lines plus an explicit validated schema,
a private stage directory on the destination filesystem, and an independent
32-byte secret checkpoint authentication key.

```sh
# Use private files, independently backed up. Do not reuse the DB password,
# DB key file or any TLS/account key for the checkpoint authentication key.
umask 077
openssl rand -out /secure/import-checkpoint.key 32
python tools/migration/resumable_jsonl.py source.jsonl new.atomdb \
  --schema schema.json --stage-dir .import-stage \
  --anchor /trusted-independent-storage/import.anchor \
  --checkpoint-key-file /secure/import-checkpoint.key \
  --password-file /secure/database.password
# After interruption: identical arguments plus --resume.
```

The native SQL transaction atomically inserts a bounded batch and updates
the encrypted checkpoint table. HMAC-SHA-256 binds the snapshot file digest
and length, canonical schema, import identity, destination and staging
identity, batch sequence, random attempt ID, committed byte offset and row
count, raw batch digest, cumulative typed output digest, prior tag, order
state and phase. External anchor replacement uses fsync and directory fsync.
A crash after native commit but before anchor publication permits exactly
one authenticated immediate successor; earlier, divergent, missing and
unexpected multi-step checkpoints fail closed. Do not roll the external
anchor back with the staging file. True hostile-storage rollback protection
requires independently retained monotonic custody (not a second file on
the same compromised filesystem); the local-file interface alone is not a
remote monotonic service. New source-built SDKs bind the actual committed native header generation
through the C ABI and verify it before/after each atomic commit. A checkpoint
with this field cannot fall back to an SDK lacking the generation symbol.
Older checkpoints retain their original scope and bind the new generation
on the next commit when using the updated SDK. This is a native COW header
generation, not a logical WAL LSN.

On restart the source snapshot is hashed again; reading resumes at its
committed byte boundary, not by reinserting preceding rows. Publication is
no-clobber only, after exact typed verification, schema/index checks and
native integrity checks. The checkpoint table is dropped before publishing;
the internal reserved table name is retired in the native catalog and not
available to user schemas. After a crash following DROP, the importer
re-verifies the final data against the independently authenticated state
before publishing. A crash after publication can leave the private
old stage hard link: do not reuse it; inspect the already-verified
destination and remove only the importer-owned stage link. Successful
publication unlinks the stage data name; the anchor remains for evidence.
No blanket deletion of stage or original data is performed.

This resume boundary supports JSONL base ABI types. Updated source-built
native SDKs use the optional embedded typed atomic batch ABI, up to the
existing 8 MiB decoded row bound and a 12 MiB batch value budget. Older
SDKs retain the conservative 768 KiB atomic SQL script compatibility path.
Rows over that legacy bound require the updated native SDK or ordinary
import. Raw source bytes are hashed immediately instead of retained in
batch arrays; additional 32 MiB raw work per batch is enforced. Ordered input uses bounded ordered
streaming verification; arbitrary order uses exact primary-key reads.
Existing CSV/JSON/Parquet and live SQLite/PostgreSQL/MySQL/MongoDB connectors
remain unchanged; remote snapshots must be persisted consistently before
resume across process failure becomes possible. Updated native SDKs bind typed values without constructing SQL literals;
the old compatibility path uses the engine's bounded tokenizer, strict
typed converter and doubled quote escaping. No arbitrary SQL from the
source is executed. Broader online source snapshot custody, authenticated
physical generation, independently monotonic anchor service and billion-row
resume are still separate engineering gates.

Verification:
```sh
ATOMDB_NATIVE_LIBRARY="$PWD/target/release/libatomdb.so" python tools/migration/test_resumable_jsonl.py -v
ATOMDB_NATIVE_LIBRARY="$PWD/target/release/libatomdb.so" python tools/migration/benchmark_resumable_jsonl.py --records 1000000 --scratch /owned/scratch
```

မြန်မာ။ မူရင်း source file တစ်ခုလုံး၏ SHA-256 နှင့် schema ကို
သီးခြား key ဖြင့် authenticate လုပ်သည့် checkpoint တွင် bind ထားသည်။
Batch data နှင့် checkpoint update တို့ကို ATOM DB transaction တစ်ခုတည်းဖြင့်
commit လုပ်သည်။ ရုတ်တရက် process ပိတ်သွားသည့်အခါ နောက်ဆုံးမှန်ကန်သော
byte offset မှသာ ပြန်ဆက်သည်။ Source ပြောင်းခြင်း၊ checkpoint အဟောင်း
ပြန်ထည့်ခြင်း၊ key မှားခြင်း၊ data တန်ဖိုးပြောင်းခြင်းတို့ကို ပယ်သည်။
Import အပြီး exact typed rows နှင့် indexes/integrity ပြန်စစ်ပြီးမှ final
database ကို ထုတ်ပေးသည်။ လက်ရှိ JSONL snapshot အတွက်သာ ဖြစ်ပြီး live DB
connector များကို process ပြတ်သွားပြီး တိုက်ရိုက် resume လုပ်နိုင်သည်ဟု
မဆိုလိုပါ။ Anchor ကို staging file နှင့်အတူ ပြန်လှည့်၍ မရအောင် သီးခြား
ယုံကြည်ရသည့် monotonic storage တွင် သိမ်းထားရန်လိုသည်။

### Strict multi-table immutable SQLite snapshot resume

With the updated native typed atomic batch ABI, the migration dispatcher can
resume a strict multi-table SQLite snapshot. The optional snapshot command
uses SQLite's read-only consistent backup interface, verifies the captured
file and publishes it without overwriting. The plaintext snapshot is an
explicit user-owned intermediate: keep it in a protected directory on an
encrypted filesystem, and use the separately secured password/checkpoint key.
Do not point immutable mode directly at a live WAL database.

```sh
umask 077
python tools/migration/resumable_sqlite.py snapshot live.sqlite source.snapshot.sqlite --allow-plaintext-snapshot
python tools/migration/migrate.py --source-file source.snapshot.sqlite \
  --destination converted.atomdb --password-file /secure/atomdb.password \
  --report conversion.json --immutable-snapshot \
  --resume-stage-dir .sqlite-stage --resume-anchor /trusted/convert.anchor \
  --checkpoint-key-file /secure/import-checkpoint.key
# After interruption, same import parameters plus --resume.
```

Every checkpoint binds the whole immutable SQLite file SHA-256 and size,
validated schema/index mapping, import identity, committed table ordinal,
per-table row count, keyset cursor, batch digest, typed output digest, sequence,
attempt and predecessor tag. Rows and the checkpoint commit in a single
native typed batch. Index construction and table advancement are likewise
atomic. Exactly one authenticated successor can repair an interrupted
external anchor advance. All tables, index metadata, native integrity and
typed values are rechecked before publishing. Original live rows are unchanged;
if the original SQLite file changes later, the completed snapshot still
defines the input. Live SQLite transactions cannot be resumed across process
death without a persistent immutable snapshot.

Currently strict schema only (single nonnegative integer ID, supported base
types, compatible indexes, maximum 128 tables); not mapped composite/negative
IDs, views, triggers or unsupported constraints. Source snapshots with WAL or
journal sidecars are refused. Bound typed API required. PostgreSQL/MySQL/
MongoDB source-specific persistent snapshot export and crash resume remain
separate work; ordinary nonresumable connectors are unchanged.

မြန်မာ။ SQLite live database ကို မပြင်ဘဲ consistent backup snapshot ထုတ်ပြီး
ပိုင်ရှင်၏ အကာအကွယ်ရှိသော storage တွင်ထားနိုင်သည်။ Native ATOM DB သို့
table များနှင့် index များကို checkpoint ပါသော transaction ဖြင့် ဆက်သွင်းသည်။
Process ပြတ်လျှင် နောက်ဆုံး commit ဖြစ်ထားသော table နှင့် primary ID မှ
ဆက်သွင်းနိုင်သည်။ Source snapshot ပြောင်းလဲမှု၊ checkpoint rollback၊
wrong key တို့ ပယ်ထားသည်။ Unsupported schema ကို လွဲမှားစွာ ပြောင်းမပေးပါ။

Verify: `ATOMDB_NATIVE_LIBRARY="$PWD/target/release/libatomdb.so" python tools/migration/test_resumable_sqlite.py -v`.
Actual source-built integration: 8 passed, 0 failed, 0 skipped (including native generation fence), including
real live WAL backup, original mutations after the backup, four abrupt
subprocess boundaries, rollback of a valid earlier staging file, wrong key/
changed snapshot, indexed exact rows and unified CLI.
