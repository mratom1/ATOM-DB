# ATOM DB 0.4.0 — tested security and query checkpoint
Base commit 0b5d7ba19c062f273fc6f640c54f52aa698abd5e. Existing v1/v2 format readers retained. No production/release certification.
Test environment: x86_64 Linux cloud, Rust 1.90.0 (1159e78c4), disposable local synthetic data. No paid infrastructure. No tests on the user’s live data.

### Executed tests
- `cargo test --release --test backup -- --test-threads=1`: first version of backup slice, 4 passed, zero failed; test runtime 11.31 seconds (initial dependencies built).
- `cargo test --release --offline -- --test-threads=1`: revised slice with explicitly zeroized KDF working memory, 34 passed, zero failed; 2 ignored intentional child-abort entrypoints invoked by passing recovery parent tests. Unit 5, backup 4 (10.11 s), relational 6, storage 19.
- Actual CLI executable smoke: raw CREATE/UTF-8 PUT/backup/verify/restore/check, `cmp` exact bytes 12,288; relational CREATE/SQL UTF-8 INSERT/rel-backup/verify/restore/rel-check, `cmp` exact bytes 20,480, one table/one row. Both passed using first verified implementation.
- Separate typed prepared-SQL patch tested by root on Rust 1.90, four integration tests passed. Combined verification is tracked below.

### Remaining gates
Windows, Android, macOS and hostile-filesystem tests not run here; no fuzzing, real power cut or production security review. No additional large-scale throughput benchmark executed. Live page/database encryption, WAL security, server/network and authorization unchanged and not production-ready. See SECURITY.md for actual controls and limitations.

### Combined final source verification
`CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline -- --test-threads=1`: exit 0, 38 passed, 0 failed, 2 ignored intentional crash helpers (parent recovery tests passed). Unit 5 (0.03 s), backup 4 (4.63 s), prepared 4 (0.04 s), relational 6 (0.12 s), storage 19 (0.33 s). Build reported 4m38s including waits/compile. Prepared tests verify typed re-use and CRUD, malicious input remains data, literal question marks, invalid arity/type/identifier/multiple statement rejection before writes. This command compiled and tested the integrated sources of both slices, not the earlier isolated changes. No performance claim from test timings.
