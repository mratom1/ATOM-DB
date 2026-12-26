# Distributed range-routing foundation — executed validation

2026-12-26, Linux x86_64 development checkpoint; product version 0.4.0
unchanged. Independent native ATOM DB stores, real loopback TLS 1.3
X25519MLKEM768/AES-256-GCM, strict ML-DSA-65 certificates, actual account
password and database-pinned ML-DSA key proof. OpenSSL 3.5.10. No external
machines, paid service, public listener or independent certification.

## Implementation and runnable example paths

- `src/distributed.rs`: immutable validated partition map, binary lookup,
  explicit single-partition transaction-scope validation, strict authenticated
  per-shard connection cache, raw point API and authenticated read-only
  liveness probe, with a distinct independently trusted server leaf DER pin
  verified before AUTH sends credentials.
- `src/server.rs`: verified peer leaf digest and graceful pre-authentication
  TLS close helpers.
- `tests/distributed.rs`: complete u64 coverage/boundary tests, malformed
  topology/identity/endpoint rejection and actual multi-listener integration.
- `examples/distributed_client.rs`: executable config-file-based application
  consumer using real strict credentials from local protected files.
- `tools/qa/distributed_client_e2e.py`: actual independent native server
  process smoke test for the executable example.
- `DISTRIBUTED_RANGE_ROUTING.md`: developer API, configuration format,
  provisioning, executable run commands and documented failure guarantees.

## Actual verification

Rust 1.90, cached dependencies, build profile
`CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8`.

- `cargo check --offline --locked --features server-pq --test distributed`
  PASS, 8.50s (initial implementation).
- `cargo test --offline --locked --release --features server-pq --test distributed -- --test-threads=1`
  initial focused suite PASS, 4/4, 0 failed, 14.11s runtime.
- `cargo check --offline --locked --features server --test distributed --example distributed_client`
  PASS, 12.60s (map available, strict network router intentionally not exposed).
- `cargo check --offline --locked --no-default-features --example distributed_client`
  PASS, 4.21s (example refuses to operate without feature, existing offline
  engine unchanged).
- `python3 -m py_compile tools/qa/distributed_client_e2e.py` PASS.

### What the real tests verify

A genuine three-listener topology has separate encrypted native store files and
distinct recorded database identities. It routes 0, inclusive boundary 9,
next boundary 10, `u64::MAX-1` and `u64::MAX`, exact Myanmar UTF-8 bytes,
an empty value, updates and deletes. The bounded capacity-1 authenticated
connection cache never exceeds its limit. Direct local engine checks prove
that each key is present only in its assigned store. Every store is closed
and reopened, integrity counts and exact surviving records verified.

A two-listener test checks missing/duplicate credential configuration,
strict server identity proof, wrong hostname, wrong password, native
reader ACL, exact stopped-shard error, refusal to redirect reads or writes,
and mutation outcome uncertainty when a previously authenticated connection
fails. Other shards remain independently available. The stopped shard and
neighbor retain exact committed data after reopening. Probe assertions
differentiate absent-value liveness, present-value liveness, authentication
and unavailable-node failure, and exercise a read-only account without
requiring admin CHECK. GET is permitted for all currently supported raw
roles, so a native GET-specific ACL denial cannot be induced; the same
request classifier preserves DENIED as an explicit rejection, and real
read-only PUT/DELETE ACL denials are tested.

Coverage does not imply a multi-host distributed fault-tolerance proof.
There is no replication/election/consensus, automatic failover, cross-shard
transactions, distributed scan/SQL, global snapshot, versioned topology
authority, or authenticated rollback freshness service. Direct authorized
clients can bypass router range placement. No cluster throughput benchmark
or billion-record distributed performance is asserted.

## Focused retest after health probe (before independent leaf-pin hardening)

Actual command:
```sh
cargo test --offline --locked --release --features server-pq --test distributed -- --test-threads=1
```

```
running 4 tests
test complete_unsigned_domain_sorted_lookup_and_transaction_scope ... ok
test malformed_map_rejects_gaps_overlap_duplicate_identity_endpoint_and_replication ... ok
test real_nodes::strict_identity_auth_acl_and_unavailable_shard_never_fall_back ... ok
test real_nodes::three_native_tls_nodes_exact_routing_bounded_cache_and_reopened_data ... ok

test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 30.27s
```

