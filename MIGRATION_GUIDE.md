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

Support richer SQLite schema mapping through explicit migration reports before copying. PostgreSQL, MySQL/MariaDB and MongoDB now have source-specific scoped connectors (see below). CSV/JSONL/Parquet and SQL dump tools need bounded streaming, conversion diagnostics, schema/index recreation, cancellation and integrity verification. No source driver should become ATOM DB storage. Studio import wizard should show plan and unresolved mappings, progress and verified cutover only; no fake universal migration checkbox.

## မြန်မာလို အနှစ်ချုပ်

အခြား database မှ ပြောင်းရွှေ့မီ မူရင်းကို backup ယူထားပါ။ Export/import သို့မဟုတ် ထောက်ပံ့ထားသော migration tool ဖြင့် ATOM DB ဖိုင်အသစ်ထဲ ထည့်ပြီး row count၊ Unicode၊ type၊ key နှင့် constraints ကို ပြန်စစ်ပါ။ အောင်ပြီးမှ app connection ပြောင်းပါ။ SQLite၊ PostgreSQL၊ MySQL/MariaDB၊ MongoDB နှင့် Parquet အတွက် သတ်မှတ်ထားသော migration scope ရှိသည်။ Source dialect အားလုံးနှင့် application behavior အပြည့်အစုံ မတူသေးပါ။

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

The local C ABI `atomdb_bulk_insert_sorted` and Python `db.bulk_insert_sorted(table, rows)` accept a streaming iterator of `(unsigned_id, *columns)` into an empty unindexed table, in ascending unique ID order. Invalid values, source cancellation, duplicate or out-of-order ID roll back the transaction. The Python SDK supports base scalars and explicit `TimestampMicros` by default; `typed=True` negotiates UUID, Decimal, DateDays, TimeMicros and JsonText. Matching native library required. This does not provide remote bulk import, general online append to indexed tables, or automatic schema conversion.

မြန်မာ။ မူရင်း SQLite table တွင် `id INTEGER PRIMARY KEY` မရှိသည့် data များကို data-only migration တွင် rowid နှင့် column mapping report အသုံးပြု၍ ပြောင်းနိုင်သည်။ မူရင်း database ကို read-only ဖွင့်ထားပြီး အသစ် encrypted ATOM DB ပိတ်ဖွင့်၍ တန်ဖိုးတိုင်း တိုက်စစ်သည်။ Infinity ပါသော REAL column ကို IEEE-754 bits BLOB အဖြစ် မူရင်းတိကျစွာ ထိန်းထားသည်။ အဆိုပါ column ကို သာမန် numeric query တွင် သုံး၍မရကြောင်း report ပြသည်။ Index/constraint/trigger/view များကို ပြည့်စုံစွာ auto ပြောင်းပေးခြင်း မဟုတ်ပါ။ Bulk SDK က empty table ထဲ sorted unique ID ဖြင့် stream ထည့်နိုင်ပြီး အမှားဖြစ်လျှင် transaction rollback လုပ်သည်။


### Automatic SQLite/PostgreSQL migration entry point (development preview)

Use the same source detector for a SQLite file (header, not extension) or a PostgreSQL 15+ connection; it performs schema inspection before copying. Store the DSN in an environment variable, not command-line arguments or source control. Install the optional PostgreSQL driver in your own environment (Python 3.11+, psycopg 3).

```sh
python tools/migration/migrate.py --source-file source.db --plan
# Set ATOMDB_POSTGRES_DSN securely in your environment first.
python tools/migration/migrate.py --source-env ATOMDB_POSTGRES_DSN --plan --profile-values
python tools/migration/migrate.py --source-env ATOMDB_POSTGRES_DSN --destination migrated.atomdb --password-file password.bin --report migration.json --library target/release/libatomdb.so
```

The PostgreSQL connector uses a read-only repeatable-read snapshot on one connection, enumerates ordinary tables, columns, constraints, primary keys, indexes, types, defaults, triggers and views/sequences/partitions. It creates native encrypted tables in dependency order with supported scalar types, single immediate RESTRICT foreign keys to native IDs, simple constant defaults and scalar CHECKs, then streams source rows into native typed bulk storage. It reconstructs eligible ordinary indexes and verifies ALL mapped values and native integrity after reopening before no-clobber publication. A source row-size preflight and bounded fetch batches reject oversized rows rather than skip them. PostgreSQL source is never modified. Unsupported schema/source semantics (for example expression/GIN/partial indexes, complex/default expressions, unsupported FK actions, generated data, nonnative key layout or JSONB structural/path queries) are listed, not silently discarded. Strict import refuses known unresolved mappings. Review the report, then explicitly use `--allow-mapped` only if the documented projection is acceptable. A large PostgreSQL JSON value may be mapped to canonical text if it exceeds the native 1 MiB JSON field bound. The engine is not a PostgreSQL-compatible wire server, source SQL/application cutover is not verified by row equality, and source signed IDs and native unsigned IDs have different future write domains. MySQL/MariaDB and MongoDB URI types now dispatch to the source-specific connectors described below. No credential or source row is printed by the tool. The report contains source schema metadata; protect it like the database schema.

