# ATOM DB Dart SDK verification (0.4.0, ABI 1)

Base exact native ABI commit 8c8f73aac0df281267c22ee196ce6fe7986a8252,
tree 2f7cb902f5eb3f7361bdfa69213e84f79a069aac. No Rust/core/dependency or
storage-format changes. Native cross-platform tests documented in
NATIVE_ABI_TEST_REPORT.md. Parent independently verified Windows↔Android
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