The actual release integration test artifact was
`target/release/deps/distributed-a681029f8c0c166e` (6.8 MiB), SHA-256
`b55a850d25ddc5d4df1225d5d28ee4a3dcb42fadaa903fe0a91050ee8626eb4c`.
This is development test evidence, not an independent security certification.
The subsequent pin-hardening checkpoint requires its own focused retest.

## Pre-authentication leaf certificate pin hardening

Map configuration now requires a **distinct independently obtained exact
BLAKE2b-512 leaf DER digest** per shard; zero/duplicate pins are rejected.
The strict CA/hostname-verified TLS connection compares this digest before
any AUTH password or account proof is sent. On mismatch it gracefully
closes without AUTH. The real wrong-pin integration case supplies correct
CA/hostname but the wrong independently configured pin and checks the
server audit log for no user-auth or key-proof events. Independent identity
test now uses the valid account password on the pinned A endpoint but a
wrong expected database ID, verifies the actual challenge was reached and
no successful auth occurred; a wrong signing key is also explicitly tested.
The operator must independently establish the mapping between pinned
leaf/key and DB identity; exact certificate pinning is not malicious-server
attestation or rollback-freshness proof.

- `cargo check --offline --locked --features server-pq --test distributed --example distributed_client`
  PASS, 7.60s (pin implementation and initial pin test; final integration
  test rerun also covers additional actual challenge and wrong signing key).
- Earlier example release build succeeded (2m44s) before leaf-pin hardening.
  A raw rustc shortcut attempted during concurrent feature builds failed
  because the shared unqualified rlib had been overwritten by a no-server
  build; no working example claim is based on that failed attempt. A
  feature-explicit Cargo build supersedes it.

## Final leaf-pin-enabled focused release test

```
cargo test --offline --locked --release --features server-pq --test distributed -- --test-threads=1

running 4 tests
test complete_unsigned_domain_sorted_lookup_and_transaction_scope ... ok
test malformed_map_rejects_gaps_overlap_duplicate_identity_endpoint_and_replication ... ok
test real_nodes::strict_identity_auth_acl_and_unavailable_shard_never_fall_back ... ok
test real_nodes::three_native_tls_nodes_exact_routing_bounded_cache_and_reopened_data ... ok

test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 17.72s
```

This includes real strict-TLS leaf pin matching, wrong pin rejected before
any AUTH or key-proof audit event, actual wrong-DB-ID challenge despite
valid account password, wrong signing key, wrong hostname, wrong password,
real read-only ACL denial, authenticated health probes, stopped shard
refusal/uncertain write status, no fallback, exact three-node local storage
placement, and data survival after reopening. No test skipped.

Classic feature check repeated after the server peer digest helper:
`cargo check --offline --locked --features server --test distributed --example distributed_client`
PASS, 11.80s. Strict router remains unavailable in classic feature.

Actual focused test binary SHA-256:
- `b1d1cb9a79f6408f99b67267501dbfb649be89e245c88de1a810514d4b11d5d8  target/release/deps/distributed-a681029f8c0c166e`.

## Actual executable example + separate native server process smoke

```sh
cargo build --offline --locked --release --features server-pq --example distributed_client --bin atomdb --bin atomdb-server
python3 tools/qa/distributed_client_e2e.py
```

Release build PASS, 1m32s. The actual executable smoke PASS:

```
PASS: separate native TLS server processes, config-file Rust client, exact Unicode/binary CRUD, pre-auth leaf pin mismatch, read-only liveness present/absent, stopped-shard rejection, no fallback, exact reopened per-node data
```

