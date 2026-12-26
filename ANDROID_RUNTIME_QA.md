# Android native runtime QA (development 0.4.0)

Actual installed Android runtime verification of **previous exact verified main commit 61116092ac29bbd0691ac688acef664a67963d5e**, not the subsequent PITR/point-MVCC/routing continuation. Windows SDK/NDK installed locally, NDK 28.2.13676358, Android API 36 AndroidTV x86_64 AVD, WHPX acceleration. Emulator boot completed (ADB emulator-5554, ro.kernel.qemu=1). No new emulator image downloads, external service or paid CI.

Actual x86_64 Android Rust release/native JNI and disposable instrumentation app built, signed APK v1/v2/v3 verified, ADB install Success and cold launch Status ok. Unique native test marker:

`PASS run=f5410191f6234ff7a5afcd857dd97d8b abi=x86_64 api=36 native_abi=1 remote_cap=0 managed_cap_observed=1 encrypted_relational_CRUD/reopen/wrong_password/wrong_key/u64_max/Myanmar/blob/savepoint=exact encrypted_raw_CRUD/reopen/u64_max=exact; Android managed runtime not exercised`

- Android x86_64 native core SHA-256: `23336edb710f66297e75d06f01b7cfb0153f5ae38a493b64cc3f31f90f8744ca`.
- JNI shared object SHA-256: `a1d5ea090f76028d07cf00fa91b94cd1552e7f07b7329be4d92687b60443e0f2`.
- Disposable signed QA APK: 2,028,142 bytes, SHA-256 `d4ac8635d9b14f1991c625a5446240bd6d33c9113a3a31de199ed8a2fbf4cd05`.

Reproduce from the dedicated source harness `tools/qa/android_runtime_smoke.ps1` and `tools/qa/android_runtime_smoke_app/` (README). Uses actual native SDK, JNI and Java; not a mock database or SQLite underlying engine. Isolated test application package, no replacing user app/data. Includes real raw/relational read/write exact Unicode/BLOB/savepoint/wrong credential and offline reopen. Native Android remote capability zero; managed capability observed one under Unix build, but Android managed/journal/PITR durability not exercised and Java JNI does not expose that feature. Latest subsequent source, physical ARM64 Android runtime, iOS/macOS and Android power-loss crash durability not verified by this result. Do not describe emulator test as production device/certification.

QA emulator owned by this test was stopped by ADB after successful run, original QEMU gone, no ADB device remained. C: recovered 4,585,414,656 bytes free; D: 66,311,008,256 bytes free. No production signing or version change. Exact signed disposable app and QA evidence retained in the user's authorized file library (APK SHA and unique runtime marker above).

Baseline ARM64 cross-build (same verified 61116092... source) also passed offline Rust NDK + actual JNI compile, ELF64 AArch64 architecture, signed build-only disposable APK verified v1/v2/v3. Rust release 2m12s, core SHA-256 65d11c91379757e068e7b9a1f7c5c973785c6ef82d3b021648a180b374f9a2b3; JNI SHA-256 ec3cdd31280d0c45911cc2a90bef39ffc8f79b9d1ab15cc5babf524080e8086e; APK 1,913,463 bytes SHA-256 8f63a1ba397e594f827c2c73da542c39a1de97bafe55ca1d81dcb05ddc6cd2cc. **No ARM64 device/emulator runtime**; build/signature only. No additional emulator started.
