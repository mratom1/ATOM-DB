# ATOM DB

> **Published stable SDK 0.4.2** — [GitHub release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2), [npm](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2), [PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/). Exact tested source `616673b`; eight native targets and Chromium/Firefox offline browser packages verified. Authenticated adaptive PQ compression is explicit opt-in for new PQ-only databases; old readers reject the new format at OPEN. Server/physical-device/other browser certification is separate.

Independent, Rust-native database engine for embedded applications and experimental TLS servers. No SQLite, PostgreSQL, MySQL, MongoDB or other database engine is used as storage. Embedded operation stores data locally without an account, internet connection or central ATOM service. Self-hosted server/distributed operation uses the developer's own configured endpoints; no mandatory relay through the ATOM project owner's server, and no owner-server access to user data is needed. An optional separately chosen hosting service is not part of the core data path.

[![Core CI](https://github.com/mratom1/ATOM-DB/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/mratom1/ATOM-DB/actions/workflows/ci.yml)

**0.4.2 stable SDK release — Apache-2.0.** Engine, CLI, experimental server and SDK source metadata share 0.4.2. C ABI remains 1. Legacy relational storage remains unchanged by default; authenticated adaptive PQ compression is opt-in for new PQ-only databases and requires a supporting reader. [Official stable release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2) uses exact tested source `616673bed3e6ddccce8f06436ee3148bffd41812`: all 13 required workflows, 36 jobs passed. Eight native platform packages, two browser packages, universal npm package and six Python wheels were independently checked and published; every released asset was downloaded and SHA-256 verified.

**Prior releases remain available:** [0.4.1](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.1-licensed-20261230) · [0.4.0 eight-platform native preview](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.0-licensed-20261227) · [0.4.0 seven-platform cache hotfix](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.0-cache-hotfix-20261229-seven-platforms) (no new macOS ARM64 artifact). Physical mobile devices and full server/distributed production operation are not certified by these scoped SDK checks.

မြန်မာ။ ATOM DB 0.4.2 ကို **တရားဝင် stable SDK release** အဖြစ် ထုတ်ပြီးဖြစ်ပါသည်။ Engine၊ CLI၊ SDK version တူညီပြီး native ABI 1 ကို ဆက်လက်သုံးထားပါသည်။ မူလ database format ကို အလိုအလျောက် မပြောင်းပါ။ PQ သီးသန့် database အသစ်အတွက် adaptive compression ကို ရွေးချယ်သုံးနိုင်ပါသည်။ [0.4.2 native release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2) တွင် OS/CPU ၈ မျိုး၊ Chromium နှင့် Firefox browser package များ၊ [npm 0.4.2](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2) နှင့် [PyPI 0.4.2](https://pypi.org/project/atomdb-sdk/0.4.2/) မှ တကယ် install စမ်းသပ်၍ ထုတ်ထားသော SDK များ ပါဝင်ပါသည်။ [0.4.1](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.1-licensed-20261230) နှင့် ယခင် 0.4.0 release များလည်း ဆက်လက်ရယူနိုင်ပါသည်။ စမ်းသပ်ထားသည့် scope ကိုသာ အာမခံဖော်ပြထားပြီး physical mobile device နှင့် server deployment အားလုံးကို production-certified ဟု မဆိုလိုပါ။

**0.4.2 verified package checks:** [Stable native/browser release and full SHA-256 readback](https://github.com/mratom1/ATOM-DB/actions/runs/52892865359) · [All six Python wheels](https://github.com/mratom1/ATOM-DB/actions/runs/52803102228) · [PyPI public install/readback](https://github.com/mratom1/ATOM-DB/actions/runs/52893853402) · [Six Node targets + universal](https://github.com/mratom1/ATOM-DB/actions/runs/52803104718) · [npm public install/readback and provenance](https://github.com/mratom1/ATOM-DB/actions/runs/52893842206) · [Actual browser PQ runtime](https://github.com/mratom1/ATOM-DB/actions/runs/52803102304). Historical 0.4.1 evidence remains in its release.

## Release history / ဗားရှင်းမှတ်တမ်း (latest first)

| Version / ဗားရှင်း | Status / အခြေအနေ | Downloads and scope / ရယူနိုင်သည့်အရာ |
|---|---|---|
| **0.4.2** | **Latest published — လက်ရှိတရားဝင်ဗားရှင်း** | [All eight native + two browser packages](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2) · [npm](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2) · [PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/) · Studio Pro Windows/Linux x64 (macOS pending). |
| **0.4.1** | Historical / ယခင် | [Eight native platforms](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.1-licensed-20261230) · [npm 0.4.1](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.1) · [PyPI 0.4.1](https://pypi.org/project/atomdb-sdk/0.4.1/) |
| **0.4.0 cache hotfix** | Historical / ယခင် | [Seven-platform hotfix](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.0-cache-hotfix-20261229-seven-platforms); no new Mac ARM64 artifact in this package set. |
| **0.4.0** | Historical / ယခင် | [Eight-platform native preview](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.0-licensed-20261227) |

### 0.4.1 → 0.4.2 native comparison / လက်တွေ့နှိုင်းယှဉ်ချက်

Actual release-distributed **0.4.1** native SDK and exact **pre-publication 0.4.2 CI-built candidate** (source lineage retained; historical measurement, not a re-run of the final release binary), same Linux x64 cloud host, same mandatory PQ-only `ATOMENC3` encryption, 16 KiB pages, owner anchor on reopen, exact typed SHA-256 match for every row. Times are medians of three independent fresh imports/reads for Relaxation and seven randomized fresh imports/reads per mode for NYC. Read includes native C ABI callback serialization; full includes SHA verification. These are representative workload results, not a universal speed claim.

| Workload / အချက်အလက် | Metric / တိုင်းတာချက် | Published 0.4.1 | Candidate 0.4.2 (adaptive ON) |
|---|---|---:|---:|
| Relaxation catalog 308,300 × 11 | File size / ဖိုင်အရွယ် | 820,440,440 B | **440,684,712 B (−46.29%)** |
| | Bulk import / ထည့်သွင်းချိန် | 4.694 s | 4.472 s |
| | Read / ဖတ်ရှုချိန် | 2.758 s | 2.771 s |
| | Read + exact verification / ဖတ်ပြီး တိုက်စစ် | 3.285 s | 3.307 s |
| | Anchored reopen / အတည်ပြုပြန်ဖွင့် | 3.653 s | 3.115 s |
| NYC Taxi 1,000,000 × 20 | File size / ဖိုင်အရွယ် | 83,692,648 B | 83,709,072 B |
| | Bulk import / ထည့်သွင်းချိန် | 0.745 s | 0.761 s |
| | Read / ဖတ်ရှုချိန် | 0.861 s | 0.870 s |
| | Read + exact verification / ဖတ်ပြီး တိုက်စစ် | 0.986 s | 0.995 s |

Relaxation uses 3,083 actual catalog entries replicated 100 times with unique row IDs, not 308,300 distinct films. NYC uses one million actual public source rows; short rows never cross the 256-byte compression threshold, so only one authenticated format-marker page (16,424 B) is added and compression offers no storage gain on this workload. Candidate compression OFF controls had broadly comparable read speed; compression itself was not the cause of the earlier larger local-build timing differences. Physical device, server concurrency and every workload are not inferred from these results.

မြန်မာ။ အစစ်အမှန် Relaxation catalog ကို အဆ ၁၀၀ ပွားပြီး ID အသစ်ပေးထားသော workload တွင် ဖိုင်အရွယ် 46.29% လျော့သွားပြီး read speed က ယခင်နှင့် နီးပါးတူပါသည်။ NYC Taxi ၁ သန်းတွင် row တိုသောကြောင့် compression ကို အလိုအလျောက် ကျော်သွားပြီး format အတည်ပြု page တစ်ခုသာ တိုးပါသည်။ ဒေတာအမျိုးအစားတိုင်း ဖိုင်ပိုသေး၊ အမြန်ပိုမြန်မည်ဟု မဆိုလိုပါ။ နှစ်မျိုးလုံးတွင် data အားလုံး အတိအကျ တူညီပါသည်။

## Browser OPFS SDK 0.4.2 / Browser offline

The [browser SDK](sdk/browser/README.md) executes the native Rust WASI module in a Web Worker with direct OPFS storage, secure RNG, exclusive locking, encrypted CRUD, native integrity and offline browser restart. The persistent reactor uses native typed binds, bounded atomic SQL and streaming import. Published [Chromium](https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-browser-pq-0.4.2-chromium-616673b.zip) and [Firefox](https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-browser-pq-0.4.2-firefox-616673b.zip) packages passed actual adaptive PQ-only ML-KEM-768/ATOMENC3 runtime, owner rotation and exact anchored reopen tests; tested payloads are identical. Browser journal/PITR, external-anchor custody, API parity, Safari/WebKit and physical mobile browsers remain unverified/separate.

မြန်မာ။ Chromium နှင့် Firefox browser များတွင် မူရင်း ATOM DB engine ကို WASM ဖြင့် run လုပ်ပြီး OPFS မှာ encrypted database ကို local/offline သိမ်းဆည်းဖတ်ရေးနှင့် PQ-only adaptive compression၊ owner rotation၊ အတည်ပြုပြန်ဖွင့်ခြင်းတို့ကို စမ်းသပ်အောင်မြင်ထားပါသည်။ Safari/WebKit၊ ဖုန်းအစစ် browser နှင့် browser WAL/PITR ကို အတည်မပြုရသေးပါ။

## Official website & downloads / တရားဝင် Website နှင့် Download

**[atomdb.asia](https://atomdb.asia/)** is the official ATOM DB download and documentation portal.

| What you need / လိုအပ်သည့်အရာ | Official website | GitHub |
|---|---|---|
| Free native core & SDKs (Windows, Linux, macOS, Android, iOS) | [Download core SDKs](https://atomdb.asia/#downloads) | [Verified 0.4.2 SDK release by OS/CPU](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2) |
| Developer integration and source | [Developer guide](https://atomdb.asia/guide) | [Core source](https://github.com/mratom1/ATOM-DB/tree/main) |
| Studio Pro — optional commercial desktop application | [Downloads, plans, purchase and activation](https://atomdb.asia/studio-pro) | [Windows x64 installer (0.4.2)](https://github.com/mratom1/ATOM-DB/releases/tag/studio-pro-0.4.2-windows) |
| Studio Pro — Linux x64 (Ubuntu 24.04 / compatible Debian-family systems) | [Linux installer catalog](https://atomdb.asia/studio-pro#installers) | [Linux x64 .deb (0.4.2)](https://github.com/mratom1/ATOM-DB/releases/tag/studio-pro-0.4.2-linux) |
| Studio Pro — macOS (0.4.2 not qualified; no approved paid release) | [Official installer catalog](https://atomdb.asia/studio-pro#installers) | [Free ARM64 / Intel binary preview](https://github.com/mratom1/ATOM-DB/releases/tag/studio-pro-0.4.0-macos-preview) |

Studio Pro is a separate paid desktop application; private source is not part of the public Apache-2.0 core. Windows and Linux x64 Studio Pro **0.4.2** use matching engine source and owner-signed independently compiled native libraries; exact 0.4.1 → 0.4.2 installed upgrade, signed installed-file inventory, application launch and uninstall passed. Windows Authenticode is not supplied. Linux requires glibc >=2.38 and a compatible desktop Secret Service. [Windows 0.4.1 archive](https://github.com/mratom1/ATOM-DB/releases/tag/studio-pro-0.4.1-windows) and [Linux 0.4.1 archive](https://github.com/mratom1/ATOM-DB/releases/tag/studio-pro-0.4.1-linux), and older 0.4.0 versions, remain available. macOS Studio Pro 0.4.2 is not qualified and is not an approved paid download; older builds are technical previews only. macOS Intel and Apple Silicon **core SDKs** are verified and included in 0.4.2. The core/SDK remain free for commercial and personal applications.

မြန်မာ။ [တရားဝင် Website](https://atomdb.asia/) တွင် OS/CPU အလိုက် အခမဲ့ Core SDK၊ Developer Guide နှင့် Studio Pro installer များကို ရယူနိုင်ပါသည်။ Windows နှင့် Linux x64 Studio Pro 0.4.2 ကို GitHub Releases နှင့် [အတည်ပြုထားသော website catalog](https://atomdb.asia/studio-pro) မှ ရယူနိုင်ပြီး 0.4.1 မှ 0.4.2 သို့ အဆင့်မြှင့်တင်ခြင်း၊ signed file များနှင့် app launch ကို အစစ်စမ်းသပ်အောင်မြင်ထားပါသည်။ macOS Studio Pro 0.4.2 ကို မထုတ်ရသေးပါ။ macOS Intel/Apple Silicon Core SDK 0.4.2 မှာ ထုတ်ပြီးဖြစ်ပါသည်။ Core နှင့် SDK သည် Apache-2.0 အောက်တွင် အခမဲ့ ဆက်လက်အသုံးပြုနိုင်ပါသည်။

## Start using ATOM DB — choose your language / အသုံးပြုမည့် နည်းလမ်း

**Documentation correction:** the immutable 0.4.2 registry archives were built before final publication, so their bundled README may still contain the older candidate/0.4.1 wording. The actual package version, source, binaries and verified hashes are 0.4.2. Use this current GitHub guide for the correct install instructions; published archive bytes are intentionally unchanged.

မြန်မာ။ 0.4.2 npm/PyPI package ထဲက README သည် release မတင်မီရေးထားသော စာသားဟောင်း ကျန်နိုင်ပါသည်။ စမ်းသပ်ပြီး hash စစ်ထားသည့် package အစစ်သည် 0.4.2 ဖြစ်ပါသည်။ ယခု GitHub guide မှ မှန်ကန်သော install command ကို အသုံးပြုပါ။ ထုတ်ပြီးသား archive ဖိုင်အတွင်းစာသားကို မတိတ်တဆိတ်ပြောင်းထားပါ။

**Node.js/TypeScript 0.4.2 is published on [npm](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2).** Install `npm install @mratom/atomdb@0.4.2`. A checksum-identical [GitHub universal tarball](https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-embedded-0.4.2-universal-616673b.tgz) is also available. The universal package (~11.4 MB) bundles six native targets and selects your OS/CPU at runtime. [Trusted-publisher release, actual public npm install and strict PQ tests](https://github.com/mratom1/ATOM-DB/actions/runs/52893842206) passed; npm published signed provenance. Historical 0.4.0 and 0.4.1 remain available. Python instead downloads only its matching wheel. Both registry packages are embedded-only; remote server builds are separate.

**Python SDK 0.4.2 is published on [PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/).** One install command chooses the native wheel for your OS and CPU automatically. No need to download all six files. The PyPI distribution is an **embedded** database SDK, not the server executable. Package installation requires internet initially; local database operation works offline without any ATOM account or license key.

မြန်မာ။ Python ကို PyPI တွင် တင်ပြီးဖြစ်သည်။ `pip install atomdb-sdk` လုပ်လျှင် ကိုယ့် OS နှင့် CPU အတွက် wheel တစ်ခုကိုသာ အလိုအလျောက် download/install လုပ်ပါမည်။ OS အားလုံးကို တစ်ခါတည်း download မလုပ်ပါ။ Embedded SDK ဖြစ်၍ ကိုယ်ပိုင် database ဖိုင်ကို local/offline တွင် ဖွင့်သုံးနိုင်ပြီး ATOM ပိုင် server သို့ မဖြစ်မနေ ချိတ်ရန် မလိုပါ။

| Language / အသုံးပြုမည့် နေရာ | Install / အသုံးပြုနည်း | Current verified scope / လက်ရှိအခြေအနေ |
|---|---|---|
| Python — local backend, desktop, scripts | `pip install atomdb-sdk==0.4.2` · `from atomdb import connect` | **Published:** Windows/Linux/macOS x64 & ARM64; six native runtime-tested wheels |
| Node.js / TypeScript — backend/desktop | `npm install @mratom/atomdb@0.4.2` · [GitHub tarball](https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-embedded-0.4.2-universal-616673b.tgz) · `require('@mratom/atomdb')` | **Published:** six verified native targets on npm and GitHub |
| Rust — apps or native backend | Git dependency pinned to verified tag (example below) | Native Rust engine source; not published to crates.io |
| C / C++ | [Verified 0.4.2 SDK release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2), `include/atomdb.h` + matching shared/static library | Desktop x64/ARM64 C ABI packages verified |
| Android Java / Kotlin | [0.4.2 AAR](https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-android-0.4.2.aar) · `implementation(files("libs/atomdb-android-0.4.2.aar"))` | ARM64-v8a/x86_64 native libs; API36 x86_64 emulator runtime passed |
| iOS Swift / Objective-C | [0.4.2 XCFramework](https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-0.4.2-preview-ios-xcframework-616673b.tar.gz), add in Xcode, `import AtomDB` | Device ARM64 slice + universal simulator; actual ARM64 simulator C ABI runtime passed |
| Flutter / Dart | Source package `sdk/dart` as path dependency + corresponding native library | Scoped Dart FFI runtime verified; pub.dev and all OS Flutter bindings pending |
| Go | Local source module `sdk/go`, cgo + matching native library | Earlier Linux embedded/TLS tests verified; see examples/guide for linker setup |
| C# / .NET | Source `sdk/dotnet`, matching native shared library | Earlier Linux local package verified; public NuGet and full target matrix pending |
| Website/browser | [Chromium browser package](https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-browser-pq-0.4.2-chromium-616673b.zip) · [Firefox browser package](https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-browser-pq-0.4.2-firefox-616673b.zip) | Offline WASM/OPFS adaptive PQ runtime verified; WebKit/physical mobile unverified. Own backend over HTTPS remains supported by separate server path. |

မြန်မာ။ Developer သုံးမည့် language နှင့်ကိုက်ညီသည့် SDK ကို အထက်ပါ ဇယားမှ ရွေးပါ။ Python ကို pip မှ တန်းယူနိုင်သည်။ npm registry တွင်လည်း 0.4.2 ကို တင်ပြီးဖြစ်၍ `npm install @mratom/atomdb@0.4.2` ဖြင့် အသုံးပြုပါ။ [`0.4.2 universal SDK`](https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-embedded-0.4.2-universal-616673b.tgz) ဖြင့် native library ၆ မျိုး ပါဝင်သည့် package တစ်ခုလုံး (~11.4 MB) ရယူပြီး ကိုယ့် OS/CPU အလိုက် runtime တွင် အလိုအလျောက် ရွေးသုံးမည်။ Rust၊ C/C++၊ Flutter၊ Go၊ C# အတွက် GitHub source/native SDK နှင့် သက်ဆိုင်ရာ integration guide ကို လက်ရှိ အသုံးပြုနိုင်သည်။ Android နှင့် iOS တို့အတွက် AAR/XCFramework သည် app ထဲထည့်သုံးမည့် native library ဖြစ်ပြီး app installer မဟုတ်ပါ။ Server-owner private key နှင့် backend credential များကို browser frontend ထဲ မထည့်ပါနှင့်။ Local browser database ကိုသာ trusted code နှင့် ကိုယ်ပိုင် owner-key/anchor custody ဖြင့် သုံးပါ။

### Python quick start (Windows, Linux, macOS)

```sh
python -m pip install atomdb-sdk==0.4.2
```

```python
from getpass import getpass
from atomdb import connect, Unsigned

password = getpass("Database password: ").encode("utf-8")
with connect("my-new-db.atomdb", create=True, password=password) as db:
    db.execute("CREATE TABLE items (id UNSIGNED PRIMARY KEY, name TEXT NOT NULL)")
    db.execute("INSERT INTO items VALUES (?, ?)", (Unsigned(1), "မြန်မာ"))
    print(db.query("SELECT name FROM items WHERE id=?", (Unsigned(1),)))
```

Use a new database filename for creation. Python >=3.10, Linux glibc >=2.28, macOS >=13, supported Windows x64/ARM64. Public PyPI wheel install in a fresh Linux environment and encrypted CRUD/reopen were actually verified; six platform wheel installs passed CI. See the [complete developer guide](DEVELOPER_QUICKSTART.md) for existing database opening, streaming, typed parameters, and server credentials.

### Manual download / source code

[Download verified SDK by OS and CPU from GitHub Releases](https://github.com/mratom1/ATOM-DB/releases). Keep the license and notice, verify the SHA-256 manifest, and use the correct platform's native binary. Python may also install a compatible GitHub wheel automatically, without PyPI:

```sh
python -m pip install --no-deps --require-hashes -r https://raw.githubusercontent.com/mratom1/ATOM-DB/main/release/python-requirements-0.4.2.txt
```

Build the independent engine yourself:

```sh
git clone https://github.com/mratom1/ATOM-DB.git
cd ATOM-DB
cargo build --release --locked --lib
```

Use as a Git dependency in Rust (Cargo):

```toml
[dependencies]
atomdb = { git = "https://github.com/mratom1/ATOM-DB.git", tag = "sdk-0.4.2" }
```

မြန်မာ။ Source code တိုက်ရိုက်လိုချင်သူ GitHub clone လုပ်ပြီး Rust 1.90 ဖြင့် build နိုင်သည်။ Binary သီးသန့်လိုသူသည် Releases မှ OS/CPU ကိုက်ညီတာကို ရယူပါ။ PyPI မသုံးလိုသူအတွက် GitHub မှ wheel ကို hash စစ်၍ auto-select install လုပ်မည့် command လည်း အထက်တွင် ပါသည်။

### Which mode? ဘယ်အတွက် သုံးမလဲ

- **Embedded/offline:** Put the database engine inside your mobile/desktop app or local backend; it reads/writes your own `.atomdb` files. No database server, mandatory internet, owner-operated relay or license key. This is the scope of the published PyPI/npm/native embedded packages.
- **Self-hosted server:** Build the separate native `atomdb-server` with the appropriate server/PQ features and use a compatible remote SDK from your backend. Your server stores your data. The embedded-only PyPI/native package does not automatically supply the server or enable remote TLS; see [security and server integration](DEVELOPER_QUICKSTART.md#backend--website).
- **Distributed:** Tested fixed-membership raw replication/routing exists as a scoped development feature, not fully production-certified general distributed SQL.
- **Web:** For server-backed apps, keep server credentials/private keys on your own backend. For local/offline apps, 0.4.2 provides verified Chromium/Firefox WASM/OPFS adaptive PQ runtime. Use trusted browser code and safe owner key/anchor custody; do not assume Safari/WebKit or physical mobile browser certification.

မြန်မာ။ Embedded သည် ကိုယ့် device/app ဒေတာကို local ဖိုင်အဖြစ် သိမ်းဆည်းသုံးစွဲမည်။ Server သည် ကိုယ့် backend/server ပေါ်တွင် database တည်ဆောက်ပြီး မှန်ကန်သော credential/TLS ဖြင့် client များ ချိတ်မည်။ Distributed သည် server node အများအပြားအသုံးပြုရန် ဖြစ်သော်လည်း full production distributed SQL စစ်ဆေးမှု မပြီးသေးပါ။ Web app တွင် server data အတွက် backend က database ခေါ်သုံးရပြီး Chromium/Firefox တွင် local/offline database ကို WASM/OPFS SDK ဖြင့် သုံးနိုင်ပါသည်။ Developer များ၏ data သည် ATOM DB ပိုင်ရှင်၏ VPS မှ မဖြစ်မနေဖြတ်သန်းခြင်းမရှိပါ။

## Start here

- [Implementation status — what works and what is left](IMPLEMENTATION_STATUS.md)
- [Detailed feature matrix against the master specification](CURRENT_FEATURE_MATRIX.md)
- [Developer quickstart (English)](DEVELOPER_QUICKSTART.md) · [မြန်မာ](DEVELOPER_QUICKSTART_MM.md) · [မြန်မာ User Guide](USER_GUIDE_MM.md)
- [SDK integration](SDK_GUIDE.md) · [SQL compatibility](SQL_COMPATIBILITY.md)
- [Security](SECURITY.md) · [Current limitations](KNOWN_LIMITATIONS.md)
- [Architecture](ARCHITECTURE.md) · [Storage format](STORAGE_FORMAT.md) · [Benchmarks](BENCHMARKS.md)
- [Remaining development gates](ROADMAP.md)

The individual feature specifications and test reports are evidence/reference documents, not competing status trackers. Use the implementation status and feature matrix for current progress.

## Stable SDK downloads and historical CI artifacts

The current [stable 0.4.2 SDK release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2) has permanent verified downloads; use these by default. Successful historical/development **main** core [GitHub Actions runs](https://github.com/mratom1/ATOM-DB/actions/workflows/ci.yml) can provide platform-specific embedded SDK archives under Artifacts: native CLI, dynamic/static C ABI library, C header, Python SDK, dependency license inventory, checksums and packaged runtime smoke results. These are development previews, not production installers or server/cluster distributions. Use an archive from a successful run for your own OS/architecture; the short Git SHA is included in its name. Artifact retention is limited.

မြန်မာ။ လက်ရှိ 0.4.2 stable SDK ကို [တရားဝင် Release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2) မှ ရယူပါ။ ယခင် သို့မဟုတ် စမ်းသပ် GitHub Actions အောင်ထားသော main run မှ Artifacts အောက်တွင် OS အလိုက် embedded SDK preview ကို ရယူနိုင်သည်။ CLI၊ native C library၊ Python SDK၊ checksum နှင့် အစစ်အမှန် packaged smoke test ရလဒ် ပါသည်။ Production installer သို့မဟုတ် distributed server release မဟုတ်ပါ။

## Build and test

Rust 1.90.0, locked dependencies:

```sh
rustup toolchain install 1.90.0 --profile minimal
cargo +1.90.0 fetch --locked
cargo +1.90.0 test --locked --offline --features server-pq --release -- --test-threads=1
cargo +1.90.0 build --release --locked --offline --features server-pq --lib --bins
```

For a local embedded-only build use `--no-default-features` instead of `--features server-pq`. The strict PQ server profile is opt-in; see its security policy before deployment.

## Try the engine

```sh
target/release/atomdb create demo.atomdb
target/release/atomdb put demo.atomdb 42 'မင်္ဂလာပါ'
target/release/atomdb get demo.atomdb 42
target/release/atomdb scan demo.atomdb 0 100 20
target/release/atomdb check demo.atomdb
target/release/atomdb stats demo.atomdb
target/release/atomdb compact demo.atomdb clean.atomdb
target/release/atomdb rel-create relational.atomdb
target/release/atomdb sql relational.atomdb "CREATE TABLE words (id INTEGER PRIMARY KEY, word TEXT NOT NULL); INSERT INTO words VALUES(1,'hello'); SELECT * FROM words;"
```

Raw reads print hexadecimal. Compaction writes a new destination and preserves the source. For protected databases, use the explicit [live encryption](SECURITY_DETAILS.md#doc-live-encryption-format), [backup](SECURITY_DETAILS.md#doc-backup-format) and [recovery](SECURITY_DETAILS.md#doc-encrypted-recovery) interfaces. Use only synthetic test data until production gates are passed.

**Measured:** native specialized encrypted mode4 stored and re-verified 1,000,000,000 actual 8-byte contiguous-key records (99.15 s durable build, 58.88 s exact readback, 8.01 GB, 65.26 MiB peak process RSS). See [workload and limits](BENCHMARKS.md#actual-1000000000-record-encrypted-dense-snapshot--2026-12-26). This is not a general mutable SQL workload.

## Source and packaging

Native engine and CLI: `src/`; language bindings: `sdk/`; Flutter Studio: `studio/`; deployment examples: `deploy/`. Source and existing core are licensed under [Apache-2.0](LICENSE); see [NOTICE](NOTICE) and the third-party license inventory in binary packages. Published 0.4.2 core packages are verified native embedded/browser SDKs, not a full server/cluster distribution. Separate owner-signed Windows/Linux Studio Pro installers are available; macOS Studio Pro remains unqualified.

Latest engine evidence: [release verification logs and report](TEST_REPORT_DISTRIBUTED.md#inherited-committed-prefix-signed-heartbeat-and-native-automatic-failover--2026-12-26) and [replica verification](TEST_REPORT_DISTRIBUTED.md#doc-replica-archive-shipping-test-report), including actual opt-in three-node native raw automatic leader failover, signed heartbeat, inherited barrier and covered prefix, online quorum-only native raw application, exact historical committed catch-up and safe older uncommitted conflict repair, signed raw-batch membership, quorum-only encrypted native apply and atomic marker, encrypted replicated-log entries and majority commit proofs, strict-PQ network append/ACK/commit receipts and election campaigns and fixed-membership durable majority election certificates, automatic independent native-verifying checkpoint authority, signed-target strict-PQ follower, offline retry and restart, revocation, exact recovery and bounded native/SQL batch updates.

## Detailed documentation

- [Distributed system, MVCC and replica details](DISTRIBUTED_DETAILS.md)
- [Security, encryption and recovery details](SECURITY_DETAILS.md)
- [SQL, data types, indexes and schema details](SQL_DETAILS.md)
- [Distributed and recovery verification reports](TEST_REPORT_DISTRIBUTED.md)
- [Engine and SQL verification reports](TEST_REPORT_ENGINE.md)
- [SDK, platform and migration verification reports](TEST_REPORT_SDK.md)
- [Security and fault-injection verification reports](TEST_REPORT_SECURITY.md)

## မြန်မာလို အနှစ်ချုပ်

ATOM DB သည် Rust ဖြင့် ကိုယ်ပိုင်တည်ဆောက်ထားသော database engine ဖြစ်ပြီး SQLite၊ PostgreSQL၊ MySQL စသည့် database များကို အတွင်းမှာ ပြန်သုံးထားခြင်းမဟုတ်ပါ။

- Embedded mode တွင် ဖုန်း၊ ကွန်ပျူတာမှ internet မလိုဘဲ app ထဲမှာ သိမ်းနိုင်သည်။
- Server mode တွင် developer သည် ကိုယ်ပိုင် server မှာ ATOM DB တင်ပြီး client များနှင့် TLS ဖြင့် ချိတ်နိုင်သည်။
- Distributed mode သည် သူတို့ကိုယ်ပိုင် node များကြား data များ ခွဲသိမ်း/အတည်ပြုခြင်း ဖြစ်သည်။ ATOM DB ပိုင်ရှင်၏ server ကို မဖြစ်မနေ ဖြတ်သန်းခြင်း၊ user data ကို ပိုင်ရှင်ဆီ ပို့ခြင်း မလိုအပ်ပါ။

ယခု 0.4.2 Core SDK release သည် အများသုံး stable SDK release ဖြစ်ပြီး OS/CPU ၈ မျိုးအတွက် CI နှင့် checksum စစ်ဆေးပြီး ထုတ်ထားသည်။ [လုပ်ဆောင်မှု အခြေအနေ](IMPLEMENTATION_STATUS.md) နှင့် test မှတ်တမ်းများကို ကြည့်ပါ။


Database migration uses one auto-detect entry point for SQLite files and PostgreSQL/MySQL/MariaDB/MongoDB connection strings. See [Migration guide](MIGRATION_GUIDE.md) for supported native mappings, explicit compatibility reports, encrypted no-clobber verification and connector requirements. Source database engines are never used as ATOM DB storage.

မြန်မာ။ SQLite၊ PostgreSQL၊ MySQL/MariaDB နှင့် MongoDB မှ data ပြောင်းရွှေ့ရန် common auto detect migration tool ပါရှိသည်။ မကိုက်ညီသည့် SQL/index/constraint semantics များကို report ဖြင့် ဖော်ပြပေးသည်။

## License and business model

[Apache License 2.0](LICENSE) permits personal and commercial use, modification, bundling and redistribution under its conditions, including preserving applicable attribution and license notices. The license also includes a patent grant under its terms. Third-party software retains its own license. ATOM DB embedded and self-hosted core require no license key, paid account, internet connection or mandatory owner-operated server. No existing core feature is made paid by this license.

**Optional commercial offering:** [ATOM DB Studio Pro](https://atomdb.asia/studio-pro) is a separately licensed desktop management application with live subscription plans, verified owner-signed Windows and Linux x64 0.4.2 downloads, manual payment confirmation, and device-bound activation. macOS 0.4.2 Studio Pro is pending; older 0.4.0 technical previews failed launch and are not approved paid releases. Other offerings such as migration assistance, enterprise support, and managed hosting are proposed, not currently promised services. The Apache-licensed core remains available without purchase; customer databases stay on their own devices or servers.

မြန်မာ။ Apache 2.0 အောက်တွင် ကိုယ်ပိုင်သုံးခြင်း၊ စီးပွားဖြစ် App တွင် ထည့်သုံးခြင်း၊ ပြင်ဆင်ခြင်း၊ ပြန်လည်ဖြန့်ချိခြင်းတို့ကို သတ်မှတ်ထားသည့် license နှင့် attribution စည်းကမ်းများအတိုင်း အခမဲ့ ပြုလုပ်နိုင်သည်။ Embedded/offline နှင့် ကိုယ်ပိုင် server တွင် အသုံးပြုရန် account၊ license key၊ internet၊ ATOM ပိုင် server သို့ မဖြစ်မနေ ချိတ်ဆက်ရန် မလိုပါ။ Third-party library များသည် ၎င်းတို့၏ မူရင်း license ကို ဆက်လက်လိုက်နာရမည်။ [Studio Pro](https://atomdb.asia/studio-pro) ကို Windows နှင့် Linux x64 0.4.2 အတွက် သီးခြားဝယ်ယူအသုံးပြုနိုင်ပါသည်။ macOS Studio Pro 0.4.2 စစ်ဆေးမှု မပြီးသေး၍ ယခင် 0.4.0 technical preview ကို စမ်းသပ်ရန်သာ တင်ထားပါသည်။ App launch မအောင်သေးသောကြောင့် macOS အတွက် ဝယ်ယူခြင်း မပြုသင့်သေးပါ။ Support၊ deployment/migration အကူအညီနှင့် cloud hosting ကဲ့သို့ အခြားဝန်ဆောင်မှုများသည် လက်ရှိ အာမခံရောင်းချပေးထားသည့် service မဟုတ်သေးပါ။

### Historical earlier SDK CI artifacts (not 0.4.2 download links)

- [Windows ARM64](https://github.com/mratom1/ATOM-DB/actions/runs/52127138316/artifacts/17983411590), [Linux ARM64](https://github.com/mratom1/ATOM-DB/actions/runs/52127138316/artifacts/17983835954), [macOS Intel](https://github.com/mratom1/ATOM-DB/actions/runs/52127138404/artifacts/17983752464): native test and archive checksums verified.
- [Licensed Android AAR (ARM64-v8a/x86_64)](https://github.com/mratom1/ATOM-DB/actions/runs/52131615195/artifacts/17985095975): [actual API36 x86_64 runtime logs](https://github.com/mratom1/ATOM-DB/actions/runs/52131615195/artifacts/17984288556). [Licensed iOS XCFramework](https://github.com/mratom1/ATOM-DB/actions/runs/52130776453/artifacts/17985066477): actual ARM64 iPhone simulator C ABI PASS. Physical Android ARM64 and iOS devices remain unverified. The release manifest identifies exact contributing source commits and SHA-256 values.

## Developer installation

[Download current verified native SDK by OS/CPU](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2) or [use source from GitHub](DEVELOPER_QUICKSTART.md#direct-source--github-native-sdk-no-public-registry-required). Install [PyPI 0.4.2](https://pypi.org/project/atomdb-sdk/0.4.2/) with `python -m pip install atomdb-sdk==0.4.2` or [npm 0.4.2](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2) with `npm install @mratom/atomdb@0.4.2`. Offline Node fallback: `npm install https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-embedded-0.4.2-universal-616673b.tgz`. See [developer guide](DEVELOPER_QUICKSTART.md) · [မြန်မာ](DEVELOPER_QUICKSTART_MM.md). Historical 0.4.1/0.4.0 packages remain available.

မြန်မာ။ Package manager သို့မဟုတ် GitHub source/native SDK ဖြင့် ခေါ်သုံးရန် နည်းလမ်းနှစ်မျိုးရှိမည်။ လက်ရှိ OS အလိုက် native SDK release ကို ရယူ၍ တိုက်ရိုက် code တွင် အသုံးပြုနိုင်သည်။ Python သည် PyPI တွင် အသုံးပြုနိုင်ပြီ။ npm public registry နှင့် GitHub တွင် 0.4.2 Node SDK တင်ပြီး လက်တွေ့ install/စမ်းသပ်ချက် အောင်မြင်ထားသည်။ GitHub release မှ universal tarball ကို တိုက်ရိုက် install လုပ်လို့လည်း ရသည်။


**GitHub Python install (auto-select OS/CPU, hash-verified):**

```sh
python -m pip install --no-deps --require-hashes -r https://raw.githubusercontent.com/mratom1/ATOM-DB/main/release/python-requirements-0.4.2.txt
```

မြန်မာ။ GitHub မှ ကိုက်ညီသော Python wheel ကို အလိုအလျောက်ရွေး၍ install လုပ်နိုင်သည်။ Linux x64 တွင် command အစစ်နှင့် encrypted CRUD စမ်းအောင်ထားသည်။