The QA script independently generates account keys, TLS leaf certificates
and DER pins for two separately running native server processes (both strict
PQ TLS and AUTH3), provisions two original encrypted raw database files,
and supplies the eight-line configuration files to the actual Rust
developer executable. It performs PUT/GET/DELETE and probe; GET verifies
exact Burmese Unicode and binary bytes (including NUL and 0xff).
A deliberately wrong leaf pin under otherwise valid TLS causes an error
with no AUTH or key-proof audit event. Once the right server is terminated,
probe and PUT to its partition fail without redirecting to the remaining
server. The remaining shard returns its original value. Both DB processes
are stopped, then the native CLI independently reopens and verifies one
exact surviving record in each file; a key assigned to the other range
does not exist in either file. These are actual acknowledged-write process
termination/reopen checks, not real power-loss or multi-host certification.

Verified local release executable artifacts used in this smoke:

| Artifact | Size | SHA-256 |
|---|---:|---|
| `target/release/examples/distributed_client` | 4.6 MiB | `81e0a0b1cbc58d4fe3e78528aab0f0a9f141b996d82100156eb7eee3f7aeca3b` |
| `target/release/atomdb` | 2.4 MiB | `b2b40fae89fb7b87ad1dcee3f11904abc03e0b02c9bbd9e23e5758557286eb37` |
| `target/release/atomdb-server` | 6.5 MiB | `5dd87c54499886fe098002f549a49d45224e395dbf96a358321bb86fa0446cda` |

Subsequent concurrent repository builds may supersede these binaries;
rebuild and rerun the smoke when assembling the final exact release.

Combined current source regression: actual `python3 tools/qa/distributed_client_e2e.py` again passed after PITR/point/MVCC/managed guard integration against the current native server and current executable Rust example. Exact packaged example SHA-256 `b68fac012e91546955514a43e936a8e3886c75ef07f20dc1a78317ef0f0a0cb2`. Separate native server processes, configuration paths, exact Unicode/binary CRUD, wrong pre-auth leaf pin, read-only liveness, stopped shard refusal/no fallback, exact reopened per-node records.

## Durable fixed-membership election control (2026-12-26)

Linux x86_64, unchanged version 0.4.0; opt-in PQ native election module
`src/consensus_election.rs`, separate `atomdb-election` CLI, and
independent three-node file-delivery process fixture. No network election
transport, replicated log, Byzantine tolerance, write fencing, promotion,
lease, distributed transaction or release claim.

- `cargo build --offline --locked --release --features server-pq --lib --bins`: passed. [Build](qa_reports/linux-consensus-election-build.txt).
- `cargo test --offline --locked --release --features server-pq --test consensus_election -- --test-threads=1`: **4 passed, 0 failed**; signed exact membership pin/key separation, canonical certificate, minority/duplicate/mixed votes, same-term split across restart, higher term, stale/forked log and divergent committed prefix, state lock, rollback against independent floor, tampered/truncated record. [Focused log](qa_reports/linux-consensus-election-focused.txt).
- `cargo test --offline --locked --release --features server-pq --lib consensus_election::tests -- --test-threads=1`: **1 passed, 1 deliberate subprocess helper ignored**. Forced actual child process exits immediately before no-clobber publication and after publication before directory sync. Reopen respectively sees no vote and exact persisted vote, refuses a competing candidate and permits only the original request. Process interruption evidence, not real hardware power-loss certification. [Crash log](qa_reports/linux-consensus-election-crash.txt).
- `python tools/qa/consensus_election_e2e.py`: PASS, 3 independent signed node stores and independent CLI processes; withheld messages deny minority; duplicate/mixed grants denied; same-term split prevented across process restart; exact durable self-vote resumed; next term distinct candidate certificate; forged request, stale replay, rollback and torn log denied. [Actual process log](qa_reports/linux-consensus-election-e2e.txt).

The test documents the limit of rollback protection: a deliberately old
external floor cannot detect deletion of a later tail. Independently retain
the latest exact floor before releasing a vote. Historical certificates
remain valid artifacts after higher terms and never authorize writes.

