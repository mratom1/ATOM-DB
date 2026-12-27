# Migration and deployment guide — development preview

ATOM DB is an independent engine, not SQLite or any other database underneath.

## How to deploy

- Mobile/desktop: embedded Rust/native C ABI, Dart FFI, Android JNI, and Python ctypes. Local encrypted file, password/optional external key, no server/account required. Windows Studio is a verified preview. Other platforms require their matching native binary and runtime tests.
- App backend/website: ATOM DB server on a trusted server host. Use TLS verified certificate and hostname; keep private credentials on the backend, not browser JavaScript/mobile bundles. Backend applies user authentication and scoped ACLs; current Rust CLI/client supports bounded raw or typed relational SQL. `server-pq` is explicit strict hybrid TLS build. No live hosted service or web-facing gateway is supplied by this migration tool.
- Distributed mode and remote Python/JS SDK are not production-ready. A website's browser must communicate with an authorized backend rather than receive database-owner secrets.

## SQLite import (implemented, scoped)

Requirements: Python 3.11+, a matching native atomdb DLL/so/dylib from this repo. On Linux:
```
cargo build --release --locked --lib
python tools/migration/sqlite_to_atomdb.py source.sqlite --plan
python tools/migration/sqlite_to_atomdb.py source.sqlite migrated.atomdb --library target/release/libatomdb.so
```
Password prompted; optional `--key-file` of exactly 32 bytes. `--plaintext` explicitly opts out, not appropriate for sensitive data. Windows use the matching compiled atomdb.dll. Tests:
```
ATOMDB_NATIVE_LIBRARY="$PWD/target/release/libatomdb.so" python tools/migration/test_sqlite_migration.py
```

The plan command inspects schema only, does not verify every row. Migration reads a consistent SQLite snapshot in read-only mode, never modifies source records, creates a private new staging database, copies parameterized batches, preserves supported columns, NULLs, and single-column binary-collation indexes (integer/text), verifies every row against source, checks all native indexes/data, closes/reopens, checks again, then publishes via a same-filesystem no-clobber link. Source remains available until application cutover is separately approved. If unsupported or malformed rows appear, the new database is not published. No automatic cutover. Interrupted runs must be restarted; stage cleanup on normal failure; hard crash may leave temporary stage and require human inspection. Source SQLite reader may use ordinary WAL shared-memory locking. Do not copy a live SQLite file without its WAL outside SQLite's own snapshot mechanisms.

Current strict subset: simple unquoted ASCII identifiers, first column `id INTEGER PRIMARY KEY` (nonnegative), INTEGER/REAL/TEXT/BLOB and NULL/NOT NULL, ordinary single-column binary INTEGER/TEXT indexes, no generated columns, defaults, triggers, views, FK, CHECK, composite/expression/partial indexes, dynamic incompatible storage types, or non-id/signed keys. Reject unsupported rather than discard semantics. ATOM DB normalizes identifiers. Per-row native maximum 16 MiB and up to 1024-row/2 MiB ordinary batches, further restricted by SQL token/parameter budgets. One unusually large row remains capped. Password bytes in Python process memory are not guaranteed erased. Destination FS must support exclusive hard-link publication. An error after link publication but directory fsync failure may still leave a complete verified destination; inspect it rather than overwrite.

## Roadmap

Support richer SQLite schema mapping through explicit migration reports before copying. PostgreSQL/MySQL use their own read-only connectors, stable snapshots and typed schema mapping; MongoDB requires explicit collection/document mapping. CSV/JSONL/Parquet and SQL dump tools need bounded streaming, conversion diagnostics, schema/index recreation, cancellation and integrity verification. No source driver should become ATOM DB storage. Studio import wizard should show plan and unresolved mappings, progress and verified cutover only; no fake universal migration checkbox.

## မြန်မာလို အနှစ်ချုပ်

