# ATOM DB Dart / Flutter FFI SDK (0.4.2, native ABI 1)

> **Published stable SDK 0.4.2** — [GitHub release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2), [npm](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2), [PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/). Exact tested source `616673b`; eight native targets and Chromium/Firefox offline browser packages verified. Authenticated adaptive PQ compression is explicit opt-in for new PQ-only databases; old readers reject the new format at OPEN. Server/physical-device/other browser certification is separate.

This package binds the independent ATOM DB core, not an existing database
engine. Requires Dart 3.7+ with pinned ffi 2.2.0. Add a path dependency
pointing to sdk/dart. Build or obtain matching native library and package it.

Example:

    import 'dart:typed_data';
    import 'dart:convert';
    import 'package:atomdb/atomdb.dart';

    final library = AtomDbLibrary.load(path: '/path/to/libatomdb.so');
    final password = Uint8List.fromList(utf8.encode('example-only'));
    final db = library.open('/new/path/words.atomdb',
        create: true, relational: true, encrypted: true, password: password);
    try {
      db.sql('CREATE TABLE words (id UNSIGNED PRIMARY KEY, word TEXT)');
      db.sql('INSERT INTO words VALUES (?, ?)',
          params: [AtomUnsigned(BigInt.one), 'မြန်မာ']);
      db.sql('SELECT * FROM words WHERE id=?',
          params: [AtomUnsigned(BigInt.one)],
          visit: (event) {
            if (event.kind == AtomEventKind.row) print(event.values);
            return true;
          });
    } finally {
      db.close();
      password.fillRange(0, password.length, 0);
    }

- Windows pass atomdb.dll path or place it on loader search path. Linux/macOS
  matching libatomdb.so/libatomdb.dylib. Android package libatomdb.so in
  matching jniLibs/arm64-v8a or jniLibs/x86_64; load() selects platform library
  name. iOS requires static linking into executable before load() (process
  symbols). Apple execution not verified.
- Raw put/get/delete/scan uses BigInt keys preserving entire u64. get returns
  null for absent records; delete false if absent. Scan streams one copied
  value at a time; false stops. SQL accepts null, signed int, explicit
  AtomUnsigned(BigInt), finite double, bool, String, Uint8List. Native values
  copied before callback returns.
- Synchronous operations can be expensive, especially encrypted open and
  full checks. Flutter should use a dedicated isolate, create/open/close
  database there; never pass handles or callbacks across isolates.
- Explicit close required, no GC finalizer or async cancellation. Same-wrapper
  reentry blocked. No unbounded collection by default; applications retaining
  callbacks own that memory. See NATIVE_ABI.md for native lifetime contract.
- SQL callbacks prior to final transaction event provisional. False before
  resolution rolls back. Final commit/rollback event return ignored. Exceptions
  before resolution cause cancellation; final callback exception is reported
  distinctly as already resolved.
- Password/key caller-owned bytes copied into temporary native memory and
  wiped/freed afterward. Caller must wipe own buffers when no longer needed.
  Dart GC/runtime may copy managed bytes; no guarantee whole-process secure
  memory erasure. No credentials persisted by wrapper.
- No remote SDK, JS/WebAssembly, plugin/AAR, or Apple runtime claim.
  Developers bundle target library and set platform file locations.

Actual smoke from sdk/dart:

    dart pub get --enforce-lockfile
    dart analyze
    dart run test/smoke.dart /absolute/path/to/libatomdb.so
    dart compile exe test/smoke.dart -o /tmp/atomdb-dart-smoke
    /tmp/atomdb-dart-smoke /absolute/path/to/libatomdb.so

See TEST_REPORT_SDK.md for validated platforms.

## မြန်မာလို အနှစ်ချုပ်

Flutter/Dart တွင် sdk/dart ကို path dependency ထည့်၍ target OS native library load လုပ်ပါ။ AtomDbLibrary ဖြင့် database handle ဖွင့်ပြီး SQL/record API သုံးနိုင်သည်။

For mandatory PQ owner-only native storage use `generatePqOwner()`,
`createPqOnly/openPqOnly`, `captureRollbackAnchor()`, `rotatePqOwner()`.
`sql(...,atomicBatch:true)` uses one actual embedded transaction. See
test/pq_only.dart. Requires `pq-identity` native capabilities.
