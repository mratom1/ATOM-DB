# ATOM DB browser OPFS SDK (0.4.2 verified release)

> **Published stable SDK 0.4.2** — [GitHub release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2), [npm](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2), [PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/). Exact tested source `616673b`; eight native targets and Chromium/Firefox offline browser packages verified. Authenticated adaptive PQ compression is explicit opt-in for new PQ-only databases; old readers reject the new format at OPEN. Server/physical-device/other browser certification is separate.

Runs the independent Rust engine as an explicitly enabled `wasm32-wasip1`
module in a dedicated browser Worker. This is not a SQLite/IndexedDB replacement
engine; database pages are the original ATOM format, directly persisted in OPFS.
The WASI host shim is a small pinned I/O dependency (MIT/Apache-2.0), not a DB.

## Download or build, host and use

Published exact-source [Chromium](https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-browser-pq-0.4.2-chromium-616673b.zip) and [Firefox](https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-browser-pq-0.4.2-firefox-616673b.zip) archives passed native browser OPFS adaptive PQ runtime, owner rotation and authenticated reopen. Safari/WebKit and physical mobile browsers not verified. Extract the archive, check its SHA-256 against the release manifest, serve the runtime assets from HTTPS or localhost. Source build instructions follow.

Install Rust 1.90.0, the WASI target, Node 24, Python 3 and npm. From repo root:

```sh
rustup target add wasm32-wasip1 --toolchain 1.90.0
RUSTUP_TOOLCHAIN=1.90.0 bash sdk/browser/build.sh
python3 -m http.server 8765 --bind 127.0.0.1 --directory sdk/browser/dist
```

Serve `dist/` from your own HTTPS origin with `application/wasm` MIME type.
Localhost is also a secure context for development. Do not use `file://`.
Preferred persistent typed session (one open/derive per application session):

```js
import { AtomDbSession } from './session.mjs';
const db = new AtomDbSession();
await db.open({name: 'movies', password: await yourOwnPasswordPrompt(), create: true});
await db.query('CREATE TABLE movies (id INTEGER PRIMARY KEY, title TEXT NOT NULL)');
await db.query('INSERT INTO movies VALUES(?, ?)', [1, 'မြန်မာ']);
const result = await db.query('SELECT * FROM movies WHERE id=?', [1]);
console.log(result.events);
await db.close();
```

`AtomDbSession` uses the existing Rust C ABI and parameter binding; `atomic(sql,params)` invokes the native bounded local atomic batch. Keep the worker alive for repeated requests; `close()` ends the native session and releases both OPFS locks. Use `unencrypted: true` only for explicitly unencrypted non-sensitive DBs. An existing password/key protected DB cannot be opened with the wrong mode. `bulkInsertSorted(table, blob)` streams UTF-8 JSONL (`{"id":"1","values":["movie",...]}`; IDs are strings, fields exclude primary key, binary fields use `{"type":"blob","value":[0,255]}`), into an empty unindexed table through the actual native sorted bulk transaction; duplicate, malformed or unsorted input fails atomically. The SDK reads the supplied Blob in bounded chunks.

Legacy command-oriented API (retained for compatibility):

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

- A mandatory exclusive OPFS sentinel access handle serializes creation/check/open, plus an exclusive database sync handle; browsers supporting Web Locks also acquire the earlier origin-scoped Web Lock.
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
  sidecars fail closed. No browser authenticated journal/PITR, automatic externally durable anchor custody, live fresh-DEK re-encryption or trusted server mode,
  multi-tab parallel writers, or physical mobile/Safari/WebKit certification claimed.
  Never downgrade a PQ-only database; use the separately built native PQ reactor and explicit owner key/anchor API.
- By default omitted password means ordinary **unencrypted** native DB; pass a
  nonempty password to create/open encrypted and preserve the same mode. Wrong
  password/unencrypted open rejects an encrypted DB. Same-origin malicious scripts
  or a compromised browser can access plaintext; use trusted code and restrictive
  CSP. The original desktop/native and ordinary WASI feature builds are unchanged.
- The released 0.4.2 passed actual Chromium and Firefox adaptive PQ CI, including physical sentinel locking and typed persistent sessions. Browser engine-specific storage,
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
WAL/PITR၊ external anchor custody နှင့် browser အားလုံးအတွက်
runtime အတည်ပြုချက်သည် ဤ candidate တွင် မပြီးသေးပါ။

Persistent session မှာ SQL parameter binding၊ atomic transaction batches နှင့် JSONL Blob bulk import ပါရှိသည်။ Session တစ်ခုကို ဆက်ဖွင့်သုံးခြင်းဖြင့် password KDF ကို query တိုင်း ပြန်မလုပ်ရပါ။


## Optional native PQ-only browser module (ATOMENC3)

The code uses exactly the existing AWS-LC Rust dependency and ATOMENC3 owner
key format, not a browser-only cryptographic implementation. To build it:

