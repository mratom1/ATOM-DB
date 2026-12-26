# Signed static topology QA (development checkpoint)

Executed on the Linux cloud development host, Rust toolchain 1.90.0,
OpenSSL 3.5 with ML-DSA-65 support. Disposable temporary databases,
loopback TLS connections, encrypted storage, production authentication
remained enabled. Release built without LTO with 8 codegen units for QA.

- `cargo test --offline --locked --release --features server-pq --test topology -- --test-threads=1`: 4 passed, 0 failed (13.30 s test time). See `qa_reports/linux-signed-topology-focused.txt`.
- `cargo build --offline --locked --release --features server-pq --bins --example distributed_client`: succeeded.
- `python tools/qa/topology_cli_e2e.py`: PASS, two native server processes,
  real signed manifest enrollment/inspection, non-enrolled opens denied,
  real strict-PQ TLS and AUTH3, native raw router integration, all six
  direct out-of-range GET/PUT/DELETE denials evidenced by audit records,
  data and ownership preserved across process restart, no fallback on
  unavailable shard. See `qa_reports/linux-signed-topology-cli.txt`.

The first debug focused run exceeded its five-second authentication
timeout; a more appropriate 30-second test timeout was used and all four
release tests passed. The first CLI fixture exceeded the ordinary five
auth attempts/window rate limit; the fixture was corrected to retain
production defaults, preserve each audit segment and restart controlled
disposable processes. No authentication policy was weakened.

No claims are made for replication, dynamic topology, consensus, real
power-loss durability or non-Unix ownership runtime. No performance
benchmark of partitioned scaling was performed.

Compatibility compile checks passed:
`cargo check --offline --locked --no-default-features --lib --bins` and
`cargo check --offline --locked --features server --lib --bins` (existing
classical build unused-mut warning). See
`qa_reports/linux-signed-topology-compat-check.txt`.

Executed Linux x86_64 artifacts from release build (SHA-256):
```
6419435be3fa64d1a7f9480f5a93585d1903a66d6448c791bf6a6dcfeeb4a76d  atomdb
d22271bf0042a3fc43689382d4564e9c4e96cba083bd45ed618e58276a8c7287  atomdb-server
797e7d46c5099600ae82368e7ef595d5adf04f9fc66abbf8c7d8b034691eae44  distributed_client
```

Implementation paths: `src/topology.rs`, `src/pq_identity.rs`,
`src/server.rs`, `src/distributed.rs`, `src/journal.rs`, source-open
guards in `src/lib.rs`, `src/backup.rs`, `src/compact.rs`,
`src/pitr.rs`, `src/recovery.rs`, `src/rotation.rs` and
`src/managed_rotation.rs`. The actual executable integration paths are
`src/bin/atomdb-server.rs`, `examples/distributed_client.rs`,
`tests/topology.rs` and `tools/qa/topology_cli_e2e.py`.

No SDK binary bundle or non-Linux artifact was rebuilt at this checkpoint.

Full current-source release regression: `cargo test --offline --locked --release --features server-pq -- --test-threads=2` returned exit 0; **275 passed, 0 failed, 12 intentional crash-helper ignores**. See `qa_reports/linux-signed-topology-full.txt`.

Subsequent test-only crash-injection checkpoint:
`cargo test --offline --locked --release --features server-pq --lib topology::ownership::tests::actual_enrollment_crash_windows -- --exact --test-threads=1`
returned exit 0, 1 passed (5.23 s), 0 failed. The test starts three real
child processes, aborting at each publication boundary, verifies byte-identical
source data and exact ownership, ordinary-open denial and non-overwriting
recovery, and retries safely when no marker was published.
See `qa_reports/linux-signed-topology-crash.txt`. The previous 275-test
full result pertains to the immediately preceding tree; this change adds
only test-gated fault hooks and the fixture, and the full suite has not
yet been rerun against the new test tree. No hardware power-loss guarantee.