မြန်မာ။ SQLite ဖိုင်ကို extension မဟုတ်ဘဲ ဖိုင် header ဖြင့်၊ PostgreSQL ကို connection string ဖြင့် အလိုအလျောက် သိနိုင်သည်။ မပြောင်းမီ `--plan --profile-values` သုံး၍ table၊ column၊ primary key၊ index၊ default၊ CHECK၊ FK နှင့် unsupported object များကို စစ်ပါ။ PostgreSQL မူရင်းကို read-only snapshot ဖြင့် ဖတ်ပြီး native ATOM DB encrypted file အသစ်ကို တည်ဆောက်သည်။ မူရင်း column တန်ဖိုးတိုင်းကို ပိတ်ဖွင့်ပြီး တိုက်စစ်သည်။ UUID၊ Decimal၊ Date၊ Time၊ Timestamp နှင့် JSON ကို typed bulk ဖြင့် သယ်ယူနိုင်သည်။ အလုပ်မလုပ်သေးသော JSONB path/structural comparison၊ expression/GIN/partial index၊ computed default၊ complex FK စသည်တို့ကို report မှာ ဖော်ပြသည်။ `--allow-mapped` ကို မကိုက်ညီသော အချက်များကို နားလည်လက်ခံမှ သုံးရမည်။ Database အသစ် ရေးပြီးတာနဲ့ source app SQL အားလုံး လုံးဝတူညီသည်ဟု မဆိုလိုပါ။ မူရင်းဖိုင်ကို မဖျက်ပါ။


### MySQL/MariaDB and MongoDB source auto-detection

The unified entry point also recognizes `mysql://`, `mariadb://`, `mongodb://` and `mongodb+srv://` connection schemes. Install optional source drivers (`pymysql`, `pymongo`, and for MySQL authentication the optional cryptography dependency). Put the connection string in an environment variable; do not paste credentials into commands, source control or reports.

```sh
python tools/migration/migrate.py --source-env ATOMDB_SOURCE_DSN --plan --profile-values
python tools/migration/migrate.py --source-env ATOMDB_SOURCE_DSN --destination migrated.atomdb --password-file password.bin --report migration.json --library target/release/libatomdb.so --allow-mapped
```

* MySQL/MariaDB: ordinary InnoDB tables, a single read-only repeatable-read consistent snapshot, native typed row transfer, supported index/constraint reconstruction, no-clobber encrypted publication after exact reopen verification. Non-InnoDB data, unrepresentable source types/rows and catalog changes fail closed. Unsupported collation, generated/default expression, auto-increment sequences, cascade/composite foreign key, expression/prefix index and other semantics are reported. MariaDB JSON alias and native typed values are explicitly detected. Remote connections require authenticated TLS; `?local_plaintext=1` is explicit loopback-only for trusted local fixture use. MariaDB 11.8.9 locally; GitHub CI verified MariaDB 11.8.10 and Oracle MySQL 8.4.13, 6 actual tests passed per server and one TLS-downgrade case explicitly skipped because the fixture advertises TLS (the no-TLS MariaDB local fixture passed that case).
* MongoDB: MongoDB 5+ identified replica-set snapshot only (not standalone/sharded/capped/time-series). Discover collections/options/indexes/validators/views. Exact original BSON bytes and original BSON ID preserved in encrypted native BLOB-backed main/overflow tables, with a collision-checked native equality lookup. Large BSON documents up to the source 16 MiB bound are split into bounded native rows without losing bytes. Read with `mongodb_to_atomdb.read_document` or `read_by_exact_bson_id`. This is an explicit mapped document transfer, not MongoDB query-engine compatibility; BSON paths, validators, secondary/TTL indexes, views and application query semantics are not recreated automatically. Source DDL must be quiescent; source catalog rechecked before publication. Remote TLS certificate/hostname verification is required. `--allow-plaintext-loopback` is for an explicit literal loopback directConnection fixture only. MongoDB 7.0.50 real replica-set tests verified snapshot under concurrent source modification.
* PostgreSQL: remote DSNs need `sslmode=verify-full`; local sockets/loopback are the scoped exception. Exact single-column numeric partial equality indexes and compatible unique numeric INCLUDE indexes are recognized; nondeferrable NO ACTION foreign keys may map to the stronger native immediate RESTRICT enforcement with a compatibility note.

All connectors are migration clients; other database engines never become a storage dependency for ATOM DB. `--allow-mapped` is explicit because compatibility gaps matter. No source records are silently discarded. Inspect reports, verify target data and exercise the destination application's queries before cutover. An automatic server/dialect replacement is not claimed.

မြန်မာ။ အခြား DB connection string အမျိုးအစားကို Auto Detect လုပ်ပေးနိုင်ပြီ။ MySQL/MariaDB မှာ InnoDB table၊ column type၊ relationship၊ index နှင့် constraint တို့ကို တတ်နိုင်သမျှ native ATOM DB အဖြစ် တည်ဆောက်သည်။ ရှိပြီးသား source ကို မပြင်ဘဲ snapshot တစ်ခုထဲတွင် import နှင့် exact verify လုပ်သည်။ MongoDB မှာ collection document ကို BSON မူရင်း byte အတိုင်း ထိန်းထားပြီး ကြီးသော document များကို အပိုင်းခွဲ၍ native ဖိုင်ထဲ သိမ်းသည်။ BSON ID ဖြင့် ပြန်ရှာနိုင်သော်လည်း MongoDB query/secondary index/validator အားလုံး၏ လုပ်ဆောင်ချက် မပါသေးပါ။ Remote connection တွင် TLS certificate အစစ်မှန် စစ်ရမည်။ မကိုက်ညီသော အပိုင်းများကို report မှာ ပြပြီး အသိအမှတ်ပြုမှ mapped migration လုပ်နိုင်သည်။ မူလ DB ကို auto ပြောင်းဖျက်ခြင်း မပြုပါ။
