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
