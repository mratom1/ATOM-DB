# ATOM DB Java / JNI SDK actual verification (engine 0.4.0, ABI 1)

Base exact Dart checkpoint 1816766d8d10c21dcb975985c9afd5c1a594b9dd,
tree e1669cb23643a4033166a463c0f63dfb02830053. No Rust/core/dependency or
storage format changes. Native ABI Windows/Linux and Android x86_64 tests
in NATIVE_ABI_TEST_REPORT.md; Dart desktop tests in DART_SDK_TEST_REPORT.md.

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
