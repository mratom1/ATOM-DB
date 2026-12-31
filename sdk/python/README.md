# Python developer SDK (0.4.2 stable embedded SDK)

> **Published stable SDK 0.4.2** — [GitHub release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2), [npm](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2), [PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/). Exact tested source `616673b`; eight native targets and Chromium/Firefox offline browser packages verified. Authenticated adaptive PQ compression is explicit opt-in for new PQ-only databases; old readers reject the new format at OPEN. Server/physical-device/other browser certification is separate.

**Documentation correction:** the immutable 0.4.2 registry archives were built before final publication, so their bundled README may still contain the older candidate/0.4.1 wording. The actual package version, source, binaries and verified hashes are 0.4.2. Use this current GitHub guide for the correct install instructions; published archive bytes are intentionally unchanged.

Install the public embedded SDK with `python -m pip install atomdb-sdk==0.4.2`, or use the [six verified offline wheels](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2). [Actual public wheel and install checks](https://github.com/mratom1/ATOM-DB/actions/runs/52893853402) passed. The six OS/CPU-native packages include mandatory PQ and optional adaptive compression.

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

A verified platform Developer SDK wheel bundles its matching native library. Install
local wheel with pip --no-index; from atomdb import connect, connect_remote,
Unsigned. connect auto-locates native binary or ATOMDB_NATIVE_LIBRARY.
The published wheel is embedded-only and rejects remote access; separate source builds support strict hybrid TLS and optional owner/reader key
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

## Direct local primary-key lookup

```python
row = db.get("items", 1)        # (Unsigned(1), "မြန်မာစာ", 9)
missing = db.get("items", 999)  # None
# Extended typed columns: db.get("typed_table", 1, typed=True)
```

`get` returns the full row, primary ID first, or `None` for a missing row. An unknown/invalid table, invalid ID, unnegotiated type, closed handle, or corrupt database raises `AtomError`. It reads a local relational handle only (including supported local managed handles). For remote use the existing parameterized, authorized SQL API. Older native libraries keep their existing SQL API; the new method explicitly reports a missing native symbol. For large repeated read workloads, the existing `db.configure_buffers(32*1024**2, 8*1024**2)` explicitly selects a 32 MiB logical read-cache budget and 8 MiB staging budget; it is not a total process RAM guarantee. Measure the workload before increasing these budgets.

မြန်မာ။ Local relational DB မှ ID ဖြင့် row တစ်ခု အမြန်ဖတ်ရန် `db.get("items", 1)` အသုံးပြုနိုင်သည်။ ID ပါဝင်သော tuple ပြန်ရပြီး row မရှိလျှင် None ဖြစ်သည်။ Table မရှိခြင်း၊ type မကိုက်ခြင်း၊ handle ပိတ်ထားခြင်းတို့ကို error ပြန်ပေးသည်။ Extended type များအတွက် typed=True သုံးပါ။ Remote တွင် ရှိပြီးသား permission စစ်သော SQL API သုံးရမည်။ Cache ကို လိုအပ်မှသာ explicit configure လုပ်ပါ။


### Extended typed sorted bulk

`Database.bulk_insert_sorted(table, rows, typed=True)` streams strictly increasing unique unsigned IDs into an empty unindexed table and explicitly negotiates UUID, Decimal, DateDays, TimeMicros, TimestampMicros and JsonText. Default mode is unchanged for base types and explicit TimestampMicros; other extended types require opt-in. Malformed values, cancellation or ordering failure roll back the entire bulk operation. All validation, row bounds and transaction guarantees are enforced by the native engine.

မြန်မာ။ `typed=True` သုံးပြီး UUID၊ Decimal၊ Date/Time၊ Timestamp၊ JSON တို့ကို အများအပြား streaming ဖြင့် ထည့်နိုင်သည်။ ID တက်စဉ်၊ empty unindexed table လိုအပ်ပြီး မှားယွင်းလျှင် အကုန် rollback လုပ်သည်။

## Platform wheel (published native embedded SDK)

Install a wheel produced and runtime-verified for your operating system and
processor. No Rust compiler, network access, or separate native library path
is required at application runtime:

```sh
python -m pip install --no-index --no-deps /path/to/atomdb_sdk-0.4.2-py3-none-PLATFORM.whl
```

```python
from atomdb import connect, Unsigned
with connect("inventory.atomdb", create=True, password=b"replace-with-secure-password") as db:
    db.execute("CREATE TABLE items(id UNSIGNED PRIMARY KEY, name TEXT)")
    db.execute("INSERT INTO items VALUES (?,?)", (Unsigned(1), "မြန်မာစာ"))
    print(db.get("items", 1))
```

Use a securely prompted password in production; do not hardcode credentials.
`tools/package_python_sdk.py --build-native --output wheelhouse --commit FULL_SHA`
builds the native library from the existing source with Rust 1.90, packages
it with its dependency license inventory, and emits a local-host wheel.
Linux wheels are emitted with a generic Linux tag; a registry-compatible
manylinux wheel must be built in the pinned-baseline container, repaired and
checked by auditwheel (see the manual Python package CI workflow). Windows
and macOS wheels are built on the actual matching host architecture; macOS
wheel deployment tags are derived from the actual Mach-O minimum, not a guess.
CI installs the final wheels with pip into a new venv and verifies encrypted
CRUD, reopen, Myanmar/emoji, native library auto-discovery, wrong-password
and wrong-key rejection. A packaged preview does not constitute production
certification. Only platform jobs with successful execution establish
runtime coverage. Publication to PyPI is separate and not enabled here.

မြန်မာ။ ကိုယ့် OS နှင့် CPU ကိုက်ညီပြီး CI စစ်ဆေးပြီးသော wheel ကို
pip ဖြင့် အင်တာနက်မလိုဘဲ install လုပ်နိုင်သည်။ Native Rust engine ပါဝင်ပြီး
ကိုယ်တိုင် library လမ်းကြောင်း သတ်မှတ်စရာမလိုပါ။ Database ကို offline
ဖန်တီး၊ ဖတ်၊ ပြင်၊ ဖျက်၊ ပြန်ဖွင့်နိုင်ပြီး password မှား၊ key မှားလျှင်
ဖိုင်မပြောင်းဘဲ error ပြန်ပေးကြောင်း consumer test တွင် စစ်ဆေးသည်။
Linux manylinux အဖြစ် သတ်မှတ်ရာတွင် auditwheel စစ်ဆေးမှု အောင်ရမည်။
CI runtime အောင်သည့် OS များကိုသာ အတည်ပြုနိုင်သည်။ PyPI သို့
အလိုအလျောက် မတင်ထားပါ။


**PyPI — Python:** `python -m pip install atomdb-sdk==0.4.2`. The previous 0.4.0 remains available. [0.4.2 on PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/) includes all six Windows/Linux/macOS x64/ARM64 wheels. A fresh venv actually downloaded from PyPI and passed encrypted CRUD/reopen. This is the embedded SDK; server/PQ native builds are separate.

မြန်မာ။ PyPI တွင် Python embedded SDK ကို တင်ပြီးဖြစ်သည်။ pip က ကိုယ့် OS/CPU အတွက် wheel တစ်ခုသာ ရွေးမည်။

### Atomic local parameter batch (new optional native symbol)

With a matching source-built native library, use `db.execute_atomic_batch("INSERT INTO words VALUES (?,?); UPDATE words SET word=? WHERE id=?", (Unsigned(1), "first", "မြန်မာ", Unsigned(1)))`. Both statements commit together or roll back together. Older released SDKs without the new symbol reject this API; the existing `execute` and remote APIs are unchanged.

Current native header commit generation is available on the updated embedded library via `db.native_generation()`; it is not a logical WAL LSN or a replacement for a trusted rollback anchor.

### Mandatory native-only owner protection
`PqOwnerKeyPair.generate(library)`, `Database.create_pq_only(library,path,owner.public_key)`,
`capture_rollback_anchor()`, `Database.open_pq_only(library,path,owner,anchor)`
and `rotate_pq_owner(new_owner.public_key)` require a new native library
built with `pq-identity`. Retain independent trusted anchor after every
durable commit, and keep owner private key separate; the context manager
clears the mutable software key buffer. See `test_pq_only.py` for actual
integration. This is local ATOMENC3, not managed rekey or HSM certification.
