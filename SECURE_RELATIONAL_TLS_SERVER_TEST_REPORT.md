# Relational TLS verification (0.4.0)

Isolated Linux x86_64 Rust 1.90.0, locked offline dependency resolution, release LTO disabled/codegen-units 8. Local synthetic encrypted data and one-day ephemeral OpenSSL CA/server certificates, never production secrets. No listener exposed publicly. Exact raw TLS parent tree 4f55014c97e176bd5be1981141441db1f6821a59.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo check --locked --offline --no-default-features
cargo tree --locked --offline --no-default-features
```

Focused actual relational TLS integration initially 3/3 (12.88s). Final source additionally adds bounded verifier output, independent client result limits, typed frame mutation tests and CLI. Actual integration assertions cover typed Burmese text, signed/unsigned integers including maximum u64, blobs, real TLS distinct ALPN and wrong hostname, parsed ACL denial for unauthorized/missing table, case normalization, rejection of unsupported quoted syntax, typed parameter injection as literal text, legacy empty ACL, read-only write denial, writer DML, admin all table scope but no remote DDL, row/byte/frame limits, cancel, precommit rollback after result budget, concurrent serialized DML and exact row count.

Seeded wire fuzz: 100,000 request and 100,000 event mutations, valid decoded requests exact re-encode, invalid rejected without panic. This is deterministic mutation testing, not coverage-guided fuzzing.

Separate actual executable smoke: create encrypted relational DB, locally create table with Myanmar fixture and index; new private verifier store via users-create-rel, serve-rel ephemeral loopback, client-sql reads exact typed Burmese value from text-file (CLI Debug prints combining mark as Unicode escape; assertion decoded that escape), readonly DELETE fails status 4. Verified exact row and final completion. Fixture resources cleaned afterward.

Default embedded cargo check passed (3.53s); default dependency tree contains neither Rustls nor ring. This milestone has no new Windows, Android or Apple runtime evidence; earlier verified platform work is unchanged but is not proof of these new networking features.

No throughput benchmark was performed for this checkpoint; no server scalability, full query cancellation, distributed SQL or production-readiness claim.

## Final exact source full regression

114 passed, 0 failed, 6 intentional crash-child helpers ignored. Final relational TLS group 3/3 in 16.86s; previous raw TLS group 7/7 in 29.81s; core unit group 25 passed, 2 intentional child helpers ignored in 51.56s. All previous security, storage, relational, index, FFI, rotation, recovery, rollback anchor, snapshot and property tests passed in the same full release run. Release compilation 72 seconds.