```sh
# Official WASI SDK 35.0 for Linux x86_64
curl -fLsS https://github.com/WebAssembly/wasi-sdk/releases/download/wasi-sdk-35/wasi-sdk-35.0-x86_64-linux.tar.gz -o wasi-sdk.tgz
echo '92848e3c1e3ba924d88489232ab916af7e7ff143ae9dd5f0e437ee0ba4e88d72  wasi-sdk.tgz' | sha256sum -c -
mkdir wasi-sdk && tar xzf wasi-sdk.tgz -C wasi-sdk --strip-components=1
WASI_SDK_PATH="$PWD/wasi-sdk" RUSTUP_TOOLCHAIN=1.90.0 bash sdk/browser/build-pq.sh
```

Run the ordinary `build.sh` first. The separate `atomdb-pq-reactor.wasm`
exports the C-library reactor `_initialize`; WASI invokes it once.
No PQ request falls back to password or plaintext when that module is unavailable.

```js
const keygen = new AtomDbSession();
const owner = await keygen.generateOwnerKeypair(); // 1184-byte public, 2400-byte private
keygen.terminate();
// Save private bytes to independently protected owner storage before creating.
const db = new AtomDbSession();
await db.open({name:'secureMovies',create:true,pq:{publicKey:owner.publicKey}});
await db.query('CREATE TABLE movies (id INTEGER PRIMARY KEY, title TEXT NOT NULL)');
await db.query('INSERT INTO movies VALUES (?,?)',[1,'မြန်မာ']);
const anchor = await db.captureAnchor();  // 112 bytes; retain outside rollbackable DB storage
await db.close();
const reader = new AtomDbSession();
await reader.open({name:'secureMovies',pq:{...owner,anchor}});
console.log(await reader.query('SELECT * FROM movies'));
await reader.close();
owner.privateKey.fill(0);
```

**Anchor semantics:** after each committed mutation and owner rewrap, obtain
and independently persist the fresh anchor before relying on later reopen.
The native exact anchor hashes the whole committed encrypted prefix. A stale
or tampered anchor rejects open. The caller must own crash-consistent external
anchor custody; a crash between DB commit and saving the external anchor can
require explicit native recovery. Storing both DB and anchor in the same
rollbackable origin storage does not prove anti-rollback protection.
`rotateOwner(newPublicKey)` rewraps the DEK; it does not replace the DEK itself.
No FIPS certification or independently audited browser custody is claimed.

မြန်မာ။ Browser မှာလည်း မူရင်း ML-KEM-768/ATOMENC3 အစစ်ကို သုံးနိုင်ပြီး password
mode သို့ အလိုအလျောက်ပြောင်းခြင်း မရှိပါ။ Owner private key ကို DB နှင့် သီးခြား
လုံခြုံစွာ ထိန်းသိမ်းပါ။ Commit ပြီးတိုင်း anchor အသစ်ကို သီးခြားယုံကြည်ရသော
နေရာတွင် သိမ်းပါ။ Anchor အဟောင်း၊ key မှားခြင်း၊ password downgrade ကို ငြင်းပယ်သည်။

#### Fast read-only binary batches (optional)

`query()` and `atomic()` retain their existing result events. For large
read-heavy workloads, use one transferable, little-endian typed packet per
page; the native Rust engine serializes the entire result directly, rather
than calling JavaScript once per row. The ordinary native SQL parser enforces
read-only semantics. The packet is limited to 8 MiB and 100,000 rows; paginate
larger result sets. All native storage authentication and transaction checks
remain unchanged.

```js
import {AtomDbSession, readPackedRows} from './session.mjs';
const db = new AtomDbSession();
// Open an existing authorized/encrypted database using the normal open API.
await db.open({name: 'local', password: myPassword});
const packet = await db.queryPacked(
  'SELECT * FROM records WHERE id >= ? AND id < ? ORDER BY id', [1, 2001]
);
for (const row of readPackedRows(packet)) {
  // Exact typed values: BigInt, tagged u64/temporal/JSON, Uint8Array etc.
  consume(row);
}
await db.close();
```

The packet has plaintext result bytes in application memory, just like ordinary
SQL results; never expose or persist it unintentionally. PQ-only opening and
independent anchor requirements remain the same. Legacy WASM without the
native packed read export fails closed; it cannot interpret the request as a
writable SQL operation.

မြန်မာလို — Data များများ ဖတ်တဲ့အခါ `queryPacked()` က Rust engine ထဲကနေ
binary batch ကို တိုက်ရိုက်ထုတ်ပြီး Web Worker နဲ့ UI ကြား တစ်ကြိမ်တည်း
လွှဲပေးပါတယ်။ `readPackedRows()` နဲ့ မူရင်း data type တွေအတိုင်း ပြန်ဖတ်နိုင်ပါတယ်။
ရေးသားခွင့် မရှိတဲ့ SQL path ဖြစ်ပြီး encryption၊ transaction၊ lock မလျှော့ထားပါ။
