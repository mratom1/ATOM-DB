# Browser OPFS candidate verification

Base source `2ca25c1242b9868b091e65ff253da5c58f4ae88f`; Rust 1.90.0;
Chrome for Testing headless shell 159.0.8154.112; local Linux cloud host.

- Baseline: `cargo build --release --locked --no-default-features --bin atomdb --target wasm32-wasip1` passed. Ordinary Node WASI `create` returned exit 1, `operation not supported on this platform`. It was not worked around by disabling locks.
- Candidate: `cargo build --release --locked --no-default-features --features browser-opfs --bin atomdb --target wasm32-wasip1` passed. Runtime uses direct Worker OPFS sync file handle, not an in-memory database.
- `ATOMDB_CHROME=/path/to/chrome-headless-shell node sdk/browser/test.cjs`: 12/12 Chromium checks passed. Test-only worker terminated after flushed data append, before header commit; restart kept prior committed rows, subsequent write succeeded. Offline with full browser restart verified via real Chromium service-worker cache, not a mocked network.
- Exact 1,000 rows × 10 columns with Unicode; encrypted native file 194,352 bytes; one observed run insert 466.1ms, SQL full read 667.0ms, create+schema 1306.6ms. Includes password re-derivation, serialization and actual OPFS flush; not large-scale or cross-engine performance evidence. All rows matched, native `rel-check` verified 1000 rows.
- Firefox launch timed out before a page due to local graphics/font-cache startup failures. WebKit could not launch because local GTK4/Graphene libraries were missing. No Firefox/Safari-runtime pass claimed.

Full Chromium cases: encrypted create, SQL CRUD Unicode, delete/integrity, actual ciphertext magic and no plaintext marker, wrong-password/downgrade/no-clobber SHA-256 unchanged, raw max u64 Unicode CRUD, cross-tab lock contention, existing WAL refused, independent OPFS exclusive handle contention, durable interrupted append with browser restart, post-crash integrity/write, and full offline browser restart/reopen. This is a scoped candidate, not production or full browser compatibility certification.

Native Linux regression: `CARGO_PROFILE_TEST_OPT_LEVEL=2 CARGO_PROFILE_TEST_DEBUG_ASSERTIONS=true CARGO_PROFILE_TEST_OVERFLOW_CHECKS=true cargo test --locked --no-default-features --lib -- --test-threads=1` — 78 passed, 0 failed, 8 intentional child-test skips (83.27s test execution). Existing WASI no-feature fail-closed result retained. Candidate module SHA-256 `becbe964ae3d2fe0abd746965a8928633c1a413493e4805068563b8440d351ab`.
