# Disposable actual Android/JNI runtime smoke

Scope is the exact reviewed 61116092 managed-durable release source, with SHA-256
`bc1bbea9d317e4130db39b8b579e0672e3ec64d16f4464c518760c9f75012340` for its
source ZIP. No native DB core or SDK changes. The app uses the actual existing
AtomDatabase.java, native atomdb_jni.c, and a tiny read-only capability probe.
It exercises local encrypted relational/raw CRUD, exact Myanmar/emoji/BLOB,
u64 max, rollback savepoint, close/reopen, wrong password and key rejection with
source hash unchanged, native integrity, and remote capability zero.
Android is Unix in this freeze: managed capability is logged if present but
managed cutover is not exercised by the existing Java API. Do not interpret
the capability bit or this test as managed Android durability certification.

## Existing Windows toolchain discovered

- Android SDK under `%LOCALAPPDATA%\Android\Sdk`.
- Installed NDK 28.2.13676358; build-tools 36.1.0; android-36 platform.
- Existing AndroidTV API36 x86_64 AVD; Android 36 images installed.
- Installed Rust targets x86_64-linux-android and aarch64-linux-android.
- Existing Java 17 and Rust MSVC toolchains; existing locked Cargo vendor archive.
- No connected emulator at discovery. Desktop transport disconnected before
  booting; cloud has no Android SDK/NDK/ADB/emulator or /dev/kvm. This source
  alone therefore is not a completed APK/runtime result.

## Run on a connected Windows QA host (PowerShell 7)

Use an already installed emulator. Pick only an emulator serial, never a physical
device or unrelated app. Keep all temporary files on D:. An existing AVD can be
booted read-only with snapshots disabled; inspect acceleration before launch.
The command intentionally does not create/download images or clear logs.

```powershell
$sdk = "$env:LOCALAPPDATA\Android\Sdk"
$env:TEMP = 'D:\ATOM-DB-Hardening-QA-20261226\temp'
$env:TMP = $env:TEMP
$env:ANDROID_HOME = $sdk
$env:ANDROID_SDK_ROOT = $sdk
& "$sdk\emulator\emulator.exe" -accel-check
& "$sdk\emulator\emulator.exe" -list-avds
# Only if AndroidTV is not already running; retain the launch log:
Start-Process -FilePath "$sdk\emulator\emulator.exe" -ArgumentList @(
  '-avd','AndroidTV','-read-only','-no-snapshot','-no-window',
  '-no-audio','-no-boot-anim','-gpu','swiftshader_indirect',
  '-memory','2048','-cores','2','-port','5554'
) -WindowStyle Hidden -RedirectStandardOutput 'D:\ATOM-DB-Hardening-QA-20261226\qa-emulator.log' -RedirectStandardError 'D:\ATOM-DB-Hardening-QA-20261226\qa-emulator.err'
& "$sdk\platform-tools\adb.exe" devices -l
& "$sdk\platform-tools\adb.exe" -s emulator-5554 shell getprop sys.boot_completed
```

Wait until sys.boot_completed is 1. From repository root, with a fresh D:
work directory and previously verified source ZIP and vendor:

```powershell
.\tools\qa\android_runtime_smoke.ps1 `
  -SourceZip 'D:\ATOM-DB-Hardening-QA-20261226\ATOM-DB-Source-0.4.0-Managed-Durable.zip' `
  -Vendor 'D:\ATOM-DB-Hardening-QA-20261226\vendor' `
  -Work 'D:\ATOM-DB-Android-61116092-QA' `
  -Serial emulator-5554 -Abi x86_64
```

The command builds Rust with the locked offline vendor, actual NDK JNI shared
libraries and Android Java class/dex, assembles with AAPT2, zipaligns, debug-signs
with a disposable key, installs only a previously absent package on the emulator,
launches the real Activity and checks a unique PASS/FAIL log ID. All build
outputs and fixture directories are isolated. It never erases an existing AVD,
app or logcat. A failed/interrupted run is retained for inspection; use a new
work directory and a clean disposable emulator session for a rerun (do not
overwrite existing app data). No network service or paid CI required.
Specify `-BuildOnly` to produce an APK without claiming runtime. The APK is
single-ABI; optional `-Abi arm64-v8a -BuildOnly` is cross-build only until a
matching emulator/device actually runs it.

Expected output `ACTUAL_ANDROID_RUNTIME_PASS=true` is emitted only after a
genuine Activity log PASS for this launch token; APK build or signature
verification alone is not a pass. Retain APK/linker hashes, runtime.log, ABI,
API level, signature output and stdout. Engine and Java managed/PQ features
outside this test remain unverified on Android.

## မြန်မာလို အနှစ်ချုပ်

Android native runtime စမ်းရန် fixture app ဖြစ်သည်။ Device/emulator နှင့် actual result ကို သီးခြားမှတ်တမ်းတင်ပြီး production application ဟု မယူဆပါနှင့်။
