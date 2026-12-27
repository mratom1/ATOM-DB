# Python developer SDK (embedded preview)

No third-party Python package is required. Use the native C ABI file built for the target OS:
```
cargo build --release --locked --lib
PYTHONPATH=sdk/python python3 app.py
```

Example (new database; existing destination is never overwritten):
```python
from getpass import getpass
from atomdb import Database, Unsigned

password = getpass("Database owner password: ").encode("utf-8")
with Database("target/release/libatomdb.so", "inventory.atomdb",
              create=True, password=password) as db:
    db.execute("CREATE TABLE items (id UNSIGNED PRIMARY KEY, name TEXT NOT NULL, qty INTEGER)")
    db.execute("INSERT INTO items VALUES (?, ?, ?)", (Unsigned(1), "မြန်မာစာ", 7))
    db.execute("UPDATE items SET qty=? WHERE id=?", (9, Unsigned(1)))
    db.execute("SELECT id, name, qty FROM items WHERE id=?", (Unsigned(1),), print)
    print(db.check())
```

The callback streams rows; do not accumulate unbounded results. Synchronous API, do not re-enter the same handle from a callback; use worker threads/queues appropriate to your app. Write errors propagate; nonzero callback interruption is handled by native engine. Supports NULL/int/unsigned/finite float/bool/text/blob base types. Explicit local typed methods also support UUID, exact Decimal, DATE, TIME, UTC TIMESTAMP and lossless JSON text. The legacy base methods retain their base type mask. Remote typed API, async and additional platform packages still need verification/implementation. Private credentials should be kept in a trusted OS key store; Python process memory is not guaranteed erased. Never embed a server-owner private key in a distributable client or web browser.

The Developer SDK wheel bundles the verified Linux x64 shared library. Install
local wheel with pip --no-index; from atomdb import connect, connect_remote,
Unsigned. connect auto-locates native binary or ATOMDB_NATIVE_LIBRARY.
Remote supports strict hybrid TLS by default and optional owner/reader key
challenge, pinned DB identity and CA/hostname. RemoteDatabase query is native
parsed read-only, execute supports account-authorized single statements.
Rows are provisional until success, callback or transport failures may leave
writes uncertain. Local query bounded, each streams with callback cancellation.

## မြန်မာလို အနှစ်ချုပ်

Python တွင် OS ကိုက်ညီသော native library နှင့် atomdb wrapper ချိတ်ပါ။ Parameter bind သုံးပြီး database handle ကို ပိတ်ပါ။ Embedded operation အတွက် internet မလိုပါ။

## Typed local SQL and bounded cache

```python
from atomdb import Database, Unsigned, TimestampMicros, DateDays, TimeMicros, JsonText
from decimal import Decimal
from uuid import UUID

with Database(None, "example.atomdb", create=True, password=b"replace-in-production") as db:
    db.configure_buffers(8*1024**2, 8*1024**2)
    db.execute("CREATE TABLE t(id UNSIGNED PRIMARY KEY, amount DECIMAL, ts TIMESTAMP, doc JSON)")
    db.execute_typed("INSERT INTO t VALUES(?,?,?,?)",
                     (Unsigned(1), Decimal("123.45"), TimestampMicros(-1), JsonText('{"a":1.00}')))
    print(db.query_typed("SELECT * FROM t"))
```

Use `each_typed(sql, params, callback)` to stream read-only results. UUID uses Python UUID objects; Decimal is exactly represented without floating point; DateDays and TimeMicros are explicit units. JsonText preserves original text bytes, not a reserialized dictionary. Typed methods negotiate the extended mask with the matching native library; old base methods reject unsupported types. Cache budgets are exclusive local only, bounded to 64 MiB each, and are not process RSS limits.

မြန်မာ။ Extended native type များကို `execute_typed`၊ `query_typed`၊ `each_typed` ဖြင့် ခေါ်နိုင်သည်။ ငွေကြေး Decimal ကို floating-point မပြောင်းဘဲ တိကျစွာ ထိန်းထားသည်။ UUID၊ နေ့စွဲ၊ အချိန်၊ UTC timestamp၊ မူရင်း JSON စာသားတို့ကို round-trip လုပ်နိုင်သည်။ Cache ကို အသုံးပြုမည့် local workload အလိုက် 64MiB အတွင်း သတ်မှတ်နိုင်သည်။ 
