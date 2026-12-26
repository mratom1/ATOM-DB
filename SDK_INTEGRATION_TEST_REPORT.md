# Developer SDK integration checkpoint (0.4.0, development)

All executed with the actual independent native Rust ATOM DB, Linux x86-64. These are not mock SDKs or external database engines.

- Python embedded: existing 5 encrypted migration tests passed against latest native library. Native read-only SQL, bounded query/streaming, optional journaled mode; new remote SDK strict key challenge, actual owner write/read and reader denial for private table and writes, invalid key, native parsed remote read-only gate passed.
- Go 1.24.2 cgo: encrypted CRUD, Unicode/BLOB, savepoint, cancellation rollback, read-only gate, integrity, close/reopen, wrong password, DELETE passed. Actual remote fixture (strict TLS key login, owner insert/query, reader write/private-table denial) passed.
- Node 24.24.0 N-API: encrypted CRUD, UINT64 max, signed INT64 max via int64(), Unicode/BLOB, savepoint, cancellation, read-only gate, close/reopen/wrong password passed. Actual remote fixture owner/reader ACL and read-only gate passed.
- C# .NET 10.0.100: actual managed wrapper P/Invoke native encrypted CRUD, UINT64 max, Unicode/BLOB, savepoint, cancellation, read-only gate, reopen passed. Actual remote owner/reader hybrid TLS login and ACL passed.
- Java 21.0.13 JNI: library compiled --release 8, test compiled on Java 21, Linux JNI adapter and latest native library actual Smoke passed. Android device/AAR remains unverified here.
- Dart 3.11.0: locked FFI dependency, analyzer no issues, real JIT and compiled AOT executable smoke passed. Flutter/Android/iOS target runtime needs matching binaries and device QA.
- Actual loopback HTTP web-backend sample using Python native remote library, strict owner key login on journaled relational TLS server: bearer rejection, POST/GET/PATCH/DELETE and persistent data verified.

Remote credentials stay client side; TLS verified CA/hostname and strict hybrid mode by default, account ACL enforced by server, native callback caps and read-only parser gate. Remote statement outcomes uncertain on transport failure/cancellation, never blindly retry writes. Four remote language SDKs tested; Java/Dart remote wrappers not yet implemented. Production platform packaging, full extended typed value support in new wrappers, connection pooling and async operations remain pending.

## Clean developer package install/usage

A fresh Linux consumer installed the bundled Python platform wheel offline without ATOMDB_NATIVE_LIBRARY and automatically loaded its native library; encrypted create/query passed. A fresh npm app installed local tarball offline, ran JS sample with bundled Node-API addon and native shared library, and pinned TypeScript 5.9.3 + Node type declarations compiled the TS sample. A fresh .NET consumer restored the local NuGet package with Linux x64 RID native asset and no library environment override, created/queried encrypted DB. Go local module quickstart, C and C++ compiled quickstarts, Java JAR quickstart, Dart package example analysis/run and Rust source example all executed against the actual native engine. Package copies include third-party dependency licensing inventory and SHA-256 manifest. This is a single Linux x64 binary developer bundle with local installables, not public registry publishing or Windows/Android package certification.

Final full Linux release server-pq core regression: 229 passed, 0 failed, seven intentional crash-child helpers ignored. Embedded-only and classical-server cargo check also passed. Source checksums and package ZIP CRC verified. Full package 27,140,975 bytes; optional static library omitted in dynamic-link kit 15,150,313 bytes. Full/dynamic contain the same tested language packages and native shared binary. No paid infrastructure, no public registry release.