Final release regression (all test targets; unchanged production timeouts):
- `cargo test --offline --locked --release --features server-pq --lib --bins -- --test-threads=2`: 72 passed, 0 failed, 11 deliberate helper ignores. [Unit log](qa_reports/linux-consensus-election-unit.txt).
- All integration targets except relational_tls_server, two test threads: 226 passed, 0 failed, 4 deliberate helper ignores. [Integration log](qa_reports/linux-consensus-election-integration.txt).
- `cargo test --offline --locked --release --features server-pq --test relational_tls_server -- --test-threads=1`: 17 passed, 0 failed. [TLS log](qa_reports/linux-consensus-election-tls-serial.txt).
- Doc test command passed, 0 tests. [Doc log](qa_reports/linux-consensus-election-doc.txt).
- No-default and classical server release compile checks, and standalone `pq-identity` election binary release compile check: passed. [Compile log](qa_reports/linux-consensus-election-platform.txt).

**315 distinct tests passed, 0 failed, 15 intentional subprocess helper ignores**. Linux artifact SHA-256 from server-pq build:

```text
a870d79a3ecec1e9c57b05e7b9377f8fd2a84102eb662d50b2d7d28890b9c18e  target/release/atomdb
b488a6861020901f72e27af5a00c68a3ca1072e2f751061d1b8bbab4c2be8af3  target/release/atomdb-server
40d1c5171bcc327e7e68fda949b675ca8772743da1066a0504ca6209d290b9b4  target/release/atomdb-election
f39a915b8a56a04a8825ffc1f52c202567a36ef32fa16ead0e0bb58c283f414e  target/release/libatomdb.so
```

## Strict-PQ network election campaign (2026-12-26)

Source `src/election_transport.rs`, native election control, server TLS
helpers and `atomdb-election` CLI. Fixed independently pinned endpoint
map, exact member TLS leaf verification, distinct election ALPN,
authenticated signed request/grant, separately durable no-clobber local
floor output, shared exclusive node lock and bounded operator-initiated
network campaign with final term/self-vote recheck.

- `cargo build --offline --locked --release --features server-pq --lib --bins`: passed. [Build log](qa_reports/linux-election-network-build.txt).
- `cargo test --offline --locked --release --features server-pq --lib server::election_transport::tests -- --test-threads=1`: 3 passed, 0 failed. Exact independent endpoint map pin and unique complete membership; forked/missing floor rejected; inbound higher term supersedes an active campaign waiting on a socket without producing a certificate. [Focused log](qa_reports/linux-election-network-focused.txt).
- `python tools/qa/election_network_e2e.py`: PASS. Three separate real strict-PQ TLS listeners: offline minority, majority on resume, wrong leaf before request, wrong expected node signer, tampered signed frame, same-term competing campaign after abrupt process restart, missing floor output withholding a vote, exact authenticated higher-term recheck after restart, and historical certificates. [Process log](qa_reports/linux-election-network-e2e.txt).
- `python tools/qa/consensus_election_e2e.py`: previous independent node/file exchange process flow passed unchanged. [Old flow regression log](qa_reports/linux-election-network-old-e2e.txt).

No network replicated log, heartbeat leader daemon, quorum data commit,
writer fencing, writable promotion, Byzantine tolerance or hardware power
loss guarantee. The test uses local loopback independent processes and
disposable private state; an independently retained external latest floor
remains required to detect rollback of local state and local floor files.

Final whole-engine regression, locked release `server-pq`, unchanged
production timeouts, all targets:
- Unit/bin targets: 75 passed, 11 deliberate helper ignores; [Unit log](qa_reports/linux-election-network-unit.txt).
- All integration targets except relational_tls_server, two threads: 226 passed, 4 deliberate helper ignores; [Integration log](qa_reports/linux-election-network-integration.txt).
- Serial relational TLS target: 17 passed, 0 failed; [TLS log](qa_reports/linux-election-network-tls-serial.txt).
- Doc command passed (0 tests); [Doc log](qa_reports/linux-election-network-doc.txt).
- No-default and classical server release compile checks plus standalone pq-identity election binary release compile check passed; [Platform log](qa_reports/linux-election-network-platform.txt).

**318 distinct tests passed, 0 failed, 15 deliberate subprocess helper ignores**. Exact Linux server-pq build SHA-256:

