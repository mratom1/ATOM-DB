# Native C ABI verification (0.4.0, ABI 1)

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

## Windows and Android exact candidate verification

- Windows x86_64-pc-windows-msvc Rust 1.99.0 release locked offline full suite: 72 passed, zero failed, three intentional child helpers ignored. Exact candidate source matched. Actual C MSVC cl /std:c11 /utf-8 /W4 dynamic DLL smoke passed. atomdb.dll 620544 bytes; static .lib 15009834 bytes built, Windows static C consumer not tested. Cargo PDB output filename collision warning and Rust 1.99 fetch_update deprecation warning observed, not failures.
- Android NDK 28.2 API23 x86_64 and ARM64 ELF64 native dynamic library cross-build passed. x86_64 999136 bytes SHA256 f832d462c06432abf41599b5759c8273161a38a054dc54bbc11b1aa85eebb1e0; ARM64 SHA256 2729f7758e2b63733a44d8d80fead6ff32da83f5015bd8c84c1209f337da94f7. Actual NDK-compiled C client dynamically loaded library and ran on visible API36 x86_64 TV emulator; C ABI smoke passed. Rust FFI integration on emulator 3 passed, zero failed, 1.72s. ARM64 build only, not physical ARM runtime. macOS/iOS runtime/build not yet verified.
