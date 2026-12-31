# ATOM DB Node / TypeScript SDK (0.4.2 stable embedded SDK)

> **Published stable SDK 0.4.2** — [GitHub release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2), [npm](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2), [PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/). Exact tested source `616673b`; eight native targets and Chromium/Firefox offline browser packages verified. Authenticated adaptive PQ compression is explicit opt-in for new PQ-only databases; old readers reject the new format at OPEN. Server/physical-device/other browser certification is separate.

**Documentation correction:** the immutable 0.4.2 registry archives were built before final publication, so their bundled README may still contain the older candidate/0.4.1 wording. The actual package version, source, binaries and verified hashes are 0.4.2. Use this current GitHub guide for the correct install instructions; published archive bytes are intentionally unchanged.

Install verified 0.4.2 from [npm](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2), published with signed provenance and actual registry consumer verification:

```sh
npm install @mratom/atomdb@0.4.2
```

For offline install, use the [universal GitHub tarball](https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-embedded-0.4.2-universal-616673b.tgz):

```sh
npm install --offline /absolute/path/atomdb-embedded-0.4.2-universal-616673b.tgz
```

The published universal npm package contains the independent Rust embedded engine
and a Node-API addon, with TypeScript declarations. No account, license key,
server, network service, or another database engine is required for embedded
operations. It has no npm runtime dependencies and no install-time build hooks.
Each platform artifact is produced only after a real, isolated offline npm
installation and consumer CRUD test pass. Use the artifact for the exact host
OS (Linux, macOS, Windows) and CPU (x64 or ARM64); do not infer availability
from the CI configuration alone. Windows may require the matching Microsoft Visual C++ runtime. The universal tarball is assembled only after all six native packages pass and itself passes an isolated npm install and native consumer test on the assembler host. It contains all six architecture-specific native libraries. Historical 0.4.0 and 0.4.1 universal packages remain available. The 0.4.2 universal SDK passed all six native targets, a fresh public-registry install, mandatory PQ owner rotation and adaptive PQ exact-row anchored reopen. [CI readback](https://github.com/mratom1/ATOM-DB/actions/runs/52893842206). Confirm the exact published version with `npm view @mratom/atomdb version`.

```js
const { Database } = require('@mratom/atomdb');
const password = Buffer.from(process.env.MY_DB_PASSWORD || 'local-demo-password');
const db = new Database('example.atomdb', { create: true, password, journaled: process.platform !== 'win32' });
try {
  db.execute('CREATE TABLE words(id UNSIGNED PRIMARY KEY, word TEXT)');
  db.execute('INSERT INTO words VALUES(?,?)', [1n, 'မြန်မာ']);
  console.log(db.query('SELECT word FROM words WHERE id=?', [1n]));
  console.log(db.check());
} finally { db.close(); }
```

The demo password is for an expendable fixture only. Production code should
obtain a strong password securely; never hardcode credentials in app bundles.
Use BigInt for unsigned 64-bit keys, `int64(BigInt)` for signed values, and
Buffer for binary data or encryption keys. `each()` streams bounded read-only
rows; `query()` collects bounded rows; `execute()` runs SQL and typed binds;
`check()` checks local integrity. Close handles explicitly. Calls are
synchronous, so run large work in workers rather than blocking the main event
loop. Newer extended types (UUID, DECIMAL, temporal, JSON) are not claimed by
this base-type Node adapter. The packaged embedded engine deliberately does not
support remote access; the source-tree `RemoteDatabase` export is retained for
compatibility, but the packaged constructor rejects attempts before network
access. The development-only override `ATOMDB_NODE_ADDON` is ignored by
packaged distributions.

## မြန်မာလို အသုံးပြုနည်း

0.4.2 ကို `npm install @mratom/atomdb@0.4.2` ဖြင့် npm registry မှ သို့မဟုတ် GitHub release မှ ထည့်နိုင်သည်။ OS/CPU အလိုက် library ကို အလိုအလျောက် ရွေးပေးသည်။ Offline install အတွက် ကိုယ်သုံးမည့် OS နှင့် CPU architecture တူညီသည့် npm `.tgz` ဖိုင် သို့မဟုတ် universal GitHub tarball ကို ရွေးပြီး
`npm install --offline` ဖြင့် ထည့်သွင်းနိုင်သည်။ အင်တာနက်၊ အကောင့်၊ license
key သို့မဟုတ် server မလိုအပ်ဘဲ ကိုယ့်စက်အတွင်း database ဖန်တီးပြီး SQL ဖြင့်
ဖတ်ခြင်း၊ ရေးခြင်း၊ ပြင်ခြင်းနှင့် ဖျက်ခြင်းများ လုပ်နိုင်သည်။ Password နှင့်
လိုအပ်ပါက 32-byte key ထည့်သုံးနိုင်သည်။ မူရင်း data ကို မပျက်စေဘဲ ဖိုင်ပိတ်ပြီး
ပြန်ဖွင့်နိုင်သည်။ 64-bit ID အတွက် BigInt၊ binary data အတွက် Buffer သုံးပါ။
ကြီးမားသည့် synchronous query များကို worker ထဲ run သင့်သည်။ Embedded package
သာဖြစ်သောကြောင့် remote server connection မပါသေးပါ။ CI အောင်မြင်ပြီး
ထွက်ရှိလာသည့် သက်ဆိုင်ရာ OS/CPU artifact ကိုသာ အတည်ပြုထားသည်ဟု မှတ်ယူပါ။

### Mandatory PQ-only owner storage (native capability required)
The published 0.4.2 native package and appropriate source builds with `pq-identity` expose `pqOwnerCapability()` (=3),
`generatePqOwner()`, `new Database(path,{create:true,pqOnly:{publicKey}})`,
`captureRollbackAnchor()`, `rotatePqOwner(newPublicKey)`, and reopen with
`{pqOnly:{publicKey,privateKey,anchor}}`. Retain the latest exact anchor and
private key independently; password paths do not open ATOMENC3. Zero native
owner buffers after use (`privateKey.fill(0)`); this does not guarantee JS
runtime-wide key erasure. `executeAtomicBatch` and `nativeGeneration` are
embedded local atomic typed writes. See `pq-native-test.js` for real usage.
Previously published 0.4.0 packages do not gain new APIs automatically.
