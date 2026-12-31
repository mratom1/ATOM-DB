# Distributed and recovery verification reports

Historical reports below retain their actual versions and measured/tested outcomes. The stable 0.4.2 [release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2) used exact source `616673b` and all 13 release workflows / 36 jobs passed; see [current feature matrix](CURRENT_FEATURE_MATRIX.md). The historical reports below retain their actual original version/scope; these release gates are not a universal production claim.

Consolidated from the original engineering documents. Detailed evidence, commands and historic scope remain below; current release status is in [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md) and [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md).

## Contents

- [Distributed Range Routing Test Report](#doc-distributed-range-routing-test-report)
- [Mvcc Range Transactions Test Report](#doc-mvcc-range-transactions-test-report)
- [Pitr Test Report](#doc-pitr-test-report)
- [Recorded Time Pitr Test Report](#doc-recorded-time-pitr-test-report)
- [Replica Archive Shipping Test Report](#doc-replica-archive-shipping-test-report)
- [Signed Static Topology Test Report](#doc-signed-static-topology-test-report)
- [Snapshot Test Report](#doc-snapshot-test-report)


---

<a id="doc-distributed-range-routing-test-report"></a>
## Distributed Range Routing Test Report

### Distributed range-routing foundation — executed validation

2026-12-26, Linux x86_64 development checkpoint; product version 0.4.0
unchanged. Independent native ATOM DB stores, real loopback TLS 1.3
X25519MLKEM768/AES-256-GCM, strict ML-DSA-65 certificates, actual account
password and database-pinned ML-DSA key proof. OpenSSL 3.5.10. No external
machines, paid service, public listener or independent certification.

#### Implementation and runnable example paths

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
- `DISTRIBUTED_DETAILS.md`: developer API, configuration format,
  provisioning, executable run commands and documented failure guarantees.

#### Actual verification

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

##### What the real tests verify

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

#### Focused retest after health probe (before independent leaf-pin hardening)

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

#### Pre-authentication leaf certificate pin hardening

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

#### Final leaf-pin-enabled focused release test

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

#### Actual executable example + separate native server process smoke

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

#### Durable fixed-membership election control (2026-12-26)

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

#### Strict-PQ network election campaign (2026-12-26)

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

#### Encrypted replicated log and durable local quorum proof (2026-12-26)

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


---

<a id="doc-mvcc-range-transactions-test-report"></a>
## Mvcc Range Transactions Test Report

### Primary-key range MVCC verification (development)

Native implementation: src/mvcc_points.rs, src/snapshot.rs.
Executable integration: tests/mvcc_ranges.rs.
Reproducible benchmark: examples/mvcc_ranges_bench.rs.

#### Actual focused tests

`cargo test --offline --locked --release --no-default-features --test mvcc_ranges -- --test-threads=2`
completed with **10 passed, zero failed**, 1.00 second test time. Actual test
suite covers empty-range phantoms, unrelated writes, read-your-writes,
u64 max boundaries, exact update/delete conflicts, concurrent write skew,
multiple pages and two large values across native 16 MiB batches, range/
point/admission budget release, relational schema and empty table range
conflicts, stable typed rows, explicit autoincrement high-water overlay,
disjoint concurrent indexed rows with exact reopen, journaled relational
archived commits and exact authenticated recovered data, and deterministic
serial reference model (64 waves of 4 transactions). No failed operation
can publish staged changes. An intermediate 9-test run also passed; the
final version explicitly retains existing relational base-row CHECK and
autoincrement high-water corruption validation, and includes the tenth
regression test. Evidence: `qa_reports/linux-range-mvcc-focused.txt`.

#### Performance: observed real commits and exact values

Linux x86_64 shared cloud VM, AMD EPYC 9V45 reported, 9 logical CPUs available,
9.7 GiB RAM, 20 GB virtual storage. Physical SSD/NVMe model not exposed.
Rust 1.90.0, release without LTO / eight codegen units.
Both modes use encrypted native COW, same 4096-byte page size, 64-byte
deterministic raw values. Eight worker threads, 100 synchronized waves,
32-row disjoint primary-key read intervals/write 16 records per worker,
800 attempts per mode, no retries. Baseline uses exact whole-generation
snapshot validation; range mode uses exact interval validation.
Both independently reopen and verify every record byte and integrity
(100k, 1M and 10M). Executed including concurrent regression load, not
a controlled cold-cache or database-engine comparison.

`cargo build --offline --locked --release --no-default-features --example mvcc_ranges_bench`,
then `target/release/examples/mvcc_ranges_bench RECORDS TEMP_PARENT`.

| Records | Mode | Commits | Conflicts | Updated rows | Update stage seconds | Exact reopen verification seconds | Physical bytes |
|---:|---|---:|---:|---:|---:|---:|---:|
| 100k | Whole generation | 100 | 700 | 1,600 | 0.213535 | 0.162151 | 10,397,864 |
| 100k | Exact range | 800 | 0 | 12,800 | 1.520282 | 0.215843 | 19,985,112 |
| 1M | Whole generation | 100 | 700 | 1,600 | 0.276466 | 0.615523 | 91,633,040 |
| 1M | Exact range | 800 | 0 | 12,800 | 1.207345 | 0.559180 | 101,228,560 |
| 10M | Whole generation | 100 | 700 | 1,600 | 0.278746 | 4.815494 | 904,497,664 |
| 10M | Exact range | 800 | 0 | 12,800 | 1.258735 | 4.916507 | 916,942,888 |

10M both mode runs completed in 20.521793 s including load, updates
and exact reopen checks; child peak RSS 74,796 KiB (~73.04 MiB). Actual
data in `qa_reports/linux-range-mvcc-benchmark.txt`. Range validation
avoids false conflicts here, **not an eightfold speedup**; it commits
eight times as much actual work and also produces more COW pages.
No 100M/1B or SQL/general predicate/replication benchmark executed.

This is a Rust-only API, not a new language wrapper or independently
certified production distributed database. No new OS runtime tests or
native binary package claims in this report.

Compatibility compile checks passed: `cargo check --offline --locked --no-default-features --lib --bins` and `cargo check --offline --locked --features server --lib --bins` (existing unused-mut warning).

Full final-source regression: `cargo test --offline --locked --release --features server-pq -- --test-threads=2` exit 0, **289 passed, zero failed, thirteen intentional subprocess helpers ignored**. Includes all ten final range tests. See `qa_reports/linux-range-mvcc-full.txt`.


---

<a id="doc-pitr-test-report"></a>
## Pitr Test Report

### Authenticated physical PITR archive verification

Development-only checkpoint, ATOM DB 0.4.0 (no version increment). This is independent physical COW-page redo by native transaction generation, not SQL statement WAL or wall-clock PITR. No claim of certification or production readiness.

#### Executed build and integration tests

Linux x86_64, Rust 1.90.0, release profile LTO=false, codegen-units=8, offline locked dependencies.

- `cargo check --offline --locked --features server-pq`: passed (14.69s) with durable source-association implementation and dedicated API.
- `cargo test --offline --locked --release --features server-pq --test pitr -- --test-threads=1`: **3 passed, 0 failed** (31.94s). Verified:
  - Raw base and two native commits, exact selected-generation recovery without source file, large overflow blob, rollback, no-clobber existing destination, ciphertext authentication, wrong key, damaged/truncated/missing segment, genuine divergent branch and independent checkpoint, ordinary encrypted/journaled open blocked, association corruption blocked, and canonical archive path/alias destination refused.
  - Empty authenticated base, one record, final row deletion, exact independent restored native generations and record checks.
  - Relational tables, exact schema metadata and generated counters, foreign keys and composite/unique/covering/full-text indexes, schema rename/add/drop, Myanmar and emoji text, rolled-back SQL, source credential-only rewrap and dedicated reattachment, fresh independently encrypted recovery.
- Earlier pre-association native process-fault test: `cargo test --offline --locked --release --features server-pq --lib pitr::tests::real_pitr_crash_and_uncertain_archive_publication_recovery -- --test-threads=1 --nocapture`: **1 passed, 0 failed** (28.64s; six cases). Final association-aware unit fault tests independently passed as follows:

- `cargo test --offline --locked --release --features server-pq --lib pitr::tests:: -- --test-threads=1`: **2 passed, 0 failed, 2 intentional child-process helper ignores** (37.64s). Tests invoke the helper binaries themselves:
  - Three abrupt initialization exits: before marker publication, after marker visibility, after marker directory sync. Unacknowledged orphan base remains inspectable without association; visible marker blocks normal reopen and permits only verified dedicated continuation.
  - Six commit windows: before archive publication, after visible record, after archive directory fsync, after native header publication, injected definite prepublication failure and uncertain postpublication failure. Native source remains fail-closed; pending native journal can be inspected but not selected for ordinary native recovery. Restore exact authenticated prior/intended state independently according to archive publication, without changing source or journal bytes.

#### Actual scale smoke benchmark

Executed current release `target/release/examples/pitr_bench RECORDS WORKSPACE_TEMP_PARENT` for 100,000 and 1,000,000 deterministic 32-byte values (4KiB logical pages, initial bulk commit plus ten 1% update commits, total 12 archive segments including base). Both old and newest independently restored files matched every expected key/value and passed native integrity checks. Native encrypted commit journal baseline uses the same durability settings. Shared cloud VM with ext4 virtual disk, concurrent compilation/test processes; CPU/physical storage model unavailable, so results are descriptive, not controlled performance claims.

| Measure | 100,000 rows | 1,000,000 rows |
|---|---:|---:|
| Baseline journal writes | 0.404241 s | 1.129146 s |
| Archived journal writes | 0.880947 s | 2.911687 s |
| Source encrypted file | 5,964,072 B | 58,379,600 B |
| Additional archive | 5,897,088 B | 57,806,480 B |
| Archive authentication | 0.210616 s | 0.582608 s |
| Dedicated reattach with full exact prefix comparison | 2.611819 s | 2.444984 s |
| Earlier generation recovery | 2.710390 s | 5.354217 s |
| Latest generation recovery | 1.786821 s | 3.707974 s |
| Latest independent exact check | 1.271700 s | 2.506258 s |
| Peak child RSS | 68,336 KiB | 68,408 KiB |
| Total wall time | 14.456539 s | 24.505363 s |

Raw results: `benchmarks/pitr-linux-20261226.json`. The earlier and latest recovery durations must not be directly compared for throughput: shared VM scheduling, cache state and source generations differ. 100M/1B PITR were not measured.

#### Additional actual 10M record archive benchmark

Same raw 32-byte encrypted native workload, 10,000,000 records, 100,000 subsequently updated, 12 authenticated segments. Independently restored original and latest versions and verified all 10 million exact values plus native integrity in each. Exit 0, peak child RSS 68,916 KiB, total wall 123.686989s. Baseline journal writes 12.924113s; archived journal writes 26.631904s. Native encrypted source 582,650,688 bytes plus archive 577,015,088 bytes. Archive inspect 3.007251s, reattach exact prefix 12.111553s; earlier generation restore 22.258874s then separate exact check 8.881589s; latest generation restore 16.763001s then separate exact check 8.164317s. Shared VM with concurrent suite, not cold-cache/hardware-certified or billion-record result. Raw run in JSON.

#### Limits

Unix exclusive locks, private files and directory durability. Windows archive mode is not implemented; modern ordinary open guard remains cross-platform. Manual marker removal/rename/copy, hostile filesystem access or older binaries cannot be controlled by sidecar-aware software. Recovery explicitly creates a new encrypted native DB; no in-place repair, external checkpoint service, archive key rotation, online managed DEK rollover, retention manager, logical SQL WAL, wall-clock recovery or automatic distributed replay. Adversarial suffix rollback requires an independent trusted checkpoint. Process-exit/injected failures are not hardware-certified power-loss tests.


---

<a id="doc-recorded-time-pitr-test-report"></a>
## Recorded Time Pitr Test Report

### Recorded-time PITR implementation QA

Linux x86_64 development host, Rust 1.90.0, OpenSSL 3.5.10 ML-DSA
certificate support. Native archived records were encrypted; archive
durability and separate key retained. Real temporary fixture DBs and
loopback TLS used; no production user files or paid infrastructure.

#### Executed tests

- `cargo check --offline --locked --no-default-features --lib --bins`
  passed.
- `cargo test --offline --locked --release --no-default-features --lib pitr::tests -- --test-threads=2`:
  5 passed, 0 failed; two intentional crash-child helper ignores. Includes
  three new time tests (same-ms tie, exact historical restoration, backward
  clock rejection before native intent, source unchanged, timestamp
  tamper, authenticated mixed/regressive chain), actual v1 legacy
  read/append/recover, and the existing real process-abort archive tests.
- `python tools/qa/pitr_cli_e2e.py`: PASS, native raw and relational CLI
  generation and recorded-time restores, Unicode, full-u64 key, schema,
  indexes, malformed minimum, wrong key, time outside interval, no-clobber,
  source unchanged and fresh encrypted destination.
- `cargo build --offline --locked --release --no-default-features --bin atomdb`
  was executed for current source and actual previous published source
  (private GitHub commit 11591e469d517b05c0aa417f6bd2aae5534f0023, tree
  5bb3cfa562febb9bc02c1c33ede1042072f3d67e).
  `python tools/qa/pitr_time_legacy_e2e.py --old OLD_ATOMDB --new NEW_ATOMDB`
  PASS: old binary produced v1 archive; current appended, old appended
  again, both recovered exact values. Old binaries refused v2 archive
  reads and writes without changing source. v1 has no time recovery.
- `cargo build --offline --locked --release --features server-pq --lib --bins`
  and `python tools/qa/pitr_server_e2e.py`: PASS. Real strict-PQ TLS
  four concurrent authenticated clients made 40 exact archived commits;
  historical/current **recorded-time** recoveries verified 1/41 records,
  exact Myanmar data, durable AUTH3 control and process restart.

Actual logs: qa_reports/linux-pitr-time-*.txt.

Executable SHA-256:
```
f083f2b2c818d82706e4c2b055705359d3f0656e92dece4aa7f55846eab0d736  atomdb (server-pq build)
c08ebd08d68103c61e3762b394ade43c0d20f7cf66d6ecb9ef94f720b1a5f230  atomdb-server
fe1883d3158eb67f08ef53b2845b2114d36ffa7d1a1272f5bb36fccaa4dcff6b  libatomdb.so (server-pq build)
a9f96eedc8628aecf43cb97d18f61e0b3742b6126c53b96a29bfe535332aac89  atomdb (current no-default build)
794aa253d73cae89f45b78d0b6c43e76aa2ccc1f3d2ea30478c4a74e3b431068  atomdb (legacy no-default build)
```

#### Exact-data performance

`cargo build --offline --locked --release --no-default-features --example pitr_time_bench`;
run `target/release/examples/pitr_time_bench RECORDS TEMP_PARENT` with 100,000,
1,000,000 and 10,000,000 records. Host: virtual Linux x86_64, 9 available
logical CPUs, AMD EPYC 9V45 reported, ~9.7 GiB RAM, 20 GB virtual storage
mount. Exact physical SSD/NVMe device model and cold-cache status not exposed.
Release LTO disabled, eight codegen units for this QA. 4096-byte native
pages, 32-byte synthetic values, sorted bulk insert with encrypted journal
and authenticated physical archive, update 1% of rows, separate historical
and head time restores and full exact record checks. Benchmark executed
alongside native regression/server testing, not an isolated hardware
comparison. Child peak RSS observed with Linux getrusage.

| Records | Archived bulk s | Time selection s | Historical restore s | Latest restore s | Peak RSS MiB | Archive bytes |
|---:|---:|---:|---:|---:|---:|---:|
| 100,000 | 0.077214 | 0.013702 | 0.348548 | 0.333966 | 66.76 | 5,784,336 |
| 1,000,000 | 0.695132 | 0.098914 | 0.926621 | 0.904554 | 67.46 | 57,697,824 |
| 10,000,000 | 8.986365 | 0.988166 | 8.583761 | 7.943447 | 73.52 | 576,869,648 |

Every pre-update and head recovery checked every record byte and count
against the independent deterministic input (including all 10M records
in both restorations). Additional exact scans for 10M: 3.639368 s
historical and 3.904507 s latest. End-to-end host wall time was 40.205706 s
for 10M, including both restores and verified reads. See
`qa_reports/linux-pitr-time-benchmark.txt` for actual JSON and RSS.
No 100M/1B time-recovery benchmark: the three database copies and archive
would exceed current virtual disk; no claim beyond executed sizes.

#### Scope

Native code in src/pitr.rs and src/lib.rs, CLI in src/pitr_cli.rs.
No hardware power-loss verification, no external trusted time, no online
multi-node archive shipping or complete logical WAL. Existing 0.4.0 data
file and SDK interfaces remain; time selector native Rust/CLI only.

Full current source release regression: `cargo test --offline --locked --release --features server-pq -- --test-threads=2` exit 0, **279 passed, zero failed, thirteen intentional subprocess helpers ignored**. Includes latest topology crash fixture. See `qa_reports/linux-pitr-time-full.txt`.

Classical TLS build compatibility: `cargo check --offline --locked --features server --lib --bins` passed (pre-existing unused-mut warning).


---

<a id="doc-replica-archive-shipping-test-report"></a>
## Replica Archive Shipping Test Report

### Authenticated archive replica shipping — executed QA

Native code src/pitr_replica.rs, src/pitr.rs, src/snapshot.rs; CLI
src/pitr_cli.rs and trusted-local strict-PQ server control
src/bin/atomdb-server.rs. Native binary/recovery format unchanged.

#### Tests actually executed

- `cargo test --offline --locked --release --no-default-features --test pitr_replica`:
  final 3 passed, zero failed, 3.20 seconds. Tests include live export while
  ordinary source lock held, bootstrap/incremental import, exact independent
  historical and latest raw/relational recovery, Unicode/u64/large values,
  wrong key, independently pinned predecessor/target, tamper/truncation/
  trailing/budget failure, valid fork with forged transport header target,
  no-clobber, historical pin, authenticated replica marker, primary archive
  import denial and replica primary attachment denial.
- `cargo test --offline --locked --release --no-default-features --lib pitr::replica::tests -- --test-threads=1`:
  1 pass / 1 intentional child helper ignore, 2.56 seconds. Four real child
  process exits: before publication, after marker, after a visible segment,
  after segment directory sync. Verify no uncommitted data exposed, valid
  partial prefix, safe exact suffix resumption and complete values unchanged.
- `cargo build --offline --locked --release --no-default-features --bin atomdb --example pitr_replica_bench`
  then `python tools/qa/pitr_replica_cli_e2e.py`: PASS actual separate CLI
  primary/follower processes, private bundle copied to independent directory,
  authenticated historical pin export, replay/tamper denied, old and current
  recovery without the primary directory present at its original location.
- `cargo build --offline --locked --release --features server-pq --lib --bins`
  then `python tools/qa/pitr_server_e2e.py`: PASS real strict-PQ TLS and
  durable AUTH3 server, 4 concurrent authenticated clients/40 archived
  commits, trusted-local live initial/suffix bundle export and historical
  pin, recipient import, authenticated old/current time recovery exact
  1/41 rows from follower archive, primary bytes unchanged and restart.
- No-default and classical server `cargo check --offline --locked ... --lib --bins`
  both passed; pre-existing classical unused-mut warning.

Logs: qa_reports/linux-replica-*.txt. Intermediate iterations while
implementation changed are not claimed as final-source verification.
The final-source full server-pq regression is recorded below.

#### Actual benchmark: authenticated encrypted replica transfer

Linux x86_64, AMD EPYC 9V45 reported, 9 logical CPUs available, 9.7 GiB
RAM, 20 GB virtual mount (physical disk model not exposed). Rust 1.90.0,
release without LTO / eight codegen units; 4 KiB native pages and 32-byte
synthetic deterministic values. Real encrypted primary journal/physical
archive, initial bulk import, 1% record updates, bootstrap transfer and
only incremental ciphertext suffix to independent replica directory.
Measured local archive export/import (not WAN throughput) while other
native tests ran, no cache-flush comparison or network rate claim.
Historical and latest recovery verify every native value and record count.

`cargo build --offline --locked --release --no-default-features --example pitr_replica_bench`
then `target/release/examples/pitr_replica_bench RECORDS TEMP_PARENT`.

| Records | Bootstrap bytes | Incremental bytes | Initial export/import s | Delta export/import s | Historic/latest restore s | Peak child RSS KiB |
|---:|---:|---:|---|---|---|---:|
| 100,000 | 5,718,832 | 66,040 | 0.040532 / 0.040934 | 0.025098 / 0.022486 | 0.292272 / 0.284557 | 68,348 |
| 1,000,000 | 57,120,320 | 578,040 | 0.395558 / 0.351070 | 0.212880 / 0.199043 | 0.991203 / 0.968929 | 69,032 |
| 10,000,000 | 571,147,488 | 5,722,696 | 6.092784 / 3.269467 | 2.107852 / 1.961932 | 8.647957 / 7.988469 | 75,340 |

At 10M: 100,000 updated, archive 576,869,648 bytes (excluding small
replica role marker), primary native 582,505,928 bytes; exact historic/
current full verification 3.635300 and 3.693699 seconds. Total elapsed
46.712190 seconds including writing, shipping and both restores.
Only 5,722,696 ciphertext-bundle bytes for the update suffix, rather
than retransmitting the 571,147,488-byte bootstrap. All 10M records
compared exactly in both restored versions. No 100M/1B replica shipping
run on this storage capacity. See actual JSON/RSS logs.

Release build executable SHA-256:
```
b5e3a53efe4492e96440cb270aeed704d20aae73e4cdb9db633c2a26e893af22  atomdb (server-pq)
e7844725e7d9253e4bb69c42d559d0099d1776ecd103058a62bbf3f4b4b7a197  atomdb-server
d079294125c40eb6ebcf6fb789ce9b5a854d7cb2d3dd2332aebb83a81ab6d624  libatomdb.so (server-pq)
88a82293e1d8a85aab3986d6db0cea91b5b12389f4ac104910986c0623873b70  pitr_replica_bench
```

No claim of automatic streaming replica transport, synchronous replication,
leader election/consensus, hardware power-loss certification or all-OS
runtime. This is an explicitly authorized independent replica recovery
foundation using the actual native database and archive engine.

Full final-source release regression: `cargo test --offline --locked --release --features server-pq -- --test-threads=2` exit 0, **293 passed, 0 failed, 14 intentional subprocess helper ignores**. See `qa_reports/linux-replica-full.txt`.

#### Strict PQ authenticated remote pull — executed continuation

Source: `src/replica_pull.rs`, `src/server.rs`, `src/bin/atomdb-server.rs`; no archive/file format changes. Real strict-PQ listener and native follower application, named full-admin privilege, independently pinned TLS leaf before AUTH3 credentials, exact pins, bounded spool and chunks, separate archive key on follower.
- `cargo test --offline --locked --features server-pq --release --lib server::replica_pull::tests -- --test-threads=1`: 2 passed (frame bounds, live bootstrap/suffix, permission denial even other admins, wrong pin/key/budget, duplicate/out-of-order, single spool admission, cancel/disconnect cleanup, revocation after first chunk, exact independent recovery).
- `cargo build --offline --locked --release --features server-pq --lib --bins --example replica_pull_bench` then `python tools/qa/replica_pull_e2e.py`: PASS real separate primary and follower CLI, wrong pre-auth pin/byte budget and replay denied, 21 exact Unicode rows restored with primary offline.
- Full final release `cargo test --offline --locked --release --features server-pq -- --test-threads=2`: **295 passed, 0 failed, 14 intentional child helper ignores**. No-default and classical server checks passed.
- Actual logs: `qa_reports/linux-replica-pull-*.txt`.

Loopback benchmark (AMD EPYC 7763 reported, 9 available logical CPUs, 9.7 GiB RAM, 20 GB virtual disk; Rust 1.90.0 release, no LTO, 8 codegen units; encrypted relational 4 KiB pages, 32-byte BLOB per row, 1% per-row updates; concurrent build/regression). Time includes authentication, source export, TLS transfer and authenticated import. No WAN throughput or general performance promise. Every restored row and value checked.

| Rows | Bootstrap bytes | Delta bytes | Bootstrap pull + import s | Delta pull + import s | Restore s | Exact verification s |
|---:|---:|---:|---:|---:|---:|---:|
| 100,000 | 6,984,528 | 16,384,744 | 0.891102 | 0.853697 | 0.972946 | 0.633438 |
| 1,000,000 | 69,715,728 | 163,843,000 | 2.099508 | 5.438153 | 6.819813 | 2.383090 |
| 10,000,000 | 696,999,024 | 2,048,031,752 | 58.590584 | 143.632512 | 128.861996 | 14.313802 |

At 10M the initial pull + import took 58.590584 s, 100,000 per-row updates 127.130398 s, delta pull + import 143.632512 s, recovery 128.861996 s, full exact comparison 14.313802 s, total 521.691 s, peak child RSS 82,100 KiB. The delta is the physical COW tail, not just changed logical rows. In this workload, the existing per-row relational mutation flushes table and catalog staging, making the suffix larger than the initial packed load. Optimize batched relational update staging before claiming efficient delta size. The earlier raw benchmark had different write behavior; do not compare them as identical. Full 10M/100M/1B claims only where an actual benchmark completed.

Release artifact SHA-256 (actual build):

```
b7998740be74f2ec025724b550805665a65df2ecea17617f41a2b7a8b84d0d1a  target/release/atomdb
2cbbb25eed275d7b5aff3082d2f8e7f97ba20744f890f2360720f1200b4ee514  target/release/atomdb-server
fd06aaa91188c381048f9ee3954d7f8400fa9e7a98836af9fbbe9cb93c884352  target/release/libatomdb.so
e4b8c108bc48330e51165859599f6dfb3c2b4d47de6a78a09419b781efb03ba8  target/release/examples/replica_pull_bench
```

No autonomous continuous replication, quorum/leader election, failover or production certification. Explicit network pull does not eliminate independent pin management or bounded export's synchronous primary lock.

#### Coalesced relational updates — executed continuation

Verified actual source `src/relational.rs::RelTx::update_many` and `src/sql.rs::execute_update_run`; existing native page format unchanged. Native full-row replacements stream through one table/catalog staging; SQL consecutive same-table unindexed point updates (both local script and explicit remote prepared batch) use the private staged root and per-statement work charges/events. Existing buffer budgets, FK/CHECK/typed constraints, rollback/savepoints, indexed fallback, and remote pre-authorization remain enforced.
- Focused `cargo test --offline --locked --features server-pq --release --test batch_update -- --test-threads=1 --nocapture`: 6 passed; native/SQL exact physical growth for 20k rows/2k updates: row-by-row 24,576,000 bytes vs native and SQL batch each 94,208 bytes. Duplicate/missing IDs, iterator/constraint errors, indexed uniqueness, savepoints/overflow, encryption/PITR and snapshots checked.
- Focused `cargo test --offline --locked --features server-pq --release --test relational_tls_server remote_unindexed_update_run_preserves_acl_events_and_work_rollback -- --test-threads=1`: 1 passed, remote pre-authorization/reader/writer denial, ordered affected events and exact budget rollback.
- Prior exact source CLI rebuilt without default features; `tools/qa/batch_update_compat.py` actual prior/current plain and encrypted journaled database read/write and exact Unicode exchange passed. No-default and classical server release compile checks passed.
- Final full release `cargo test --offline --locked --release --features server-pq -- --test-threads=2`: **302 passed, 0 failed, 14 intentional child-helper ignores**. Logs under `qa_reports/linux-batch-update-*.txt`.

Same-VM loopback benchmark uses the existing `examples/replica_pull_bench.rs RECORDS TEMP_PARENT ROOT LEAF KEY [row|batch]`. AMD EPYC 7763 reported, 9 available logical CPUs, 9.7 GiB RAM, 20 GB virtual disk; Rust 1.90.0 release, no LTO, eight codegen units; encrypted relational 4 KiB pages, 32-byte BLOB, 1% sequential point updates. Actual 100k/1M paired row/batch runs; 10M batched run concurrent full-regression build and previous historical 10M row baseline. Observed times not controlled hardware throughput guarantees. Every restored row and value checked with source offline.

| Rows | Mode | Bootstrap bytes | Delta bytes | Initial pull/import s | Update s | Delta pull/import s | Restore s | Exact check s |
|---:|---|---:|---:|---:|---:|---:|---:|---:|
| 100,000 | row | 6,984,528 | 16,384,744 | 1.190984 | 0.779018 | 2.443992 | 1.156303 | 0.842468 |
| 100,000 | batch | 6,984,528 | 82,424 | 0.844734 | 0.057557 | 0.616682 | 1.295984 | 0.727317 |
| 1,000,000 | row | 69,715,728 | 163,843,000 | 3.128754 | 7.996698 | 10.064315 | 6.878813 | 2.072768 |
| 1,000,000 | batch | 69,715,728 | 709,112 | 3.710336 | 0.185076 | 2.468384 | 2.971029 | 1.772656 |
| 10,000,000 | batch | 696,999,024 | 6,984,280 | 41.190683 | 3.755543 | 45.660171 | 64.679411 | 125.255204 |

At 10M, prior row delta 2,048,031,752 bytes → actual batch 6,984,280 bytes (99.659% reduction); no change in record count/value size/initial packed bootstrap. Source page format, authenticated archive and follower binding remain unchanged. Indexed tables still use per-row fallback. Large BLOB rewrites, generic page reclamation, logical WAL and continuous replication/consensus are not solved by this coalescing.

Release artifact SHA-256 (actual build):

```
e1f2ee8900333f2a780206743dc56b5dc7f0504736aad6b8aad67dc1e6c0e18a  target/release/atomdb
35811da63c2eea5366a8fc4996151847087bf64be83b35fb56f41b0919de4b3a  target/release/atomdb-server
407a90a6879ebad1826d75d6957128f10ee1aa30b5222d44b833a146295b2438  target/release/libatomdb.so
8ec680f6a5a5f23cbb46dc19842ebaa6a52f0d5f5e36a27a396dd95c70461ab6  target/release/examples/replica_pull_bench
```

No production certification, no WAN or billion-record claim.

#### Independently signed automatic replica follower (2026-12-26)

Source paths: `src/pq_identity.rs`, `src/pitr.rs`,
`src/pitr_replica.rs`, `src/replica_pull.rs`, `src/replica_follow.rs`,
`src/bin/atomdb-server.rs`, `tests/replica_follow.rs` and
`tools/qa/replica_follow_e2e.py`.

Linux x86_64 release with the locked `server-pq` feature:
- `cargo build --offline --locked --release --features server-pq --lib --bins`: passed. [Build log](qa_reports/linux-replica-follow-build.txt).
- `cargo test --offline --locked --release --features server-pq --test replica_follow`: 6 passed, 0 failed. Dedicated signature identity/domain, immutable publication, enrolled role and bounded directory/watch, missing bridge, equivocation, historical conflict and temporary staging/hardlink retry. [Focused log](qa_reports/linux-replica-follow-focused.txt).
- `python tools/qa/replica_follow_e2e.py`: passed. Real separate strict-PQ server and CLI processes, independent ML-DSA-65 authority, conflicting signed intermediate rejected before publication, idle without network authentication, two live published targets, offline retry and server restart, revoked account denied subsequent target and exact source-offline recovery of four Unicode rows. Earlier fixture held an idle writer beyond the server's I/O timeout; the final test creates the third checkpoint before the first watch and publishes its independently signed target only later. No mutation retry or timeout bypass. [Process test log](qa_reports/linux-replica-follow-e2e.txt).

The 10M benchmark above measures native batch archive/pull and exact
recovery, not signed continuous follower throughput. No new 10M benchmark
was executed for this control-plane change. Independent authority input
and delivery are operator-controlled; no consensus, automatic promotion,
full distributed transaction guarantee or new non-Linux runtime claim.

Release regression evidence (same compiled source, unchanged tests and
timeouts):
- `cargo test --offline --locked --release --features server-pq -- --test-threads=2` stopped at relational TLS: 223 passed, 4 failed, 12 ignored. Four transport failures were BrokenPipe (temporal, local DROP) and WouldBlock (UUID, explicit batch). [Original failure log](qa_reports/linux-replica-follow-full-first-attempt.txt).
- `cargo test --offline --locked --release --features server-pq --test relational_tls_server -- --test-threads=1`: 17/17 passed, including all four initially failing tests, with no code, fixture or timeout change. [Serial recheck](qa_reports/linux-replica-follow-tls-serial-recheck.txt). This establishes a passing serial recheck, not proof that concurrent TLS timing failure cannot recur.
- Remaining integration test targets following relational_tls_server (replica_follow through uuid_type), same release flags, two test threads: 81 passed, 0 failed, 2 ignored. [Continuation log](qa_reports/linux-replica-follow-remaining.txt).
- Distinct passing tests: 210 (earlier suites) + 17 (TLS recheck) + 81 (remaining) = **308**, 14 intentional subprocess helpers ignored; no unresolved failing test in this sequence, but initial timing failures retained, not a single clean full run.
- `cargo check --offline --locked --release --no-default-features --lib --bins` and the same with `--features server`: passed. [Platform compile log](qa_reports/linux-replica-follow-platform.txt).

Artifact SHA-256 for this Linux build:

```text
15d484e01bbaa8e419d35d694632b327cb2c38a352a6959e352e1e233383e032  target/release/atomdb
82a035e337287cbc89111448b3e26ba9d9cb3d9b901e0de20c9adb605e6086ef  target/release/atomdb-server
69ecb2edd4f2b81be466dfd4f2afbcc5cf36335391f693c8ce8a9380db604316  target/release/libatomdb.so
```

#### Automatic independently verifying checkpoint authority (2026-12-26)

Implemented `src/replica_pull.rs` DISCOVER, native proposal selection,
strict AUTH3 admission and explicit empty-BUSY retry;
`src/replica_follow.rs` separate verification archive authority and
`src/bin/atomdb-server.rs` `client-pitr-authority`.

- Release build, locked `server-pq` feature: passed. [Build log](qa_reports/linux-replica-authority-build.txt).
- `cargo test --offline --locked --release --features server-pq --lib replica_pull::tests -- --test-threads=1`: 3 passed; verified actual native 257-commit history, exact bounded bridge, identity/fork and malformed frame denial, strict-PQ admission, revocation and exact recovery. [Focused log](qa_reports/linux-replica-authority-pull-focused.txt).
- `cargo test --offline --locked --release --features server-pq --test replica_follow -- --test-threads=1`: 7 passed; new authority local durable unsigned head recovery, distinct login key, outside history change and non-enrolled archive denial. [Focused log](qa_reports/linux-replica-authority-follow-focused.txt).
- `python tools/qa/replica_authority_e2e.py`: passed with real separate strict-PQ primary, verifying authority and follower CLI processes, two automatically discovered and signed targets, distinct keys, offline unsigned durable-prefix recovery, revocation denial, and exact four Unicode rows recovered from each independent archive after primary unavailable. [Process log](qa_reports/linux-replica-authority-e2e.txt).
- `python tools/qa/replica_follow_e2e.py`: prior independently signed follower flow passed unchanged. [Regression process log](qa_reports/linux-replica-authority-old-follower-e2e.txt).
- `cargo test --offline --locked --release --features server-pq --lib --bins -- --test-threads=2`: 71 passed, 10 intentional helper ignores, 0 failed. [Unit log](qa_reports/linux-replica-authority-unit.txt).

No WAN/throughput benchmark, consensus, independent Byzantine validation,
automatic cross-host signed manifest delivery or production readiness
claim. The authority signing key and archive authentication key require
independent trusted custody; source proposals have no authority until
verified and committed on the authority's enrolled archive.

Final whole-engine regression, locked release `server-pq`, all test
targets executed without changing timeouts or tests between suites:
- Unit and bin targets: 71 passed, 10 intentional ignores.
- All integration targets except relational_tls_server, two test threads: 222 passed, 4 intentional ignores. [Integration log](qa_reports/linux-replica-authority-integration.txt).
- `cargo test --offline --locked --release --features server-pq --test relational_tls_server -- --test-threads=1`: 17 passed, 0 failed. Serial from the outset because the prior checkpoint recorded parallel transport timing failures, not a timeout relaxation. [TLS log](qa_reports/linux-replica-authority-tls-serial.txt).
- Doc tests: 0 tests, command passed. [Doc log](qa_reports/linux-replica-authority-doc.txt).
- No-default and classical server release compile checks: both passed. [Compile log](qa_reports/linux-replica-authority-platform.txt).

**310 distinct tests passed, 0 failed, 14 deliberate subprocess helper ignores**. Linux build SHA-256:

```text
f8bb960942fd46778512b21613fd4ac3b543830fbbf07fbdc8041f40180f114b  target/release/atomdb
24c14d10e56f3a44055be6dcb95d079f01bd6a624e746f2143a4899e019d93bb  target/release/atomdb-server
7d4606d80d0dfac31f8a51a785fad5bfbef82094c54d0722f1a74fc4c3c39d57  target/release/libatomdb.so
```


---

<a id="doc-signed-static-topology-test-report"></a>
## Signed Static Topology Test Report

### Signed static topology QA (development checkpoint)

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


---

<a id="doc-snapshot-test-report"></a>
## Snapshot Test Report

### Shared immutable snapshot verification (ATOM DB 0.4.0)

Base exact private main 47585d0a533a151a949905ceb8021bc6dfcb3fde,
tree 5bdae79e708cb2e9af1ba47020b07e979ef2254e. No storage format,
dependency, C ABI or product version bump. Linux Rust 1.90 x86_64.

- cargo check --locked --offline: pass.
- CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8
  cargo test --release --locked --offline --test snapshot -- --test-threads=1:
  final 5 passed, zero failed, 2.81s. Initial 4 passed before adding panic
  recovery and final transaction callback test.
- Actual encrypted raw snapshot with 2,001 old entries including u64::MAX:
  scanner callback signals concurrent writer, waits for committed update,
  delete and insert transaction. All original rows exact across later
  batches, current 1,502 rows exact expected key operations, generation
  increment, old u64::MAX value retained. OS lock remains held after dropping
  explicit owner until last snapshot dropped, then reopen passes.
- Four writer threads each perform 50 transactional read-modify-write
  increments, four reader threads each read old snapshot 200 times behind
  start barrier; final counter 200 without lost increments, old value stays
  zero. Callback error rolls back, nested lock reentry rejected.
- Encrypted relational old schema/catalog and all three index types retained:
  unique numeric lookup, nonunique numeric postings and text exact Myanmar
  equality return old row membership after concurrent mutation and DROP
  INDEX operations plus creating a new table. Current catalog and updated
  records checked, old table count preserved, old index callback reentry
  rejected, final SQL event error cannot undo committed mutation.
- Two 10 MiB raw values exercise batch byte boundary and progression; exact
  records including u64::MAX, cancel after one, inverted range returns none.
- Actual writer thread panic after staging uncommitted update: shared mutex
  poisoned, current and old snapshot reads rejected, drop/reopen real
  encrypted file returns prior committed value and integrity passes.
- Windows/Android exact new source not executed (PC C: disk exhausted).
  Prior verified cross-platform engine checkpoints do not establish runtime
  testing of new shared snapshot API. Apple not verified.

#### Actual encrypted snapshot benchmark

Linux x86_64 AMD EPYC 7763 virtual machine, 9 visible CPUs ~9.7GiB RAM,
Rust1.90 release no-LTO/8 units, 4KiB pages, 64-byte values, TMPDIR=/tmp
memory-backed tmpfs (not physical durable storage or power-loss proof).
Single sorted bulk initial commit; reader's first callback explicitly
signals writer and waits for durable writer transaction containing 1,000
updates, 1,000 deletes, one insert; then continues old snapshot in bounded
batches. All initial and current values independently checked exactly;
new full integrity check also passed. Old scan time includes writer wait.
One run each, OS cache not forced cold.

| Initial | Old exact | New exact | Writer commit s | Old scan incl writer s | New scan s | Physical bytes before | Physical bytes after |
|---:|---:|---:|---:|---:|---:|---:|---:|
|100000|100000|99001|0.010113|0.091945|0.075526|9045392|9243920|
|1000000|1000000|999001|0.010378|0.940737|0.972031|90288840|90487368|

Old generation 1, new generation 2. Bounded 256 rows and 16 MiB per batch;
snapshots retain pages already kept by COW, no automatic reclaim. Physical
growth 198,528 bytes in both specific sampled transactions. Not a workload
generalization or independent peak RAM measurement.

Reproduce: CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8
cargo run --release --locked --offline --example snapshot_bench -- 1000000
Full Linux release locked offline regression: 82 passed, zero failed, four intentional crash helpers ignored (exercised by parent tests); snapshot integration 5 passed in 2.16s. All preexisting storage, crypto, index, recovery, ABI and external anchor tests passed.


## Strict-PQ network replicated-log delivery (2026-12-26)

Linux x86_64, locked Rust 1.90.0, release, `server-pq`, LTO disabled,
8 codegen units, six Cargo jobs. Network replication uses the native
encrypted election/log journal, not a simulated process or external database.

- Direct signed receipt test: 1 passed. The exact peer, proof digest,
  position and durable floor are bound by the signature; tamper rejected.
  [Focused log](qa_reports/linux-network-log-focused.txt).
- `python tools/qa/replicated_log_network_e2e.py`: PASS. Three independent
  V2 strict-PQ listeners: offline minority accepted but not committed;
  exact restart/resume; failed floor output withheld ACK, recovered exact
  log; wrong leaf before payload; stale certificate and malformed frame;
  missing prefix refused; independent committed byte checks and no
  plaintext journal. [Network log](qa_reports/linux-network-log-e2e.txt).
- `python tools/qa/election_network_e2e.py`: PASS, prior V1 election-only
  transport with separate real listeners, restart, minority, wrong pin,
  misbound signer and floor handling. [Compatibility](qa_reports/linux-network-log-v1-compat.txt).
- Locked server-pq release library and binaries built: [build](qa_reports/linux-network-log-build.txt).

Regression: `cargo test --offline --locked --release --features server-pq`
unit/bins (2 threads), all integration targets except relational TLS
(2 threads), relational TLS (serial), doc tests. Unit/bins **77/0/12**,
integration **229/0/4**, serial TLS **17/0/0**. Doc tests passed (0 executable).
Total **323 passed, 0 failed, 16 deliberate subprocess helper ignores**.
[Unit](qa_reports/linux-network-log-unit.txt),
[integration](qa_reports/linux-network-log-integration.txt),
[serial TLS](qa_reports/linux-network-log-tls-serial.txt),
[doc](qa_reports/linux-network-log-doc.txt).
No-default/classical server/standalone pq-identity compile checks passed:
[platform](qa_reports/linux-network-log-platform.txt).

Real build SHA-256:

- `atomdb`: `9ade54b83d855d4f8a633aa5288789fc799fa671d40beea5780d2c9b3d52f97f`
- `atomdb-server`: `7d62df09e1814b266a9963794d5b0c036b3851f60ab8db80ef22eec875a5a8e3`
- `atomdb-election`: `03ac9957a992809ab10584d4014c831f9d9106ac1baa49e030373c282974cb59`
- `libatomdb.so`: `72b9e6959cdbac08c128be009a3fa227c3911a798e3b4d9de736dd9a0634f3d1`

No native data application, writable leader promotion, conflicting-tail repair, historical catch-up, WAN performance or hardware power-loss claim.

## Quorum-only native raw database application (2026-12-26)

Exact locked Rust 1.90.0 Linux x86_64 release `server-pq`. Signed ATELECT2
raw-batch policy and dedicated encrypted native mode 3 are tested, not a
general distributed SQL database or writable leader.

- `cargo test ... --lib replicated_apply::tests -- --test-threads=1`:
  2 passed, 1 deliberate process helper ignore. Canonical bounded batch
  codec and actual abrupt child exit after native data sync before header
  publication, and after native header sync: old or exact new applied
  marker AND data, no duplicate apply on reopen. [Crash/codec](qa_reports/linux-native-apply-crash.txt).
- Correctly signed but malformed raw payload independently rejected by
  receiver without advancing durable state; raw and opaque membership
  pins differ. [Policy test](qa_reports/linux-native-apply-raw-policy.txt).
- `cargo test ... --test replicated_log -- --test-threads=1`: 4 passed,
  0 failed. Real independent native databases, minority no apply,
  exact Unicode/raw updates and deletes including u64::MAX, node mismatch,
  nonzero-key bounds, invalid opaque propose refused, exact fresh replay,
  ordinary raw/relational open refusal and encrypted bytes unchanged.
  [Focused](qa_reports/linux-native-apply-focused.txt).
- `python tools/qa/replicated_log_network_e2e.py --native-apply --legacy-cli PRIOR_ATOMDB`:
  PASS. Three real strict-PQ listeners, two separate exact encrypted
  native replicas, minority remains empty, restart no duplicate application,
  current and prior raw/relational writer rejection with unchanged SHA,
  independent verified native payload/absence. [Process log](qa_reports/linux-native-apply-network-e2e.txt).
- Explicit locked release library and binaries: [build](qa_reports/linux-native-apply-build.txt).

Regression: **80/0/13** unit/bin, **230/0/4** integration excluding relational
TLS (2 threads), **17/0/0** relational TLS serial, doc test command passed
(0 executable). **327 passed, 0 failed, 17 intentional subprocess helpers
ignored.** Locked no-default, classical server and standalone PQ release
compile checks passed. [Unit](qa_reports/linux-native-apply-unit.txt),
[integration](qa_reports/linux-native-apply-integration.txt),
[TLS](qa_reports/linux-native-apply-tls-serial.txt),
[doc](qa_reports/linux-native-apply-doc.txt),
[platform](qa_reports/linux-native-apply-platform.txt).

Exact tested Linux build SHA-256:
- `atomdb`: `5569d648527a77c9b86c69bdb73d5c2ee50053842ee34daba3c9dd73f83f94e9`
- `atomdb-server`: `376b71b88a4ba415c45dc154218d809e6221c0aa174db5d6f49fcda894dca8af`
- `atomdb-election`: `baccb235201615f350fd3a6703c9da0bab2aea459d1c1f17498d80c40059c5b2`
- `libatomdb.so`: `4d3b49b4d105019deafb3ef3abac11c188178ca4eb00865292d9c5025dfcfa4a`

No automatic online native apply, leader lease, general SQL or conflicting-tail recovery claim.

## Historical committed catch-up and older uncommitted conflict repair (2026-12-26)

Locked Rust 1.90.0 Linux x86_64 release `server-pq`. Actual authenticated
historical record publication and safe logical older uncommitted suffix
replacement, not an automatic leader election, general distributed SQL
or Byzantine-tolerant guarantee.

- `cargo test ... --test replicated_log -- --test-threads=1`: **6 passed**.
  Exact historical signed artifact and proof extraction, 1 MiB payload
  bound, newer vote retained, missing predecessor/proof mismatch/tamper
  rejected, exact historical reopen and re-transfer, older uncommitted
  suffix replacement and unchanged original journal bytes. [Focused](qa_reports/linux-historical-catchup-focused.txt).
- `cargo test ... --lib consensus_election::tests::historical_conflict_repair_crash_before_after_immutable_publication`: 1 passed. Actual abrupt
  subprocess exit before and after immutable historical record publication;
  old accepted suffix or exact committed replacement restored, old
  immutable records and exact proof retained. [Crash](qa_reports/linux-historical-catchup-crash.txt).
- `python tools/qa/replicated_log_network_e2e.py --catchup --native-apply --legacy-cli PRIOR_ATOMDB`:
  PASS three separate strict-PQ listeners. Missing predecessor refused,
  exact 1..4 historical transfer, exact retry from independent peer, all
  three reopened logs and dedicated encrypted native replicas match;
  previous network controls retained. [Network E2E](qa_reports/linux-historical-catchup-e2e.txt).
- `python tools/qa/replicated_conflict_network_e2e.py`: PASS, actual
  independent processes and term change; minority old accepted entry
  never applied, newer majority proof repairs older uncommitted suffix,
  immutable old journal bytes unchanged, exact restarted committed
  records and native mode3 application. [Conflict E2E](qa_reports/linux-historical-catchup-conflict-e2e.txt).
- Prior V1 election separate process fixture PASS: [V1](qa_reports/linux-historical-catchup-v1.txt).
  Locked server-pq release library/binaries built: [build](qa_reports/linux-historical-catchup-build.txt).

Regression: unit/bin **81/0/14**, integrations excluding relational TLS
**232/0/4**, relational TLS serial **17/0/0**, doc command passed (0 tests).
**330 passed, 0 failed, 18 intentional subprocess helpers ignored.**
No-default/classical/standalone pq-identity release compile checks passed.
[Unit](qa_reports/linux-historical-catchup-unit.txt),
[integration](qa_reports/linux-historical-catchup-integration.txt),
[TLS](qa_reports/linux-historical-catchup-tls-serial.txt),
[doc](qa_reports/linux-historical-catchup-doc.txt),
[platform](qa_reports/linux-historical-catchup-platform.txt).

Exact tested Linux release SHA-256:
- `atomdb`: `cf5b00d7bb705ad0c2d5685ae119065cefd85435dad92bf6cc3d13559e9224d9`
- `atomdb-server`: `3c2a680aa37266c156aed2bebe85d499893d3eab40cd0f787bcc73d7f7c5443a`
- `atomdb-election`: `8b4e1d10ee8edc2a50a44190b9286e7dc29f15816b28b67e301e9f9cffd6bd8e`
- `libatomdb.so`: `32a6f1e6c5a2102255ac02e3c7cf94b56d1535466816a825db70e0a377f747fd`

No unproved tail truncation, automatic election, inherited leader tail resolution or WAN-scale throughput claim.

## မြန်မာလို အနှစ်ချုပ်

သီးခြား node process များနှင့် TLS အမှန်တကယ် run၍ quorum မပြည့်ခြင်း၊ restart၊ wrong pin၊ stale term၊ historical catch-up၊ old minority conflict နှင့် native replica data ပြန်ရခြင်း စမ်းထားသည်။ Latest regression 330 passed / 0 failed ဖြစ်သည်။ Automatic writable failover/WAN scale အားလုံး အောင်ခြင်း မဟုတ်ပါ။

## Online quorum-only native application (2026-12-26)

Locked Rust 1.90.0 Linux x86_64 release `server-pq`. Real independently
running processes, not mock or simulated database.

- `python tools/qa/replicated_log_network_e2e.py --catchup --online-native --legacy-cli PRIOR_ATOMDB`:
  PASS. Three separate native raw encrypted files attached to actual strict-PQ
  listeners; minority accepted entries not applied; committed values verified
  through trusted online operator check; independently caught-up third node
  applies exact prefix; fresh correctly enrolled native file automatically
  replays all committed entries before listener readiness; exact values after
  shutdown/reopen; no duplicate apply and older/current ordinary direct writers
  reject. Log/floor, stale/pin and malformed-frame controls preserved.
  [Online E2E](qa_reports/linux-online-native-e2e.txt).
- Prior V1 election-only protocol actual process E2E PASS: [V1](qa_reports/linux-online-native-v1.txt).
  Explicit locked release build: [build](qa_reports/linux-online-native-build.txt).

Regression **81/0/14** unit/bin, **232/0/4** integration excluding relational
TLS, **17/0/0** serial TLS, doc 0; **330 passed, 0 failed, 18 intentional
process helpers ignored**. No-default/classical/standalone PQ release
compile checks pass. [Unit](qa_reports/linux-online-native-unit.txt),
[integration](qa_reports/linux-online-native-integration.txt),
[TLS](qa_reports/linux-online-native-tls-serial.txt),
[doc](qa_reports/linux-online-native-doc.txt),
[platform](qa_reports/linux-online-native-platform.txt).

Tested binaries SHA-256:
- `atomdb`: `43acd2bd97c96c043b3993ddf89d9672c2c9be093e1140fc7893451e331539e9`
- `atomdb-server`: `6c4ecd6344003abb31e5dffe0ebdba110328f07b852d2297ad83e4293552afd8`
- `atomdb-election`: `abdf0f61d491b6eeef85add28700555574356cd6782896cf8e8c61f370182d24`
- `libatomdb.so`: `1d29e8e9a897ea316a3c4e9cc1d772ff52b6654b756559a41e9e819dfe60f84c`

မြန်မာလို — actual node သုံးခုတွင် raw data ကို online apply လုပ်ပြီး restart အပြီး မူရင်းတိတိကျကျ ပြန်ရသည်။ အတည်မပြုရသေးသည့် minority data မဝင်ပါ။ Full regression 330 အောင်၊ 0 failed ဖြစ်သည်။

## Inherited committed prefix, signed heartbeat and native automatic failover — 2026-12-26

Actual release focused tests and separate processes (cumulative source drafts before the combined validation):

- `cargo test --release --locked --features server-pq --test inherited_network --test replicated_log`: inherited-prefix draft 1 + 7 tests passed, covered-prefix draft 1 + 7 passed. Both execute actual native signed log artifacts and independent TLS processes. Current-term barrier resolves old inherited tail without recreating old ACKs, exact historical committed entries are installed using later majority proof and bounded ancestry, original entry signed identities are retained. A later connected follower can install the previously covered prefix without obtaining an impossible old direct majority proof.
- Heartbeat-focused tests: 8 passed. `tools/qa/replicated_log_network_e2e.py`: strict-PQ TLS signed current-term contact and exact follower receipt; stale/replayed sequence rejected, contact not a commit or lease; preceding native and network checks also passed.
- `python tools/qa/automatic_election_network_e2e.py`: three independent native processes elected a leader using signed durable votes, wrote by authenticated majority, killed original leader, elected a new one, wrote a second batch, restarted original leader and caught it up by signed contact, and verified exact native values on all three. This is an opt-in fixed-membership native raw cluster; no relational distributed SQL or cross-shard transaction claim. Follower local reads are not quorum-linearizable.
- Initial inherited parallel regression reported a cached TLS probe failure and a later database-already-locked relational fixture failure under simultaneous jobs. The original evidence is retained, not relabeled as pass. Distributed serial suite rerun 4/0, relational serial rerun 6/0/1 deliberate ignore. Remaining eventual merged regression is tracked separately, not counted from these focused drafts.

Raw evidence in `qa_reports/inherited-prefix-focused-20261226.txt`, `inherited-prefix-e2e-20261226.txt`, `inherited-prefix-regression-initial-failure-20261226.txt`, `inherited-prefix-distributed-serial-20261226.txt`, `inherited-prefix-relational-serial-20261226.txt`, `covered-prefix-focused-20261226.txt`, `covered-prefix-e2e-20261226.txt`, `heartbeat-focused-20261226.txt`, `heartbeat-e2e-20261226.txt`, and `auto-election-e2e-20261226.txt`.

Implementation: `src/consensus_election.rs`, `src/consensus_log.rs`, `src/consensus_log_journal.rs`, `src/consensus_heartbeat.rs`, `src/election_transport.rs`, `src/election_auto.rs`, `src/replicated_apply.rs`, `src/pq_identity.rs`, `src/bin/atomdb-election.rs`. All peers must be configured with independent endpoint/membership pins and private state, floor and native files. Historical proof transfer is bounded; no dynamic membership or Byzantine fault-tolerant consensus certification.

### မြန်မာလို လက်တွေ့စမ်းသပ်မှု အကြောင်း
Node သုံးစက်ကို cloud process သုံးခုအဖြစ် သီးသန့်တည်ဆောက်ပြီး ကိုယ်ပိုင် signed membership, TLS leaf pin, encrypted state ဖိုင်, floor နှင့် encrypted native database တို့ကို ခွဲထားသည်။ Leader မဟုတ်သော node သည် signed vote နှင့် exact predecessor proof နဲ့အတည်ပြုပြီးမှ ACK ပြန်သည်။ Leader အဟောင်းက လက်ခံထားပေမယ့် commit မပြီးသေးသော tail ကို leader အသစ်သည် မူရင်း entry identity မပျောက်စေဘဲ ချိတ်ဆက်နိုင်ကြောင်း barrier ဖြင့် စမ်းခဲ့သည်။ သက်ဆိုင်ရာ committed proof ကို သီးခြား follower က သမိုင်းတစ်လျှောက် ပြန်ပို့ပေးနိုင်ကြောင်း စစ်သည်။ Signed heartbeat ကို replay သို့ term အဟောင်းဖြင့် ပို့လျှင် ပယ်သည်။ Heartbeat ရှိရုံနှင့် commit သို့ write/read lease မပေးပါ။

Leader ကို abrupt terminate လုပ်ပြီး ကျန် node များက term အသစ်ဖြင့် အလိုအလျောက်ရွေးချယ်ခဲ့သည်။ New leader က native quorum batch ထပ်ရေးနိုင်ပြီး old leader ပြန်ဖွင့်သောအခါ committed prefix ပြန်ဖြည့်ကာ node အားလုံးမှ exact values တူညီကြောင်း စစ်ခဲ့သည်။ ဒါဟာ fixed membership raw mode အတွက် လက်တွေ့စမ်းသပ်မှု ဖြစ်သည်။ Distributed relational SQL၊ multi-shard transaction၊ linearizable read၊ large-scale fault stress နှင့် independent review အပြည့်အစုံ မဟုတ်သေးပါ။

### Exact cumulative Linux release gate
`cargo test --release --locked --features server-pq --lib -- --test-threads=1` completed 81 passed, 0 failed, 14 intentional helpers. Subsequently `cargo test --release --locked --features server-pq --tests -- --test-threads=1` completed **335 passed, 0 failed, 18 deliberate ignored helpers**, including the same 81 unit tests (not counted twice), dedicated dense tests, replicated and inherited network tests and both TLS suites. Original prior draft failures preserved above; exact combined serial run was clean. See `qa_reports/combined-auto-dense-unit-20261226.txt` and `qa_reports/combined-auto-dense-integration-20261226.txt`.
