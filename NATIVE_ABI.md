# ATOM DB native C-compatible ABI v1

Engine product source version is 0.4.1; ABI retains its independent version 1. This is
the same independent embedded storage engine, not SQLite or another DB wrapper.
The C ABI exposes the already tested raw and relational engine, authenticated
encrypted open/create, full u64 record keys, typed prepared SQL parameters and
synchronous streaming callbacks. Existing v1/v2/ATOMENC1 files and catalog
versions remain unchanged.

## Distribution

The one source crate builds Rust rlib, dynamic C library and static C library.
Distribute the exact target binary and `include/atomdb.h` together:

| Platform | Native target(s) | SDK file |
|---|---|---|
| Linux | x86_64-unknown-linux-gnu / aarch64-unknown-linux-gnu | libatomdb.so / libatomdb.a |
| Windows | x86_64-pc-windows-msvc | atomdb.dll + atomdb.dll.lib / atomdb.lib |
| Android | aarch64-linux-android / x86_64-linux-android | libatomdb.so in matching ABI jniLibs directory |
| macOS | aarch64-apple-darwin / x86_64-apple-darwin | libatomdb.dylib / libatomdb.a |
| iOS | aarch64-apple-ios / aarch64-apple-ios-sim / x86_64-apple-ios | static libatomdb.a per device/simulator target |

This is a packaging layout, not a claim that every binary has been built or
runtime validated. See TEST_REPORT_SDK.md for exact evidence. Do not mix
architecture artifacts or device/simulator binaries. The Android file listed is a native library, not a complete released AAR. Dart FFI and Java JNI wrappers now exist and were executed on Linux; Dart also has earlier Windows evidence. Python, Go, Node, and C# embedded and strict TLS remote examples were executed on Linux. Native remote ABI extensions and explicit remote SQL batches are available; see SDK_GUIDE.md and TEST_REPORT_SDK.md for precise scope. Interactive multi-call native transactions, latest complete Android/iOS/macOS runtime, XCFramework and WebAssembly remain unverified. Raw calls perform the existing per-operation durable transaction; SQL supports atomic script, typed bound statement and scoped remote batch.

Build native platform: `cargo build --release --locked` with Rust >=1.90.
For Android use NDK clang linker for target/API level and `rustup target add`
then `cargo build --lib --release --locked --target aarch64-linux-android`
(or x86_64). For Apple, install matching Xcode/SDK and Rust targets then
`cargo build --lib --release --locked --target aarch64-apple-ios` or specified
simulator/macOS target. macOS can execute the C smoke on matching architecture;
manual `.github/workflows/apple-abi-validation.yml` is provided and is NOT
automatically dispatched. Runner and quota availability are not verified.

## Ownership, errors and threading

- Call `atomdb_abi_version` and require 1. Header and binary must correspond.
- Each successful `atomdb_open` returns a nonzero process-local monotonically
  allocated token, not a pointer. Close exactly once. Tokens are not persisted
  or transferable between processes. Invalid or closed tokens produce INVALID.
- Paths and SQL strings are UTF-8 and length-delimited. Password/key arrays
  belong to the caller; use caller-owned secure buffers and wipe after open.
  Password maximum 1024 bytes; optional key exactly 32 bytes. Reject mixing
  plaintext flags with credentials or encrypted mode without password.
  Create rejects existing file; open page_size must be zero.
- A C caller must supply valid aligned buffers and lengths, not invalid pointers,
  overlapping writable outputs or data races. Rust cannot validate arbitrary
  native addresses. All callback value/string/blob buffers are borrowed only
  for that synchronous callback; copy if needed. No Rust allocator ownership
  crosses the boundary. Callback should not throw exceptions, longjmp, panic
  or use retained pointers. Same handle reentry during callbacks returns BUSY.
- Distinct handle operations may run concurrently; operations on one handle
  use a nonblocking mutex. Existing engine file locks remain in effect. Close
  removes registry token while any operation holding its Arc can finish;
  coordinate close with running operations, don't call close from callbacks.
  Process must not unload the library with handles/operations outstanding.