အခြား database မှ ပြောင်းရွှေ့မီ မူရင်းကို backup ယူထားပါ။ Export/import သို့မဟုတ် ထောက်ပံ့ထားသော migration tool ဖြင့် ATOM DB ဖိုင်အသစ်ထဲ ထည့်ပြီး row count၊ Unicode၊ type၊ key နှင့် constraints ကို ပြန်စစ်ပါ။ အောင်ပြီးမှ app connection ပြောင်းပါ။ SQLite migration အချို့ ရှိသော်လည်း MySQL၊ PostgreSQL၊ MongoDB၊ Parquet အပြည့်အစုံကို မပြီးသေးပါ။

## မြန်မာဘာသာဖြင့် လက်တွေ့ migration အသေးစိတ်

SQLite ပြောင်းမည့်အခါ source schema ကို `--plan` ဖြင့် read-only စစ်ပါ။ SQLite table/column အမည်၊ primary id၊ type၊ NULL/NOT NULL နှင့် index များ အားလုံး supported subset ထဲဝင်မှ ဆက်ပါ။ Plan အောင်ခြင်းသည် data အားလုံးမှန်သည်ဟု မဆိုပါ။ Source ဖွင့်နေစဉ် SQLite ၏ snapshot API မှ stable snapshot ယူရသည်။ Live file ကို WAL မပါဘဲ ကူးယူခြင်း မပြုပါနှင့်။

```sh
cargo build --release --locked --lib
python tools/migration/sqlite_to_atomdb.py source.sqlite --plan
python tools/migration/sqlite_to_atomdb.py source.sqlite migrated.atomdb --library target/release/libatomdb.so
```

Tool သည် source ကို read-only ဖွင့်၍ typed parameter ဖြင့် bounded batches ထည့်သည်။ Unicode၊ ID နှင့် column values အားလုံးကို မူရင်းနှင့် တိုက်စစ်ပြီး database ကို ပိတ်ဖွင့်သည့်အခါလည်း exact results စစ်သည်။ Malformed/unsupported schema or rows တွေ့လျှင် destination publish မလုပ်ပါ။ Source ကို မပြောင်းဖျက်ပါ။ Password နှင့် optional external key file ပေး၍ encrypted storage ဖန်တီးနိုင်သည်။ Unsupported schema (complex primary key၊ generated columns၊ triggers၊ views၊ composite/partial indexes စသည်) ကို တိတ်တဆိတ် အချက်အလက်ဖြုတ်ပြီး import မလုပ်ပါ။

CSV/JSONL အတွက် typed schema JSON ကို အရင်သတ်မှတ်ပါ။ UTF-8 strings၊ integer/unsigned၊ finite REAL၊ BOOLEAN၊ BLOB နှင့် NULL mapping များကို tools/migration/README.md ရှိ contract အတိုင်း ပြုလုပ်ရမည်။ CLI ထဲတွင် `records.py import jsonl SOURCE NEW.atomdb --schema SCHEMA.json` သို့ `import csv` သုံးနိုင်သည်။ `export` လုပ်ရာတွင် plaintext ဖြစ်မည့် output ကို explicit `--allow-plaintext-export` ဖြင့် ခွင့်ပြုရသည်။ Destination မူရင်းရှိပြီးသားဆို overwrite မလုပ်ပါ။ DECIMAL/UUID/JSON/DATE စသည့် extended types မပါသေးပါ။ Streaming ဖြင့် row-by-row တိုက်စစ်ပေးသော်လည်း multiple-table/FK mapping၊ direct MySQL/PostgreSQL/MongoDB connectors နှင့် Parquet မပြည့်စုံသေးပါ။

Migration အပြီး Developer ကိုယ်တိုင် app connection၊ backup/restore၊ actual CRUD၊ Unicode၊ existing queries နှင့် constraints verification လုပ်ပြီးမှ cutover လုပ်ပါ။ Database server name ပြောင်းရုံဖြင့် SQL dialect အားလုံး အလိုအလျောက်အဆင်ပြေမည် မဟုတ်ပါ။ Original source ကို verified backup နဲ့ ဆက်သိမ်းထားသင့်သည်။

