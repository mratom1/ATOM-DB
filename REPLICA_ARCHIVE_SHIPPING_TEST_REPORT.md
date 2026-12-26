# Authenticated archive replica shipping — executed QA

Native code src/pitr_replica.rs, src/pitr.rs, src/snapshot.rs; CLI
src/pitr_cli.rs and trusted-local strict-PQ server control
src/bin/atomdb-server.rs. Native binary/recovery format unchanged.

## Tests actually executed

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

## Actual benchmark: authenticated encrypted replica transfer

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

## Strict PQ authenticated remote pull — executed continuation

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

## Coalesced relational updates — executed continuation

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

## Independently signed automatic replica follower (2026-12-26)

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

## Automatic independently verifying checkpoint authority (2026-12-26)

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