```text
0a397c944fcd5003ed37554b3d0b44ed2a714708738f7206ba1880faf6a338ba  target/release/atomdb
5d97f2ac83c8bd4e926e60a505bdcd2649736c87c9bbf1d20b0792e5221077fc  target/release/atomdb-server
da8b673e10fab76cdad7335a71279bbc34268ef81140043857daa02d4d17722a  target/release/atomdb-election
a6a6bde4478f2a10c2e37afaedfe8fa18433d1c263afe0ea4e5faa9c59919edb  target/release/libatomdb.so
```

## Encrypted replicated log and durable local quorum proof (2026-12-26)

Source `src/consensus_log.rs`, `src/consensus_log_journal.rs`, integrated
versioned `src/consensus_election.rs` journal (not a separate split-file
transaction), dedicated PQ entry and ACK domains, explicit CLI empty
genesis log activation and existing strict-PQ election interoperability.

- `cargo test --offline --locked --release --features server-pq --test replicated_log -- --test-threads=1`: 3 passed, 0 failed. Genuine three independent native node stores: V1 election restart/empty activation, exact accepted and committed entries, majority proof, duplicate/minority/mixed/conflicting/forged receipts refused, authenticated salted encrypted contents without plaintext/salt/digest in state files, idempotent retry and recovery, contiguous prefix commitment, legacy nonzero metadata refusal, stale-term proposal/append and forged commit proof rejection, no commit without exact local entry, rollback, torn record, and ciphertext corruption even with test re-MAC. [Focused log](qa_reports/linux-replicated-log-focused.txt).
- `cargo test --offline --locked --release --features server-pq --lib consensus_election::tests -- --test-threads=1`: 2 passed, 2 deliberate crash helper subprocess ignores (prior vote test and new actual process exit before/after native append publication and before/after commit publication; exact recovery of accepted-but-uncommitted payload, durable retry ACK and commit state). [Crash log](qa_reports/linux-replicated-log-crash.txt).
- Prior V1 file-exchange and actual independent network-election process fixtures passed unchanged. [V1 file flow](qa_reports/linux-replicated-log-election-compat.txt), [V1 network flow](qa_reports/linux-replicated-log-network-v1.txt).
- `python tools/qa/election_network_e2e.py --enable-log`: PASS, three independently activated V2 empty-log node processes continue real strict-PQ election partition/majority, restart, floor refusal/recovery, stale/misbound/tamper controls. This is election compatibility, not network log replication. [V2 network election log](qa_reports/linux-replicated-log-network-v2.txt).

This is actual local durable authenticated log commitment, not SQL/native
data apply, full Raft, remote AppendEntries, heartbeat, conflict repair,
writer fencing or writable failover. The tested local malicious-file
fixture does not certify hardware power-loss recovery or Byzantine safety.

Final complete release-feature regression, locked Linux build and
separate serial TLS target (no changed production timeouts):
- Unit/bin targets: 76 passed, 12 deliberate helper ignores. [Unit log](qa_reports/linux-replicated-log-unit.txt).
- All integration targets except relational TLS, two threads: 229 passed, 4 deliberate helper ignores. [Integration log](qa_reports/linux-replicated-log-integration.txt).
- Serial relational TLS: 17 passed, 0 failed. [TLS log](qa_reports/linux-replicated-log-tls-serial.txt).
- Doc test command passed, 0 executable tests. [Doc log](qa_reports/linux-replicated-log-doc.txt).
- No-default/classical-server/standalone pq-identity release checks passed. [Platform log](qa_reports/linux-replicated-log-platform.txt).
- Explicit locked server-pq release library/binaries build passed. [Build log](qa_reports/linux-replicated-log-build.txt).

**322 distinct tests passed, 0 failed, 16 deliberate subprocess helper ignores**. Exact Linux build SHA-256:

```text
5414a79639a36a0edbcea2d8efb71d7fe8a508d5a997e7563994f376565acb33  target/release/atomdb
aab443156aa74ede7933f66a22a3e644f3d44188ce9a1b06c8d3d812bcab55b3  target/release/atomdb-server
595a3b3db90357d6e6723cdb5a046c4d0405215feb27298a00c79fb12dad376a  target/release/atomdb-election
b27595b55b3577c367621898326da1f468109f4132948fabcd4c8be2597c07a4  target/release/libatomdb.so
```