### JSON array and optional typed Parquet
Bounded JSON-array parsing supports streaming even a large single line; optional PyArrow 25.0.1 Parquet reader/writer uses explicit base scalar schema, bounded row groups/batches and exact row verification. The input is treated as trusted migration data, not a claim of hardened hostile Parquet parsing. Exporting encrypted data to plaintext requires explicit consent/flag. New-file-only publication; existing source and destination are not overwritten. Merged migration suite 17 tests passed.

မြန်မာ။ JSON array နှင့် Parquet ကို schema သတ်မှတ်ပြီး streaming ဖြင့် import/export လုပ်နိုင်သည်။ မူလ data မပြောင်းဘဲ အသစ်ဖိုင်စစ်ပြီးမှ ထုတ်ပေးသည်။ Encrypted database မှ plaintext export ကို အတိအလင်း ခွင့်ပြုရမည်။ တခြား database server တစ်ခုလုံးအလိုအလျောက် ရွှေ့ပြောင်းနိုင်သည်ဟု မဆိုလိုပါ။

### Explicit mapped SQLite data-only import and sorted bulk SDK

For existing rowid tables outside the strict SQLite schema subset, first run `python tools/migration/sqlite_mapped_import.py SOURCE --plan`. The independent data-only tool additionally requires `--data-only --library NATIVE_LIB --report REPORT.json --password-file PASSWORD_FILE` and an absent destination path. It maps source SQLite rowids and ordinary scalar columns, normalizes identifiers with a mapping report, and verifies all values from the same read-only source snapshot after reopening the encrypted native file. Nonfinite SQLite REAL columns are explicitly mapped to big-endian IEEE-754 binary64 BLOBs (whole column, lossless bits, **not numeric query semantics**). Optional `--recreate-indexes` explicitly attempts ordinary compatible binary ascending scalar indexes; composite/text indices provide exact equality rather than source B-tree ordering. Each mapped or unmapped index is reported. Constraints, views, triggers and application SQL still require review before cutover. Generated/virtual/without-rowid tables and incompatible storage classes fail rather than silently drop values.

The local C ABI `atomdb_bulk_insert_sorted` and Python `db.bulk_insert_sorted(table, rows)` accept a streaming iterator of `(unsigned_id, *columns)` into an empty unindexed table, in ascending unique ID order. Invalid values, source cancellation, duplicate or out-of-order ID roll back the transaction. The Python SDK supports base scalars and explicit `TimestampMicros` for the bulk API. Matching native library required. This does not provide remote bulk import, general online append to indexed tables, or automatic schema conversion.

မြန်မာ။ မူရင်း SQLite table တွင် `id INTEGER PRIMARY KEY` မရှိသည့် data များကို data-only migration တွင် rowid နှင့် column mapping report အသုံးပြု၍ ပြောင်းနိုင်သည်။ မူရင်း database ကို read-only ဖွင့်ထားပြီး အသစ် encrypted ATOM DB ပိတ်ဖွင့်၍ တန်ဖိုးတိုင်း တိုက်စစ်သည်။ Infinity ပါသော REAL column ကို IEEE-754 bits BLOB အဖြစ် မူရင်းတိကျစွာ ထိန်းထားသည်။ အဆိုပါ column ကို သာမန် numeric query တွင် သုံး၍မရကြောင်း report ပြသည်။ Index/constraint/trigger/view များကို ပြည့်စုံစွာ auto ပြောင်းပေးခြင်း မဟုတ်ပါ။ Bulk SDK က empty table ထဲ sorted unique ID ဖြင့် stream ထည့်နိုင်ပြီး အမှားဖြစ်လျှင် transaction rollback လုပ်သည်။
