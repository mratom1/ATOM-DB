# SDK, platform and migration verification reports

Historical reports below retain their actual versions and measured/tested outcomes. The stable 0.4.2 [release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2) used exact source `616673b` and all 13 release workflows / 36 jobs passed; see [current feature matrix](CURRENT_FEATURE_MATRIX.md). The historical reports below retain their actual original version/scope; these release gates are not a universal production claim.

Consolidated from the original engineering documents. Detailed evidence, commands and historic scope remain below; current release status is in [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md) and [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md).

## Contents

- [Android Runtime Qa](#doc-android-runtime-qa)
- [Dart Sdk Test Report](#doc-dart-sdk-test-report)
- [Jni Sdk Test Report](#doc-jni-sdk-test-report)
- [Migration Test Report](#doc-migration-test-report)
- [Native Abi Test Report](#doc-native-abi-test-report)
- [Sdk Integration Test Report](#doc-sdk-integration-test-report)
- [Studio Test Report](#doc-studio-test-report)
- [Windows Hardening Qa](#doc-windows-hardening-qa)


---

<a id="doc-android-runtime-qa"></a>
## Android Runtime Qa

### Android native runtime QA (development 0.4.0)

Actual installed Android runtime verification of **previous exact verified main commit 61116092ac29bbd0691ac688acef664a67963d5e**, not the subsequent PITR/point-MVCC/routing continuation. Windows SDK/NDK installed locally, NDK 28.2.13676358, Android API 36 AndroidTV x86_64 AVD, WHPX acceleration. Emulator boot completed (ADB emulator-5554, ro.kernel.qemu=1). No new emulator image downloads, external service or paid CI.

Actual x86_64 Android Rust release/native JNI and disposable instrumentation app built, signed APK v1/v2/v3 verified, ADB install Success and cold launch Status ok. Unique native test marker:

`PASS run=f5410191f6234ff7a5afcd857dd97d8b abi=x86_64 api=36 native_abi=1 remote_cap=0 managed_cap_observed=1 encrypted_relational_CRUD/reopen/wrong_password/wrong_key/u64_max/Myanmar/blob/savepoint=exact encrypted_raw_CRUD/reopen/u64_max=exact; Android managed runtime not exercised`

- Android x86_64 native core SHA-256: `23336edb710f66297e75d06f01b7cfb0153f5ae38a493b64cc3f31f90f8744ca`.
- JNI shared object SHA-256: `a1d5ea090f76028d07cf00fa91b94cd1552e7f07b7329be4d92687b60443e0f2`.
- Disposable signed QA APK: 2,028,142 bytes, SHA-256 `d4ac8635d9b14f1991c625a5446240bd6d33c9113a3a31de199ed8a2fbf4cd05`.

Reproduce from the dedicated source harness `tools/qa/android_runtime_smoke.ps1` and `tools/qa/android_runtime_smoke_app/` (README). Uses actual native SDK, JNI and Java; not a mock database or SQLite underlying engine. Isolated test application package, no replacing user app/data. Includes real raw/relational read/write exact Unicode/BLOB/savepoint/wrong credential and offline reopen. Native Android remote capability zero; managed capability observed one under Unix build, but Android managed/journal/PITR durability not exercised and Java JNI does not expose that feature. Latest subsequent source, physical ARM64 Android runtime, iOS/macOS and Android power-loss crash durability not verified by this result. Do not describe emulator test as production device/certification.

QA emulator owned by this test was stopped by ADB after successful run, original QEMU gone, no ADB device remained. C: recovered 4,585,414,656 bytes free; D: 66,311,008,256 bytes free. No production signing or version change. Exact signed disposable app and QA evidence retained in the user's authorized file library (APK SHA and unique runtime marker above).

Baseline ARM64 cross-build (same verified 61116092... source) also passed offline Rust NDK + actual JNI compile, ELF64 AArch64 architecture, signed build-only disposable APK verified v1/v2/v3. Rust release 2m12s, core SHA-256 65d11c91379757e068e7b9a1f7c5c973785c6ef82d3b021648a180b374f9a2b3; JNI SHA-256 ec3cdd31280d0c45911cc2a90bef39ffc8f79b9d1ab15cc5babf524080e8086e; APK 1,913,463 bytes SHA-256 8f63a1ba397e594f827c2c73da542c39a1de97bafe55ca1d81dcb05ddc6cd2cc. **No ARM64 device/emulator runtime**; build/signature only. No additional emulator started.


---

<a id="doc-dart-sdk-test-report"></a>
## Dart Sdk Test Report

### ATOM DB Dart SDK verification (0.4.0, ABI 1)

Base exact native ABI commit 8c8f73aac0df281267c22ee196ce6fe7986a8252,
tree 2f7cb902f5eb3f7361bdfa69213e84f79a069aac. No Rust/core/dependency or
storage-format changes. Native cross-platform tests documented in
TEST_REPORT_SDK.md. Parent independently verified Windows↔Android
x86_64 encrypted .atomdb exchange in both directions, real native
rel-check one table/one row in each direction.

Linux x86_64 actual Dart SDK 3.14.5 stable official Dart archive;
published and downloaded SHA256 both
a3adc63537fd9b84a3cc53bd3efff002f9360afb73ca9da6c43e1295e1b1051c.
Dart ffi 2.2.0 pinned dependency, package checksum from pub lock
6d7fd89431262d8f3125e81b50d3847a091d846eafcd4fdb88dd06f36d705a45.
Used prior exact libatomdb.so SHA256
2becb1c77f2e28e09f87f79eabfe7ac22983ee69a7dd793847cc8b28a25e6716.

- dart pub get --offline: success after initial hosted resolution.
- dart format lib test: formatted; dart analyze: no issues found.
- dart run test/smoke.dart exact libatomdb.so: exit 0, Dart FFI smoke passed.
- dart compile exe test/smoke.dart -o /tmp/atomdb-dart-smoke; actual compiled
  AOT run against same library: exit 0, Dart FFI smoke passed.
- Smoke verified encrypted password+key raw/relational create, wrong password
  rejection, full u64 keys 0 and 2^64-1, exact Myanmar UTF-8 and empty value,
  ordered scan and cancellation, raw deletion, typed SQL with null, signed,
  unsigned, boolean, blob, real, text including injection-like text, copied
  callback values, final commit event, cancelled mutation rollback, callback
  reentry rejected, reopen and integrity.
- Windows installed Flutter Dart 3.11.0 exact same four code/manifest/test file hashes, dart pub get --enforce-lockfile, dart analyze no issues. Actual Windows DLL Dart JIT smoke and compiled AOT executable smoke both passed. Native DLL from prior exact ABI checkpoint, not external engine.
- Android native C ABI runtime previously verified on x86_64 API36 emulator, but Flutter app runtime blocked by PC C: disk exhaustion; do not claim Android Flutter runtime passed. Apple remains untested.


---

<a id="doc-jni-sdk-test-report"></a>
## Jni Sdk Test Report

### ATOM DB Java / JNI SDK actual verification (engine 0.4.0, ABI 1)

Base exact Dart checkpoint 1816766d8d10c21dcb975985c9afd5c1a594b9dd,
tree e1669cb23643a4033166a463c0f63dfb02830053. No Rust/core/dependency or
storage format changes. Native ABI Windows/Linux and Android x86_64 tests
in TEST_REPORT_SDK.md; Dart desktop tests in TEST_REPORT_SDK.md.

Linux x86_64 actual Amazon Corretto JDK 21.0.13.1 binary package
21.0.13.1.2, official pinned checksum verified
2aaa2a9a43143b20ff0b28c8d0da27407b97dc40b160d9a2f60a26965815e948.
Real existing independent native libatomdb.so SHA256
2becb1c77f2e28e09f87f79eabfe7ac22983ee69a7dd793847cc8b28a25e6716.

- C adapter compiled actual shared library using system cc -std=c11 -fPIC
  -shared -Wall -Wextra -Werror, JDK JNI headers and native C ABI header;
  dynamically links real libatomdb.so.
- Java API compiled --release 8 -Xlint:all,-options -Werror; smoke JDK21
  -Xlint:all -Werror. Final exact test source compiles without warnings.
- Actual java -Xcheck:jni -Djava.library.path=... com.atomdb.Smoke
  against two new encrypted databases: exit 0, JNI smoke passed, no strict
  JNI warnings. Verified exact password+key encrypted raw/relational opens,
  wrong password refusal, 0 and 2^64-1 keys, empty and missing raw value,
  ordered range callback/cancellation, raw deletion, exact Myanmar and
  supplementary emoji UTF-8, all supported typed values including NULL,
  blob with NUL/255, prepared injection-like text, commit notifications,
  cancellation and callback exception rollback, final-event exception
  cannot undo committed mutation, same-wrapper callback reentry rejected,
  encrypted reopen and integrity.
- Initial JNI smoke and final hardened smoke both executed successfully.
- Android JNI cross-build/runtime and Kotlin-specific compile NOT yet
  executed: connected PC C: disk-full, no cloud NDK or Android runtime set
  up. Source CMake and consumer R8 rules supplied; prior Android native
  ABI C/Rust results do not constitute JNI/Java or Kotlin runtime proof.
  Windows JNI and Apple JNI not tested. No binary AAR or production SDK claim.


---

<a id="doc-migration-test-report"></a>
## Migration Test Report

### SQLite migration and Python SDK verification
Linux x86_64, development native Rust release C ABI. Python stdlib sqlite3 is used only for source migration. The destination is the independently implemented native ATOM DB engine.

Actual five integration tests passed: encrypted migration with password + optional external key, two tables and two indexes, Unicode/emoji, integer/real/NULL/blob exact roundtrip, wrong password denied and existing destination preserved; unsupported defaults rejected; negative primary ID rejected; incompatible dynamic SQLite types rejected; schema-only plan includes similarly-named user table and leaves source unchanged. Source SHA-256 unchanged. Tests use the compiled native DLL/so, not mock storage.

Benchmark: 100,000 words + 2 category rows, two secondary indexes, encrypted destination. Actual 100,002 records and both tables verified row by row and integrity/reopen validated; source SHA-256 unchanged. SQLite source 10,760,192 bytes; ATOM DB destination 40,073,664 bytes; elapsed 7.406201 seconds; peak process RSS 104,304 KiB. Shared Linux environment, not equivalent storage benchmark: destination has encryption/COW overhead; source plaintext. Changing from 128 to 1024 rows/batch reduced the same checked destination to 28,931,280 bytes (27.8% smaller), 8.759021 seconds under concurrent regression load, peak RSS 107,776 KiB. The new default uses 1024 with extra token bounds and the same 2 MiB byte budget. Timing is not a controlled speed comparison. Further page packing, compaction and broader schema support are open. Reproduce via the fixture generator in tools/migration/test_sqlite_migration.py and migrate(), using the compiled library. 1M run executed with final 1024-row policy: 1,000,000 words plus 2 category rows, 2 tables, 2 secondary indexes, every row verified, native full check and close/reopen check passed, source SHA-256 unchanged. Source 111,448,064 B, encrypted destination 291,881,616 B, elapsed 134.285865 s, peak RSS 114,480 KiB. Shared tmpfs environment; some concurrent regression load; this is end-to-end copy, indexing, two native checks, verification and publication, not raw insert throughput. Other database engines not executed.


---

<a id="doc-native-abi-test-report"></a>
## Native Abi Test Report

### Native C ABI verification (0.4.0, ABI 1)

Base exact tree 25f2d5e6fa8af27881763a2b283ec1089c702fc0. Independent Rust
engine source; no external storage engine. No product version bump, no format
change. Linux x86_64 Rust 1.90.0 locked offline release, same no-LTO/8-unit
test profile as preceding checkpoints.

- `cargo check --offline --locked` passed.
- `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo build --release --locked --offline` passed, including CLI, native dynamic and static library.
- `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --test ffi -- --test-threads=1`: 3 passed, zero failed (2.93s). Includes encrypted password+key raw data, wrong credentials, full u64 keys, empty value, raw scan and cancellation, callback reentry BUSY, close/invalid handle, typed Unicode SQL and all supported scalar tags, embedded NUL blob, typed parameter injection-as-data, cancel mutation rollback, integrity, malformed lengths and thread-local diagnostic truncation.
- Actual native C executable compiled with system cc, `-std=c11 -Wall -Wextra -Werror`, linked real libatomdb.so and ran `sdk/c/smoke.c` against new temp databases. Exit 0, "C ABI smoke passed". Encrypted raw and relational create, raw u64::MAX read/scan/delete, wrong password failure, typed Myanmar SELECT, nonzero callback cancellation and integrity check.
- `nm -D --defined-only target/release/libatomdb.so` verified ten atomdb_* exported C symbols. Linux shared library ~948 KiB, static ~23 MiB with non-LTO QA profile; actual release size depends on profile/toolchain.
- Apple workflow manually dispatched only, no automatic Actions spending. Workflow exists but macOS/iOS runner execution not verified; no runtime guarantee.

- Full Linux release locked offline suite with the same profile flags: 72 passed, zero failed, three intentional crash-child helpers ignored (their parent recovery tests execute them). FFI integration 3 passed in 1.89s in the full suite. All preexisting storage, encrypted lifecycle, recovery, prepared SQL, indexes and text tests passed.
- Separately linked the actual static library: `cc -std=c11 -Wall -Wextra -Werror -Iinclude sdk/c/smoke.c target/release/libatomdb.a -lpthread -ldl -lm -o /tmp/atomdb-abi-static-smoke`. Same smoke exit 0, all actual checks passed.
- Linux shared library SHA256 2becb1c77f2e28e09f87f79eabfe7ac22983ee69a7dd793847cc8b28a25e6716; static archive 02dd726b960f1e5d9649627a029f49604a8ee109b027dae8c16579c49ff4f649 (QA profile).

#### Windows and Android exact candidate verification

- Windows x86_64-pc-windows-msvc Rust 1.99.0 release locked offline full suite: 72 passed, zero failed, three intentional child helpers ignored. Exact candidate source matched. Actual C MSVC cl /std:c11 /utf-8 /W4 dynamic DLL smoke passed. atomdb.dll 620544 bytes; static .lib 15009834 bytes built, Windows static C consumer not tested. Cargo PDB output filename collision warning and Rust 1.99 fetch_update deprecation warning observed, not failures.
- Android NDK 28.2 API23 x86_64 and ARM64 ELF64 native dynamic library cross-build passed. x86_64 999136 bytes SHA256 f832d462c06432abf41599b5759c8273161a38a054dc54bbc11b1aa85eebb1e0; ARM64 SHA256 2729f7758e2b63733a44d8d80fead6ff32da83f5015bd8c84c1209f337da94f7. Actual NDK-compiled C client dynamically loaded library and ran on visible API36 x86_64 TV emulator; C ABI smoke passed. Rust FFI integration on emulator 3 passed, zero failed, 1.72s. ARM64 build only, not physical ARM runtime. macOS/iOS runtime/build not yet verified.


---

<a id="doc-sdk-integration-test-report"></a>
## Sdk Integration Test Report

### Developer SDK integration checkpoint (0.4.0, development)

All executed with the actual independent native Rust ATOM DB, Linux x86-64. These are not mock SDKs or external database engines.

- Python embedded: existing 5 encrypted migration tests passed against latest native library. Native read-only SQL, bounded query/streaming, optional journaled mode; new remote SDK strict key challenge, actual owner write/read and reader denial for private table and writes, invalid key, native parsed remote read-only gate passed.
- Go 1.24.2 cgo: encrypted CRUD, Unicode/BLOB, savepoint, cancellation rollback, read-only gate, integrity, close/reopen, wrong password, DELETE passed. Actual remote fixture (strict TLS key login, owner insert/query, reader write/private-table denial) passed.
- Node 24.24.0 N-API: encrypted CRUD, UINT64 max, signed INT64 max via int64(), Unicode/BLOB, savepoint, cancellation, read-only gate, close/reopen/wrong password passed. Actual remote fixture owner/reader ACL and read-only gate passed.
- C# .NET 10.0.100: actual managed wrapper P/Invoke native encrypted CRUD, UINT64 max, Unicode/BLOB, savepoint, cancellation, read-only gate, reopen passed. Actual remote owner/reader hybrid TLS login and ACL passed.
- Java 21.0.13 JNI: library compiled --release 8, test compiled on Java 21, Linux JNI adapter and latest native library actual Smoke passed. Android device/AAR remains unverified here.
- Dart 3.11.0: locked FFI dependency, analyzer no issues, real JIT and compiled AOT executable smoke passed. Flutter/Android/iOS target runtime needs matching binaries and device QA.
- Actual loopback HTTP web-backend sample using Python native remote library, strict owner key login on journaled relational TLS server: bearer rejection, POST/GET/PATCH/DELETE and persistent data verified.

Remote credentials stay client side; TLS verified CA/hostname and strict hybrid mode by default, account ACL enforced by server, native callback caps and read-only parser gate. Remote statement outcomes uncertain on transport failure/cancellation, never blindly retry writes. Four remote language SDKs tested; Java/Dart remote wrappers not yet implemented. Production platform packaging, full extended typed value support in new wrappers, connection pooling and async operations remain pending.

#### Clean developer package install/usage

A fresh Linux consumer installed the bundled Python platform wheel offline without ATOMDB_NATIVE_LIBRARY and automatically loaded its native library; encrypted create/query passed. A fresh npm app installed local tarball offline, ran JS sample with bundled Node-API addon and native shared library, and pinned TypeScript 5.9.3 + Node type declarations compiled the TS sample. A fresh .NET consumer restored the local NuGet package with Linux x64 RID native asset and no library environment override, created/queried encrypted DB. Go local module quickstart, C and C++ compiled quickstarts, Java JAR quickstart, Dart package example analysis/run and Rust source example all executed against the actual native engine. Package copies include third-party dependency licensing inventory and SHA-256 manifest. This is a single Linux x64 binary developer bundle with local installables, not public registry publishing or Windows/Android package certification.

Final full Linux release server-pq core regression: 229 passed, 0 failed, seven intentional crash-child helpers ignored. Embedded-only and classical-server cargo check also passed. Source checksums and package ZIP CRC verified. Full package 27,140,975 bytes; optional static library omitted in dynamic-link kit 15,150,313 bytes. Full/dynamic contain the same tested language packages and native shared binary. No paid infrastructure, no public registry release.

#### Repository-wide continuation (development, version unchanged)

Rebuilt final hardened Linux x64 release with `cargo build --offline --locked --release --features server-pq --lib --bins`. Native library SHA-256 6e0bb46ecb847b4a94407f1c131eb27733fd60a0e65b38d0fff2f0bf6de3e18a. CLI SHA-256 150d06b6cf4b110e992f308d254f28b861a4ad148d23b23e3cf5944fcf9fc1fc. Server SHA-256 6e52e43a8b5bd44f4839519383c3c40ba26bdbe994e92542b0c5ec316dadfa4c. Existing C ABI symbols preserved; new strict-PQ certificate open and atomic remote batch symbols are additive.

Actual fresh Python wheel install (pip --no-index --no-deps --target), fresh local npm tarball install (npm install --offline --ignore-scripts), fresh local NuGet project package restore, each with no native library path override, verified encrypted database and exact Myanmar text roundtrip. Native C smoke, Java JNI -Xcheck:jni, Dart analyzer + actual local example, Go, Node, .NET embedded tests also passed. Actual loopback Python (atomic prepared multi-statement, error rollback, ACL), Go, Node and .NET remote tests passed; real HTTP backend bearer auth + remote CRUD passed. Strict ML-DSA certificate Python/C ABI and CLI test passed; see TEST_REPORT_SECURITY.md. Final built-library CSV/JSONL regression 8/8; see tools/migration/RECORD_MIGRATION_TEST_REPORT.md. The additional Python and C SDK capabilities are available; other language convenience wrappers still expose their previous remote API. Apple/Android/Windows latest builds not asserted.

Full hardened Linux native suite: 242 passed, zero failed, seven intentional crash-child helpers ignored; see TEST_REPORT_ENGINE.md. Windows exact current embedded MSVC type-check passed; full Windows link and runtime not claimed.

#### Managed data-key rotation and durable account activation checkpoint

Actual Linux x64 final managed release library SHA-256 24a06d3332ea17110d0400952b9707e64dcc233f5c825b0b573f8369cf1c6046; CLI d7a7907954a438e995722e799ae5ffcf805eecc374a0e28dcec40ac26772cb9a; server 06c59555ea9b1cc623342467bca13281ed5a37c838f2078daf4169715a73ed1b. C ABI and Python managed create/rotate/reopen passed exact max u64 and Myanmar text and stale credential rejection. Fresh pip wheel install without native library override passed actual managed rekey/reopen. Linux package rebuild includes Node tarball, Java JAR and NuGet; previous wrapper runtime evidence remains scoped to previous checkpoint. Actual strict certificate + managed DEK + durable account key rotation end-to-end with four clients and exact 202 rows across two rekeys passed; see TEST_REPORT_SECURITY.md. Linux CSV/JSONL eight and SQLite five actual migration tests passed against the current native library.

Current source Windows embedded MSVC release DLL and CLI built, actual 49 Rust tests passed (two intentional child fixtures), 13 Python migration tests passed. Real crash-child recovery, C11 dynamic ABI, Unicode/u64 encrypted CRUD, and fresh wheel consumer install passed. Final Windows DLL SHA-256 5114c4c2b1953e15f14b0b6c7559cadaf39720826475812dae3426f4c965f38d and CLI 485873ca0210d7512d501409b8635471896b6be95fba96165a89381905311708. Windows managed/remote capability=0, calls fail explicitly without creating destination or modifying local database; no Windows server or managed directory durability claim.

Current rebuilt Linux package also passed fresh local offline npm install (exact Myanmar update/read) and fresh local framework-dependent .NET consumer NuGet restore/run with automatic bundled native library resolution; RID-specific self-contained restore was not possible because offline runtime packs were unavailable. Current native remote SDK test command `python3 tools/qa/sdk_remote_e2e.py --library target/release/libatomdb.so --go <go> --node-addon <addon> --dotnet <dotnet> --languages python go node dotnet backend` exited 0: Python, Go, Node, C# actual hybrid TLS + AUTH3 owner/reader ACL, query/CRUD, and actual HTTP backend bearer/CRUD all passed. Strict certificate policy is separately tested with native Python/C; other wrapper convenience methods retain earlier hybrid transport default.

Final current checkpoint: `253 native Linux release tests passed; 0 failed; 10 intentional child helpers ignored` (actual parent crash tests executed), `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 CARGO_BUILD_JOBS=2 cargo test --offline --locked --release --features server-pq -- --test-threads=2`, exit 0. Transcript qa_reports/linux-managed-durable-test.txt. New 50,000-input coverage-feedback campaign exited 0, 2,448 reached guards, zero crashes (54.721s), same bounded seven targets; see TEST_REPORT_SECURITY.md. Not a security certification.

#### Generation PITR / point MVCC / static sharding continuation

Actual native release CLI and strict PQ server with authenticated physical redo archive passed. `python3 tools/qa/pitr_cli_e2e.py` used disposable raw and relational encrypted source databases, persistent guarded association, archived mutations and historical generation recovery. Unicode, max-u64, exact rows, schema and indexes, source/archived bytes unchanged, no-clobber, wrong key/minimum denial, ordinary source writes refused and output-inside-archive alias refused. `python3 tools/qa/pitr_server_e2e.py` passed actual strict PQ identity and owner-key login, 4 simultaneous authenticated clients / 40 prepared batch commits, exact generation advancement and external checkpoint export (local stdin, not network), durable AUTH3 activation/status, historical and newer generation exact independent recovery and actual restart verification. No source credentials required for recovered copy. Current dedicated archive open required; modern ordinary open refuses sidecar/marked source. Source marker must remain attached; old binaries/sidecar deletion outside supported model.

New Rust point transaction API, real benchmark and integration tests in DISTRIBUTED_DETAILS.md; Rust native range router and executable example with actual independent TLS servers in TEST_REPORT_DISTRIBUTED.md. All are opt-in scoped, not general SQL/OS/distributed completeness. Native point/Rust APIs and PITR CLI/server available; C/Python remote ordinary SQL can use PITR-enabled server, not a new direct C PITR or point API. Android actual x86_64 API36 installed-device emulator test on prior verified exact source 61116092... passed native JNI encrypted raw/relational CRUD, Unicode and reopen; see TEST_REPORT_SDK.md. Latest source needs matching Android runtime regression, physical ARM64 and Apple platforms not claimed.

Prior managed-dek and durable-account regression against current latest release binaries: tools/qa/durable_auth_managed_e2e.py, managed_local_sdk_e2e.py and managed_dek_e2e.py exited 0 (strict PQ clients, exact 202 rows, two rekeys, old session/verifier denial, native C ABI and Python managed max-u64/Unicode and restart). Four-language native remote SDK (Python/Go/Node/.NET) and actual HTTP backend bearer/CRUD script exited 0. Fresh package offline pip wheel installation without native path override passed local native and managed CRUD/rekey; fresh npm and NuGet consumer installs also passed exact Myanmar text. Current package includes earlier supported SDK artifacts plus Rust point and distributed example source and current PITR CLI/server binary. ARM64 Android baseline actual native/JNI cross-build + signed build-only APK passed, not ARM64 runtime; see TEST_REPORT_SDK.md.

Final current integration checkpoint: **271 Linux release native tests passed, zero failed, 12 intentional child fixture helpers ignored**, real parent process-abort tests ran. Command `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 CARGO_BUILD_JOBS=2 cargo test --offline --locked --release --features server-pq -- --test-threads=2` exit 0; qa_reports/linux-pitr-mvcc-distributed-full.txt. 50k actual current coverage-guided inputs, 2,443 reached guards, zero crashes; current native build and existing SDK integration plus earlier mentioned guards verified. Native release binary SHA-256 CLI 8ace311b062635790e8834e73036559a22c90209d8ab01e7274150ae18b1c664; server d3f78f4a9148e24172ed6eae7a15ab59c223142d73fa9905ca06378b9cf8d3ab; libatomdb.so 91c97ae5464d7d21acb4a8835bd2498d78fdf9060ac5ed576e0a5200e4faee54; current distributed client b68fac012e91546955514a43e936a8e3886c75ef07f20dc1a78317ef0f0a0cb2. Full current Windows/Android compile blocked by desktop disconnected; prior exact verified Windows embedded and Android x86_64 runtime/ARM64 crossbuild remain prior scoped evidence. Native storage format and version unchanged; not production certified.

Current recorded-time PITR continuation: native CLI raw/relational recorded-time restore, actual prior/current binary v1 compatibility, real strict-PQ remote 40-commit recorded-time recovery, 10M exact value checks and full 279-test regression verified. See TEST_REPORT_DISTRIBUTED.md. Native Rust/CLI time APIs only; other SDK wrappers unchanged.


---

<a id="doc-studio-test-report"></a>
## Studio Test Report

### Pagination, query control and Windows Studio checkpoint — 0.4.0 (unreleased)

#### Executed checks

- Linux stable Rust 1.90 release with server: 217 passed, zero failed, six intentionally skipped crash-child helpers. C ABI smoke includes real encrypted backup/restore, metadata and parsed read-only SQL. Native relational TLS integration: 14 tests.
- Windows x64 stable Rust 1.99: locked native release DLL compiled. Flutter analyze: no issues. All four Flutter tests passed with the actual DLL, including GUI encrypted create, table creation, record insert/edit/delete, lock and bad-password denial; native owner reauth/CRUD/backup/restore; native read-only plaintext; responsive home. Windows x64 runner built and launched, responding. Custom transparent atom/database emblem is embedded in executable ICO and displayed through UI PNG.
- Full Windows Rust test build attempted but failed due host resource/compiler crash; not claimed as passed. Android, Apple and Linux GUI builds not verified in this checkpoint. No user data touched. Windows package SHA256: f76df6bfe12fab3079ec3ae7f4ea07e8d8c669703c6043142caf3771d8c97755. Source export SHA256: f1f06f32a1c63d8101177c6f2f2e1a9f4d8bf1bb6a1ec750582b14eb17fd6dd7.

#### Pagination benchmark

Encrypted synthetic table, unsigned id and v, 1,000,000 rows, 41,972,088 bytes. 100 rows starting at 999,000, 32 samples: OFFSET P95 351.044387 ms, primary-key cursor P95 0.139050 ms. 100k fixture 30.360656 and 0.142004 ms respectively. Exact requested rows validated. Shared Linux tmpfs, not physical SSD or generalized production latency. Reproduce with examples/pagination_bench.rs.

Query deadlines and work limits are cooperative, not hard disk-I/O caps. Remote defaults 30 seconds and 10 million logical work units; local cancellation supported. Complex remote ASTs remain fail-closed until authorized.

Local owner verification is cryptographic credential possession, not proof of legal identity. No password stored. Plaintext file has no cryptographic owner protection; Studio parses single read-only statements in native code and denies mutation. OS permission, trusted endpoint, trusted backup and independent security review remain required. Server role separation and non-Windows Studio packaging remain open.


---

<a id="doc-windows-hardening-qa"></a>
## Windows Hardening Qa

### Current hardening source Windows verification

2026-12-26. Actual user Windows x64 device; preinstalled Rust 1.99.0 MSVC, VS 18 BuildTools 14.50.35717. Exact current source code transferred in an isolated archive (SHA256 815aa5e7c4f942d0f1b61c81ba53eaa9b85c59968b7a20142d5916a79d14c91e; its documentation snapshot preceded final Linux results). Complete locked Cargo vendor archive resolved offline; D: isolated workspace, temp, Cargo home and target. No user data removed or OS/toolchain installed.

Executed `cargo metadata --locked --offline` successfully. Actual `cargo check --release --locked --offline --no-default-features --lib --bin atomdb` succeeded (12.50s, exit 0). Existing `AtomicU64::fetch_update` deprecation warning on Rust 1.99, not a failure on pinned 1.90. The first full build was interrupted before code generation/linking because C: free space was zero bytes (subsequently fluctuated from 4 KiB to 302 MiB). D: had about 72.8 GB free. No current Windows DLL/CLI full link, JNI or Windows runtime crash test is claimed. This is a real cross-platform compile/type check, not a Windows runtime validation or release artifact. Prior Windows runtime/Studio tests are scoped to earlier source checkpoints.

Exact continuation is a full MSVC release no-default-features library/CLI link and focused runtime/ABI/storage/hostile/snapshot tests after adequate Windows OS volume free space is restored. Strict PQ Windows build and native package still separate; journal directory durability is currently Unix-only. macOS/iOS hardware and Android latest runtime verification remain untested.

#### Follow-through after OS free-space recovered

The initial interrupted link was not a failure of the engine. C: recovered to approximately 6.16 GB free and remained stable; all build, temporary and package paths stayed on D:. Re-ran the actual release library and CLI builds on the exact f1561050 native source with preinstalled Rust 1.99.0 MSVC, offline vendored dependencies, one job, release LTO disabled and codegen units 8. Native library built in 32.74s; CLI in 2.83s; both exit 0. Actual Windows runtime target suites: **68 passed, zero failed, two intentional child crash helpers ignored**. Includes FFI, hostile files, snapshot, storage, backup, credential rotation, encrypted live/recovery, property model and savepoints. Real plaintext and encrypted child-process abrupt-exit recovery and Windows encrypted external-write lock passed. Dynamic C11 ABI smoke compiled /W4 /WX /utf-8 and executed with actual atomdb.dll. CLI encrypted schema, nested savepoint rollback/commit, exact Myanmar SELECT and integrity check passed.

Actual Windows Python migration exposed a Windows CRT flush defect: os.fsync on read-only private-stage descriptors failed (Errno 9), with no destination published. Both migration tools now use r+b solely for fsync before no-clobber publication; no bytes overwritten. SQLite tests now explicitly close fixture connections after transactions to permit Windows cleanup. Re-tested CSV/JSONL 8/8, SQLite 5/5, zero failures. Fresh offline-installed Python wheel automatically loads native Windows DLL, encrypted Unicode and unsigned-64 CRUD passed.

Verified package native source f156105090553a6b347e4c4e774cfc1aace46a0a, with three explicitly tested Python-only portability patches. Windows embedded-only SDK: `ATOM-DB-Developer-SDK-0.4.0-windows-x64-Embedded-Hardening.zip`, 7,654,741 bytes, SHA-256 dbab2a6fd84be33abef8488fb0c59557a62e7a2263f961595b1ad027e8128588. DLL SHA-256 9df5b1f64e43fec4340c39d17bd162130439805243b00ce6280acfd742617109; CLI SHA-256 e3181c46352b8443341b83cb49af01ba28a2a9dc36904410f404695797db81d6. Includes import/static libs (static linkage not tested), Windows wheel, migration fixes and QA logs. Remote/PQ server capability 0 on this package; Windows server/PQ and authenticated intent journal crash durability not claimed.

#### Managed/durable continuation native Windows embedded verification

Exact frozen native source archive SHA-256 8cf8f5e0341a985a090fb22e8e594f11a2cc3c5edb2511a9058b6a07ec81c525. Windows x64 MSVC offline locked release no-default build: check 7.79s, library 29.62s, CLI 23.65s, all exit 0. Actual Rust tests: storage 19, FFI 11, hostile files 5, snapshot 6, encrypted live 8 = **49 passed, zero failed, two intentional crash-child helpers ignored**. Actual plaintext/encrypted subprocess-abort crash recovery and external Windows exclusive lock passed. C11 /W4 /WX /utf-8 dynamic DLL link + run passed. Eight CSV/JSONL + five SQLite migration Python tests passed. Local encrypted exact u64 and Myanmar CRUD/reopen, fresh wheel install and auto native discovery passed. Native managed and remote capability bits both zero; unsupported managed open/rotation/checkpoint and CLI key generation explicitly denied without destination creation or existing DB modification. Binary SHA-256 after test relink: DLL 5114c4c2b1953e15f14b0b6c7559cadaf39720826475812dae3426f4c965f38d (1,406,464 bytes); CLI 485873ca0210d7512d501409b8635471896b6be95fba96165a89381905311708 (1,606,656 bytes). Windows embedded SDK ZIP verified 193 files/per-file manifest and CRC: 7,640,798 bytes, SHA-256 3f27204742e22884a0e604213942947d4b0b826685dbee011a83ef53c44d30bb. No Windows managed directory durability, remote/PQ server, or Apple/Android exact latest runtime certification.

## မြန်မာလို အနှစ်ချုပ်

SDK/platform ရလဒ်များကို အမှန်တကယ် run ခဲ့သော OS၊ native library၊ CLI နှင့် app အလိုက် ခွဲထားသည်။ Compile အောင်ခြင်းနှင့် real device runtime အောင်ခြင်း မတူပါ။ မိမိ platform နှင့် binary ကိုက်ညီမှုကို စစ်ပါ။

## Current-source cross-target embedded Rust checks — 2026-12-26

Executed `cargo check --release --locked --no-default-features --lib --target TARGET` using Rust 1.90, actual installed target standard libraries, same cumulative inherited/covered/heartbeat/auto-election + dense native candidate (not later draft source). Cross-check is type/cfg/dependency verification, **not** final linked SDK binaries, package validation or device runtime.

| Target | Actual result |
|---|---|
| x86_64-pc-windows-msvc | PASS |
| aarch64-linux-android | PASS |
| x86_64-linux-android | PASS |
| aarch64-apple-darwin | PASS |
| aarch64-apple-ios | PASS |
| aarch64-apple-ios-sim | PASS |
| wasm32-unknown-unknown | FAIL: getrandom unsupported target configuration (no browser storage/runtime claim) |

Exact exit codes and compiler output: `qa_reports/combined-platform-cross-check-20261226.txt`. This extends compile evidence without changing previous verified Windows and Android runtime claims, and does not certify Apple runtime. Windows MSVC linker/SDK, Android NDK/device/emulator, Xcode SDK and Apple runtime must still be validated independently.

### မြန်မာလို OS နှင့် SDK စမ်းသပ်မှု
Cloud တွင် target standard library များကို အမှန်တကယ် download/install လုပ်ပြီး Windows x64 MSVC၊ Android ARM64/x86_64၊ macOS ARM64၊ iOS device/simulator ARM64 အတွက် independent embedded Rust library ကို compiler အဆင့် type/cfg/dependency check လုပ်ခဲ့သည်။ Target ခြောက်ခုစလုံး exit 0 ဖြစ်သည်။ ဒီစမ်းသပ်မှုသည် binary link လုပ်ခြင်း၊ Windows installer/APK/XCFramework package ထုတ်ခြင်း၊ device ပေါ် runtime စမ်းခြင်း မဟုတ်ပါ။ Browser wasm32-unknown-unknown မှာ random source dependency မထောက်ပံ့သေးသော error ဖြစ်သည်။ Locking၊ encryption randomness နှင့် file-system semantics ကို လုံခြုံစွာ ထိန်းနိုင်သည့် WASM/WASI integration သီးခြားလိုပါသည်။

WASI preview1 continuation: actual `cargo check --release --locked --no-default-features --lib --target wasm32-wasip1` and `cargo build --release --locked --no-default-features --bin atomdb --target wasm32-wasip1` both passed. The linked .wasm CLI ran under Node v24 WASI and printed help. Actual database create failed closed with “operation not supported on this platform”; no file-lock bypass and no successful database runtime claimed. Logs `qa_reports/wasi-cross-check-20261226.txt`, `wasi-build-20261226.txt`, `wasi-runtime-20261226.txt`. WASI host locking/durability integration is a genuine blocker, distinct from browser WASM.

မြန်မာလို — wasm32-wasip1 format .wasm အဖြစ် CLI ကို တကယ် compile/link လုပ်နိုင်ပြီး Node WASI တွင် help အမှန်ပေါ်ခဲ့သည်။ သို့သော် actual database create တွင် platform မှ operation မထောက်ပံ့သော error ပြန်လာ၍ လုံခြုံရေး file-lock ကို ဖြုတ်မထားပါ။ WASI runtime DB အောင်သည်ဟု မဆိုနိုင်သေးပါ။ Browser WASM နှင့် WASI target သီးခြားဖြစ်သည်။

### Verified additional OS checkpoint — 2026-12-27

- Android run [52128228399](https://github.com/mratom1/ATOM-DB/actions/runs/52128228399) succeeded. AAR contains ARM64-v8a and x86_64 core and JNI ELF binaries, Java classes and R8 rules. Downloaded AAR and QA APK checksums verified. API36 emulator actual PASS for encrypted relational/raw CRUD/reopen, invalid credentials, u64 max, Myanmar/blob/savepoint. Managed capability was observed, not exercised; physical ARM64 untested.
- Native [Linux ARM64 and Windows ARM64](https://github.com/mratom1/ATOM-DB/actions/runs/52127138316) both passed. Downloaded inner archives and 103/96 individual file SHA-256 checksums verified. Native [macOS Intel](https://github.com/mratom1/ATOM-DB/actions/runs/52127138404) passed, downloaded archive and 101 individual file SHA-256 checksums verified. Older macOS ARM64 9041dc4 core passed.
- iOS static libraries all three target architectures compiled. Xcode lipo packaging failed because input archive was positioned after -verify_arch; script corrected to use input first, with a fresh actual CI run required. No simulator or device pass claimed yet.
- WASI host-lock proof of concept compiled but refused actual DB create because the WASI guest's virtualized inode/device identity did not match the host. No ineffective lock fallback was enabled.
- Apache-2.0 selected for the project; source license, notices, package metadata and binary packaging updated. New license-bearing binaries require actual successful CI; previous binary artifacts are historical test evidence only.

မြန်မာ။ Windows/Linux ARM64၊ macOS Intel တို့တွင် native SDK runtime နှင့် archive တစ်ခုလုံး၊ ဖိုင်တစ်ဖိုင်ချင်း checksum စစ်ဆေးအောင်မြင်သည်။ Android AAR တွင် architecture နှစ်မျိုးပါပြီး x86_64 emulator အစစ်တွင် encrypted CRUD၊ Myanmar၊ password/key မှားခြင်းတို့ကို စစ်အောင်ထားသည်။ Android ARM64 ဖုန်းအစစ် မစမ်းရသေးပါ။ iOS static library အားလုံး compile အောင်ပြီး packaging အမှားပြင်ထားသော်လည်း simulator စစ်ဆေးချက် မပြီးသေးပါ။ WASI သည် host lock မသေချာလျှင် လုံခြုံစွာ ရပ်တန့်ထားသည်။ Apache-2.0 license တရားဝင် ထည့်ထားပြီး package အသစ်များကို CI အောင်သည့်အခါမှ အတည်ပြုမည်။

### Licensed native SDK verification — 2026-12-27

All eight explicitly scoped embedded SDK packages completed actual CI and were independently downloaded, outer SHA-256 verified, and internal archive checksums/notices verified. Desktop native packages: Linux and Windows x64 ([52130776411](https://github.com/mratom1/ATOM-DB/actions/runs/52130776411)), Linux and Windows ARM64 ([52130776456](https://github.com/mratom1/ATOM-DB/actions/runs/52130776456)), macOS Intel and ARM64 ([52130776453](https://github.com/mratom1/ATOM-DB/actions/runs/52130776453)). Apple iOS XCFramework same successful run: static ARM64 device and ARM64/x86_64 simulator slices; actual ARM64 iPhone simulator reported **C ABI smoke passed** in the shipped archive. Android license ZIP metadata corrected for pre-1980 third-party notice timestamps (bytes preserved), run [52131615195](https://github.com/mratom1/ATOM-DB/actions/runs/52131615195) passed APK consuming AAR on API36 x86_64 emulator; checked ELF both ABIs, project/dependency notices, both APK/AAR SHA-256 and runtime marker. Android physical ARM64 and iOS physical device, iOS x86_64 simulator runtime, full remote/managed/mobile Studio/runtime parity and browser OPFS/WASM remain unverified or unimplemented. No production certification. All eight archives have Apache-2.0 and applicable dependency notices; exact package source commits and artifact digests are recorded by the release verification manifest.

မြန်မာ။ Windows/Linux x64၊ ARM64၊ macOS Intel၊ ARM64၊ Android AAR နှင့် iOS XCFramework စုစုပေါင်း native embedded SDK package ၈ မျိုးစလုံး CI အောင်ပြီး archive checksum၊ ဖိုင်တစ်ခုချင်း checksum နှင့် license/notice များကို စစ်ပြီးဖြစ်သည်။ Android API36 x86_64 emulator နှင့် iPhone ARM64 simulator အစစ်တွင် run စမ်းအောင်သည်။ ဖုန်းအစစ်၊ iOS Intel simulator runtime၊ production signing၊ Studio/server ပါဝင်သော full deployment နှင့် browser WASM ကို သီးခြားမပြီးသေးပါ။ Native SDK အောင်မြင်ခြင်းကို full production certification ဟု မသတ်မှတ်ပါ။

### Public npm distribution verification — 2026-12-27

All six Node-API platform consumers and universal package passed [CI](https://github.com/mratom1/ATOM-DB/actions/runs/52139323293); fresh Linux consumer installed the published 0.4.0 from npm and verified encrypted CRUD, UINT64 max, Myanmar Unicode/emoji, blobs, savepoints, wrong password, reopen, and embedded-only remote rejection. Published universal tarball SHA-256: `b3c9f4de2bb8363c31d4be47c601463ed2ec1ea15f45e153e1534f4371627f4a`.

မြန်မာ။ npm public registry မှ တိုက်ရိုက် install လုပ်ပြီး real native engine ဖြင့် စမ်းအောင်သည်။

### Strict-PQ remote metadata and direct CRUD — 2026-12-28 MMT

Linux x64 Rust 1.90.0 server-pq debug build with only Argon2/blake2 dependencies optimized; unchanged security settings. Executed `python3 tools/qa/studio_remote_catalog_e2e.py --bin-dir target/debug`: PASS (real loopback strict ML-DSA-65 TLS, owner/scoped reader/writer, ACL-filtered pagination, private metadata/global status/DDL denied, parameterized Myanmar CRUD and unchanged original records). `cargo test --locked --features server-pq --config 'profile.dev.package.argon2.opt-level=3' --config 'profile.dev.package.blake2.opt-level=3' --test studio_metadata --test ffi -- --test-threads=1`: 16 passed, 0 failed. Actual matching native remote Dart consumer validated strict credential/certificate failures, visible authorized table and all CRUD operations. No remote DDL or production release assertion. Existing PyPI/npm 0.4.0 embedded packages unchanged.

မြန်မာ။ Cloud Linux QA မှာ server အစစ်နှင့် TLS၊ permission၊ လိုအပ်သော metadata/CRUD ကို စစ်ပြီး အောင်မြင်သည်။ Local native regression ၁၆ ခု အောင်သည်။ Embedded package version မပြောင်းထားပါ။ Production installer သို့မဟုတ် အခြား OS runtime အောင်မြင်မှုဟု မဆိုပါ။

### Interactive remote session timeout
The previous short I/O deadline also disconnected authenticated interactive SQL clients between requests. A bounded relational-only idle wait now preserves the original frame/handshake budgets and raw protocol, with a programmatic setter rather than a breaking addition to the public Options struct. The strict-PQ catalog fixture verifies a query succeeds after six seconds of inactivity with an eight-second configured idle limit, and the connection expires after a longer wait. Rust integration verifies preservation of table ACL and bounded shutdown with an idle authenticated client.

### 2026-12-29 actual Linux mandatory PQ owner SDK regression
Native Rust built with `--features pq-identity`, ABI 1, owner capability 3.
Actual C, Go 1.24.0, .NET 10.0.405, Dart 3.14.5, Temurin Java 21.0.13.1/JNI,
Python and Node native tests passed: ordinary encrypted CRUD remains working;
mandatory PQ-only owner rewrap, wrong owner/password, stale anchor, typed
atomic batch rollback and exact integrity were exercised in language-specific
tests. Python and Node packages were installed from local binaries in fresh
consumer environments (commit 8297ff6731496f7a54dda52260f15dadaa2cf249).
Windows/macOS/Android/iOS new binary builds and runtimes must be verified
by their new CI runs; Linux JVM does not establish physical Android runtime.
See `qa_reports/pq3-*-linux.txt` for actual output.

Fresh DEK/identity verified new PQ owner copy now also passed in the actual
Linux native C, Python, Node, Go, .NET, Dart and Java/JNI SDKs, including
no-clobber and exact snapshot anchor/source check. Tests use native locks
and independent captured anchors; the .NET fixture originally attempted
to read the locked source directly and was corrected to compare exact
native anchors instead. No physical Android/Apple fresh-copy claim.
See `qa_reports/final-pq-*-linux.txt`.
