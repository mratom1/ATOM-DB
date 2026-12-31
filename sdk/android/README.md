# Native Java/Kotlin JNI SDK (engine source 0.4.2, ABI 1)

> **Published stable SDK 0.4.2** — [GitHub release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2), [npm](https://www.npmjs.com/package/@mratom/atomdb/v/0.4.2), [PyPI](https://pypi.org/project/atomdb-sdk/0.4.2/). Exact tested source `616673b`; eight native targets and Chromium/Firefox offline browser packages verified. Authenticated adaptive PQ compression is explicit opt-in for new PQ-only databases; old readers reject the new format at OPEN. Server/physical-device/other browser certification is separate.

The Java API calls the existing independent Rust native C ABI through a
thin standard JNI C adapter. No external storage engine, no separate format,
and no raw JNI modified UTF-8 encoding for data. Source-compatible with
Java 8 (built with --release 8 for library). Kotlin can call the Java API.
Actual Linux JVM JNI native execution verified. Published [0.4.2 AAR](https://github.com/mratom1/ATOM-DB/releases/download/sdk-0.4.2/atomdb-android-0.4.2.aar) includes ARM64-v8a and x86_64 libraries; API36 x86_64 emulator actual encrypted/PQ/adaptive runtime passed. Physical Android ARM64 devices, Kotlin-specific application compile and Windows JNI shim remain separate verification.

## Android project integration

Download the verified AAR above, add it to `libs/`, then `implementation(files("libs/atomdb-android-0.4.2.aar"))` in Gradle. The following source-build integration remains optional.

Add Java source in java/com/atomdb to Android module source path. Bundle
the matching actual ATOM DB native core libraries:
jniLibs/arm64-v8a/libatomdb.so and/or jniLibs/x86_64/libatomdb.so.
Configure externalNativeBuild.cmake to native/CMakeLists.txt and set
-DATOMDB_NATIVE_DIR=<directory with same ABI subfolders>. The adapter includes
repository include/atomdb.h; copy it in same relative layout or update include
path. Build adapter for exactly selected ABI, include libatomdb_jni.so in
the APK/AAR alongside libatomdb.so. Use consumer-rules.pro to prevent
obfuscation of JNI symbols/constructors/callbacks. Actual Android Gradle
plugin integration must be validated in target application; this source
package is not a binary AAR. Matching NDK API level/core library and Android
file paths/permissions remain developer responsibility.

Java example (Kotlin can call equivalent methods):

    import com.atomdb.AtomDatabase;
    import java.math.BigInteger;
    import java.nio.charset.StandardCharsets;
    import java.util.Arrays;

    byte[] pw = "example only".getBytes(StandardCharsets.UTF_8);
    try (AtomDatabase db = AtomDatabase.open(
        "/new/path/words.atomdb", true, true, true, 0, pw, null)) {
        db.sql("CREATE TABLE words (id UNSIGNED PRIMARY KEY, word TEXT)", null, null);
        db.sql("INSERT INTO words VALUES (?, ?)", new AtomDatabase.Value[] {
            AtomDatabase.Value.unsigned(BigInteger.ONE),
            AtomDatabase.Value.text("မြန်မာ")
        }, null);
        db.sql("SELECT * FROM words", null, ev -> {
            if (ev.kind == AtomDatabase.ROW) System.out.println(ev.values[1].asText());
            return true;
        });
    } finally {
        Arrays.fill(pw, (byte)0);
    }

- Raw put/get/delete/scan with BigInteger full u64 keys; RawVisitor receives
  signed long bits, convert with AtomDatabase.unsignedBits. Empty raw value
  is not null; null means missing.
- Typed SQL Value accepts signed long, unsigned BigInteger, finite double,
  boolean, UTF-8 String, exact byte[] and NULL. The callback copies each
  event from native memory. Java strings encoded/decoded with strict standard
  UTF-8; supplementary characters preserved. Caller owns copied arrays.
- Explicit AutoCloseable lifecycle. Operations synchronized for per-handle
  busy state, callback reentry rejected. Long calls should run on a dedicated
  worker thread, not Android UI thread. Native APIs are synchronous.
- False from streaming visitor cancels cooperatively. SQL rows/affected events
  provisional before final resolution. False/exception before final event
  rolls back; final callback outcome cannot undo committed/rolled-back data.
  If final callback throws, wrapper reports already-resolved exception.
  Low-level Java VM errors/OOM may occur even after commit; reopen/check if
  uncertain, never automatically repeat mutation solely because of callback
  failure.
- Native input buffers bounded and explicitly wiped/freed for password/key
  and binding bytes. Java byte arrays remain caller-owned, caller wipes if
  sensitive; VM memory copies and immutable strings cannot be guaranteed
  erased. Native engine encryption and file-lock/security semantics unchanged.
- R8/ProGuard use keep rules. Native library loading is System.loadLibrary
  ("atomdb") then "atomdb_jni". Both ABI-matched binaries must be available.

## Linux actual build/test

Set JDK to real JDK >=21 (the library is compiled --release 8, test uses
JDK 21 APIs), QA to a new output directory, and CORE to a verified Linux
libatomdb.so path. From repo root:

    mkdir -p "$QA/classes" "$QA/lib"
    cp "$CORE" "$QA/lib/libatomdb.so"
    cc -std=c11 -fPIC -shared -Wall -Wextra -Werror \
      -I"$JDK/include" -I"$JDK/include/linux" -Iinclude \
      sdk/android/native/atomdb_jni.c -L"$QA/lib" -latomdb \
      -Wl,-rpath,'$ORIGIN' -o "$QA/lib/libatomdb_jni.so"
    "$JDK/bin/javac" --release 8 -Xlint:all,-options -Werror \
      -d "$QA/classes" sdk/android/java/com/atomdb/AtomDatabase.java
    "$JDK/bin/javac" -Xlint:all -Werror -cp "$QA/classes" \
      -d "$QA/classes" sdk/android/test/com/atomdb/Smoke.java
    dir=$(mktemp -d)
    "$JDK/bin/java" -Xcheck:jni -Djava.library.path="$QA/lib" \
      -cp "$QA/classes" com.atomdb.Smoke "$dir"

See TEST_REPORT_SDK.md for actual evidence.

## မြန်မာလို အနှစ်ချုပ်

Android device ABI ကိုက်ညီသော native library နှင့် JNI wrapper သုံးပါ။ Database ကို app private storage ထဲ offline သိမ်းနိုင်သည်။ Runtime test report ကို စစ်ပါ။

The native JNI binding exposes `generatePqOwner`, `createPqOnly/openPqOnly`,
`captureRollbackAnchor`, `rotatePqOwner`, `sqlAtomicBatch` and native
generation to Java/Kotlin. The source bridge passed actual Linux desktop JVM
tests. New Android native `pq-identity` AAR must pass x86_64 emulator
runtime validation and ARM64 build checks; physical ARM64 is not yet tested.