- Return codes are stable named enum values; thread-local last error copies a
  bounded/truncated NUL-terminated string. It is overwritten by next ABI call
  on same thread, not shared between concurrent callers. Error text is not
  a stable machine-readable interface. A caught Rust unwind maps PANIC; handle
  may be poisoned and must close/reopen. Invalid pointers, abort, OOM and
  foreign callback exceptions cannot be made safe by catch_unwind.
- SQL callback emits COLUMNS, ROW, AFFECTED and final TRANSACTION notification
  (single text value commit/rollback). Earlier events provisional; nonzero
  cancellation before transaction resolution rolls back statement/script.
  Final transaction callback return ignored, since commit/rollback already
  occurred. Absence of final commit event means do not treat provisional
  callbacks as confirmed durable mutation. Null callback discards events.
  Callback/data conversion bounded by existing SQL/value limits; no returned
  billion-row collection. Cancellation is cooperative at emitted rows/events,
  not asynchronous cancellation of storage operations.

## C and other FFI integration

Build and run `sdk/c/smoke.c` on an isolated temporary directory; test
credentials are fixture-only and never use them in production. Linux:
```sh
cargo build --release --locked
cc -std=c11 -Wall -Wextra -Werror -Iinclude sdk/c/smoke.c -Ltarget/release -latomdb -Wl,-rpath,"$PWD/target/release" -o /tmp/atomdb-abi-smoke
dir=$(mktemp -d)
/tmp/atomdb-abi-smoke "$dir/raw.atomdb" "$dir/rel.atomdb"
```
Windows use MSVC C compiler and matching import library, copy DLL alongside
the smoke executable (UTF-8 source /utf-8). Android NDK compile the same
example against matching shared library, run on matching device/emulator
with local test path. The ABI header is C++ compatible; Rust consumers use
the native crate API instead of crossing ABI.

Dart/FFI, Python ctypes, C#, Go/cgo, JNI and Node-API can bind this contract.
Native wrappers must map pointer-sized size_t, uint64_t, struct alignment,
callback lifetimes and exact unsigned values; JavaScript Number/Dart signed
int or Java long cannot represent full u64 unsigned arithmetic without explicit
conversion. The shipped development wrappers described in SDK_GUIDE.md are not production-certified. Android and iOS app storage
permissions and file path resolution remain caller responsibilities.

Security boundaries and threat model inherited from SECURITY.md; ABI does not
make the library a sandbox. Untrusted native code or process memory can access
decrypted data. Never use hardcoded real credentials or send callback data to
untrusted consumers. No new storage format, no plaintext staging, no downgrade
path introduced by the ABI.

## မြန်မာလို အနှစ်ချုပ်

C-compatible ABI သည် Rust engine ကို အခြား language များမှ ခေါ်သုံးရန် interface ဖြစ်သည်။ မိမိ OS/CPU ကိုက်ညီသော native library ကိုသာ load လုပ်ပါ။ Handle၊ pointer၊ length၊ error code၊ result buffer ပိုင်ဆိုင်မှုနှင့် memory လွှတ်ပေးရမည့် စည်းမျဉ်းများကို လိုက်နာပြီး ABI version မကိုက်ညီသော library မရောသုံးပါနှင့်။

`atomdb_pq_owner_capability()` returns 3 with `pq-identity` (0 without).
`atomdb_pq_owner_keypair` creates 1184-byte public and 2400-byte private
owner buffers with caller-managed secure custody. New no-clobber
`atomdb_pq_only_create` and `atomdb_pq_only_open_anchored` support raw (0)
or relational (1) and require a trusted 112-byte external anchor on open.
`atomdb_capture_rollback_anchor` exports the exact committed anchor;
`atomdb_pq_only_rotate` rewraps to a new owner and returns its generation.
It does not change the DEK or erase snapshots. No remote or password fallback.
`atomdb_sql_batch_with_types` is an embedded relational atomic typed batch;
`atomdb_relational_generation` returns its native durable header generation.
All existing ABI1 signatures retained. See include/atomdb.h and SECURITY.md.

`atomdb_pq_fresh_copy(handle,destination,owner_public,owner_private,anchor_out)`
is additive. Source must be an ordinary open encrypted raw/relational file.
The new owner private credential is used locally only to prove actual reopen.
The function returns the exact new independent 112-byte trusted anchor; it
does not switch a managed service or overwrite the source.
