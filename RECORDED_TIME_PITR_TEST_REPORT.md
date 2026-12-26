# Recorded-time PITR implementation QA

Linux x86_64 development host, Rust 1.90.0, OpenSSL 3.5.10 ML-DSA
certificate support. Native archived records were encrypted; archive
durability and separate key retained. Real temporary fixture DBs and
loopback TLS used; no production user files or paid infrastructure.

## Executed tests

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

## Exact-data performance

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

## Scope

Native code in src/pitr.rs and src/lib.rs, CLI in src/pitr_cli.rs.
No hardware power-loss verification, no external trusted time, no online
multi-node archive shipping or complete logical WAL. Existing 0.4.0 data
file and SDK interfaces remain; time selector native Rust/CLI only.

Full current source release regression: `cargo test --offline --locked --release --features server-pq -- --test-threads=2` exit 0, **279 passed, zero failed, thirteen intentional subprocess helpers ignored**. Includes latest topology crash fixture. See `qa_reports/linux-pitr-time-full.txt`.

Classical TLS build compatibility: `cargo check --offline --locked --features server --lib --bins` passed (pre-existing unused-mut warning).
