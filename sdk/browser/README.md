# ATOM DB browser OPFS SDK (0.4.1 scoped candidate)

Runs the independent Rust engine as an explicitly enabled `wasm32-wasip1`
module in a dedicated browser Worker. This is not a SQLite/IndexedDB replacement
engine; database pages are the original ATOM format, directly persisted in OPFS.
The WASI host shim is a small pinned I/O dependency (MIT/Apache-2.0), not a DB.

## Build, host and use

Install Rust 1.90.0, the WASI target, Node 24, Python 3 and npm. From repo root:

```sh
rustup target add wasm32-wasip1 --toolchain 1.90.0
RUSTUP_TOOLCHAIN=1.90.0 bash sdk/browser/build.sh
python3 -m http.server 8765 --bind 127.0.0.1 --directory sdk/browser/dist
```

Serve `dist/` from your own HTTPS origin with `application/wasm` MIME type.
Localhost is also a secure context for development. Do not use `file://`.
Example in a module on that origin:

```js
import { AtomDbBrowser } from './client.mjs';
const db = new AtomDbBrowser('movies');
const password = await yourOwnPasswordPrompt();
// Create once, then only open/execute on later visits.
await db.execute('rel-create', [], password);
await db.execute('sql', ['CREATE TABLE movies (id INTEGER PRIMARY KEY, title TEXT NOT NULL)'], password);
// This is a script-string API, not parameter binding. Only run trusted SQL;
// do not interpolate untrusted web form input into statements.
await db.execute('sql', ["INSERT INTO movies VALUES (1, 'မြန်မာ')"], password);
console.log(await db.execute('sql', ['SELECT * FROM movies'], password));
db.close();
```

`execute` resolves after native exit success, verified descriptor locking and
OPFS flush; returned `stdout` is CLI text, plus physical `bytes`. Rejects on busy
locks, credentials, corrupt input or storage errors. Do not blindly retry a write
after a worker/storage failure; reopen and verify the result first. Raw operations
`create/put/get/delete/check/stats` and relational `rel-create/sql/rel-check` are
allowlisted. Raw keys are decimal strings; raw `get` prints hexadecimal.

The demo's optional service worker caches only static SDK assets in its dedicated
app scope. It needs one successful online install before offline page reload;
application owners can instead provision their own static assets. It does not
cache database bytes, credentials, APIs or movie data. OPFS files remain local
to the browser origin and profile. Browser storage quotas/eviction apply; request
persistent storage when appropriate and keep owner-managed backups. Deleting site
data deletes the OPFS database. No recovery promise for browser eviction.

## Security design and limits

- Origin-scoped Web Lock and an actual exclusive OPFS synchronous access handle;
  the native descriptor lock import verifies the exact FD maps to the owned
  handle. No unlocked/non-OPFS fallback. Direct writes/resize/sync require the
  native descriptor lock. File sync maps to `handle.flush()`.
- Cryptographic randomness uses only `crypto.getRandomValues`; no fallback to
  `Math.random`. UTF-8 argument sizing is corrected for the pinned WASI shim.
- Existing ATOMENC1 password encryption, AEAD, Argon2id and native COW pages are
  retained. The SDK never stores passwords in OPFS. The worker clears its password
  byte buffers and guest memory at normal completion; JavaScript strings, browser
  process memory and abnormal termination cannot promise guaranteed erasure.
- Explicit command whitelist and flat filesystem mount; existing WAL/PITR/shard
  sidecars fail closed. No journal/PITR, PQ-only ATOMENC3, owner-key rotation,
  external anti-rollback anchors, SQL parameter bindings, trusted server mode,
  multi-tab parallel writers, or physical Safari/Firefox certification claimed.
  Never use the browser SDK for protected PQ-only data by downgrading its format.
- By default omitted password means ordinary **unencrypted** native DB; pass a
  nonempty password to create/open encrypted and preserve the same mode. Wrong
  password/unencrypted open rejects an encrypted DB. Same-origin malicious scripts
  or a compromised browser can access plaintext; use trusted code and restrictive
  CSP. The original desktop/native and ordinary WASI feature builds are unchanged.
- This implementation is Chromium-tested. Browser engine-specific storage,
  process-crash semantics, quota and long-duration/large-scale tests remain
  distinct. A browser may keep a lock briefly after forced termination; do not
  bypass it. Close/reopen the browser if needed. No general certification.

## မြန်မာလို

Browser ထဲရှိ Web Worker မှ ATOM DB Rust engine ကို WASM အဖြစ် အမှန်တကယ်
ခေါ်သုံးပြီး OPFS မှာ `.atomdb` ကို တိုက်ရိုက်ရေးသိမ်းသည်။ DB ကို SQLite သို့မဟုတ်
IndexedDB အဖြစ် ပြောင်းမသုံးပါ။ ပထမဆုံး static SDK ကို ရယူပြီးမှ offline သုံးနိုင်သည်။
Password ထည့်သုံးပါက မူလ ATOMENC1 encryption ကို အသုံးပြုပြီး password မှားလျှင်
ဖတ်ခြင်းငြင်းပယ်သည်။ Tab နှစ်ခုတစ်ပြိုင်နက်ရေးခြင်းကို Web Lock နှင့် OPFS lock ဖြင့်
ထိန်းထားသည်။ Browser site data ရှင်းလျှင် DB ပါပျက်နိုင်၍ backup သီးသန့်ထားပါ။
PQ-only key format၊ WAL/PITR၊ parameter binding နှင့် browser အားလုံးအတွက်
runtime အတည်ပြုချက်သည် ဤ candidate တွင် မပြီးသေးပါ။
