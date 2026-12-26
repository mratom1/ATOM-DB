# Strict PQ certificate policy — executed validation

2026-12-26, Linux x86_64 development checkpoint; ATOM DB 0.4.0 unchanged.
OpenSSL 3.5.10 (1 Dec 2026) exposes ML-DSA-65. Rustls 0.23.49 with
AWS-LC and native independent storage. No public listener, external
paid infrastructure or production/security-certification claim.

## Source

- `src/pq_tls_policy.rs`: strict ML-DSA-65 provider, bounded certificate
  profile checks, standard WebPKI chain/name/validity/handshake verification.
- `src/server.rs`: strict server and client entry points; TLS 1.3,
  hybrid-group and cipher checks retained.
- `src/bin/atomdb-server.rs`: explicit strict certificate CLI selectors.
- `src/ffi.rs`, `include/atomdb.h`: separate strict C ABI open symbol.
- `sdk/python/atomdb.py`: explicit `require_pq_cert=True`, no fallback.
- `tests/pq_certificate_policy.rs`: actual generated PQ and mixed/classical
  certificate chains and loopback network tests.
- `tools/qa/pq_certificate_sdk_e2e.py`: standalone developer smoke through
  the native shared library and actual CLI.
- `PQ_CERTIFICATE_POLICY.md`: reproduction, examples and limitations.

## Actual commands and results

With the existing Rust 1.90 toolchain, cached dependencies and
`CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8`:

- `cargo check --offline --locked --features server-pq --lib --bins --tests` —
  PASS, 24.13s (before final test additions).
- `cargo check --offline --locked --features server --lib --bins` —
  PASS, 34.48s.
- `cargo check --offline --locked --no-default-features --lib --bins` —
  PASS, 3.81s.
- `python3 -m py_compile tools/qa/pq_certificate_sdk_e2e.py` — PASS.
- `nm -D target/release/deps/libatomdb.so | grep atomdb_remote_open_pq_cert` —
  actual exported native symbol present.
- `python3 tools/qa/pq_certificate_sdk_e2e.py --library target/release/deps/libatomdb.so` —
  PASS using release binaries. Output:

```
PASS: ML-DSA-65 TLS certificates, hybrid TLS, bound owner key login, Python C ABI CRUD, wrong/mixed roots and wrong hostname rejected, strict CLI query
verified_tables=1 verified_rows=1
```

The initial standalone run passed the Python native protocol/CRUD checks but
had an overly strict CLI rendering assertion for literal Burmese inside
Rust Debug formatting. Corrected that assertion to check the ASCII marker
and final CLI completion; the Python query still verifies the full Burmese
string exactly. The complete rerun above passed.

The standalone smoke:
1. Creates an encrypted, journaled relational DB and table.
2. Generates separate ML-DSA-65 CA/server/account keys with OpenSSL.
3. Provisions a DB-pinned account verifier store.
4. Starts the actual command-line relational server on loopback with
   `--strict-pq-certs --require-owner-keys --rel-journal`.
5. Connects with the Python SDK and actual C ABI, executes a typed INSERT and
   exact Unicode SELECT. A classical root, mixed trust bundle, and wrong
   hostname are rejected (no fallback).
6. Uses the strict CLI prefix together with the account-key prefix to read
   the same record.
7. Stops the QA server and reopens the local engine for full integrity
   validation (one verified table and one verified record).

Tested local developer artifacts from this standalone run:
- `target/release/deps/libatomdb.so` (5.7 MiB),
  SHA-256 `7a3300f57ad97c7ebd42968f3e777d8b3a16dc4e223726355423da1f4dd5e644`.
- `target/release/atomdb-server` (6.2 MiB),
  SHA-256 `d2ab3718f97f183425cfc637896ce1d611deb912f688455067c93411caa98afe`.

These are actual development binaries used for the SDK test, not a released
cross-platform package. Concurrent repository development can supersede
them; rebuild from the final exact source and rerun the smoke before packaging.

## Actual focused release integration test

`cargo test --offline --locked --release --features server-pq --test pq_certificate_policy -- --test-threads=1`

```
running 2 tests
test real_strict_mldsa65_three_certificate_chain_pq_account_auth_and_crud ... ok
test strict_policy_rejects_classical_mixed_extra_wrong_anchor_and_key_without_fallback ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 23.04s
```

Actual OpenSSL-generated CA/intermediate/leaf ML-DSA-65 chains, encrypted
raw and relational engine servers and real AUTH3 private-key proof were used.
The positive integration test exercises strict native client raw CRUD,
database-pinned relational login, exact Burmese SQL data and the strict
C ABI open/query/close functions. Wrong owner key and wrong hostname fail.
The negative test rejects RSA-only, RSA-signed PQ, PQ-signed RSA, mixed
intermediate, extraneous classical certificate, ML-DSA-44, mismatched
private key, wrong independent PQ CA, mixed roots and the legacy RSA
endpoint. Corrupted ML-DSA certificate signature is rejected by WebPKI even
with valid algorithm tags and matching public key. Legacy hybrid TLS
with classical/mixed PKI remains operational via the explicit old profile,
while strict clients cannot downgrade to it.

Focused compiled integration-test artifact:
- `9b1d49cf496090c47c67511abc41bc5cfdb7b08e9b39bd967abb0dcd657ea942  target/release/deps/pq_certificate_policy-6a3be66dcd24fb47`.
