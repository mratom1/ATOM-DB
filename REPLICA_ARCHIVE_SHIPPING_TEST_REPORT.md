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
