# Pagination, query control and Windows Studio checkpoint — 0.4.0 (unreleased)

## Executed checks

- Linux stable Rust 1.90 release with server: 217 passed, zero failed, six intentionally skipped crash-child helpers. C ABI smoke includes real encrypted backup/restore, metadata and parsed read-only SQL. Native relational TLS integration: 14 tests.
- Windows x64 stable Rust 1.99: locked native release DLL compiled. Flutter analyze: no issues. All four Flutter tests passed with the actual DLL, including GUI encrypted create, table creation, record insert/edit/delete, lock and bad-password denial; native owner reauth/CRUD/backup/restore; native read-only plaintext; responsive home. Windows x64 runner built and launched, responding. Custom transparent atom/database emblem is embedded in executable ICO and displayed through UI PNG.
- Full Windows Rust test build attempted but failed due host resource/compiler crash; not claimed as passed. Android, Apple and Linux GUI builds not verified in this checkpoint. No user data touched. Windows package SHA256: f76df6bfe12fab3079ec3ae7f4ea07e8d8c669703c6043142caf3771d8c97755. Source export SHA256: f1f06f32a1c63d8101177c6f2f2e1a9f4d8bf1bb6a1ec750582b14eb17fd6dd7.

## Pagination benchmark

Encrypted synthetic table, unsigned id and v, 1,000,000 rows, 41,972,088 bytes. 100 rows starting at 999,000, 32 samples: OFFSET P95 351.044387 ms, primary-key cursor P95 0.139050 ms. 100k fixture 30.360656 and 0.142004 ms respectively. Exact requested rows validated. Shared Linux tmpfs, not physical SSD or generalized production latency. Reproduce with examples/pagination_bench.rs.

Query deadlines and work limits are cooperative, not hard disk-I/O caps. Remote defaults 30 seconds and 10 million logical work units; local cancellation supported. Complex remote ASTs remain fail-closed until authorized.

Local owner verification is cryptographic credential possession, not proof of legal identity. No password stored. Plaintext file has no cryptographic owner protection; Studio parses single read-only statements in native code and denies mutation. OS permission, trusted endpoint, trusted backup and independent security review remain required. Server role separation and non-Windows Studio packaging remain open.
