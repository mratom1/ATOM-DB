# Authenticated relational commit-intent journal verification
Linux x86_64, Rust 1.90, release, encrypted database. Existing raw journal and new relational journal focused tests: 7 passed, 2 deliberately ignored subprocess helpers. Actual child process abortion before intent, after intent, after header publication. Ordinary open denied pending intent; inspect verified exact generations, rows/tables; explicit new destination restored exact Unicode row updates, unique index behavior and counts, wrong requested generation refused, wrong raw mode refused, tampered intent refused, replay protection previously tested for raw journal. Source and intent bytes unchanged. Before intent crash preserved prior state. Normal commits/failed mutation rollback and hard-linked file refusal verified. C ABI integration 11/11 (including journal flag, relational SQL/close/reopen); relational TLS integration 15/15; actual CLI smoke strict ML-DSA key-login relational server with --rel-journal performed SQL commit, read, clean sidecar and reopen persistence. Python migration 5/5 regression. Classical server cargo check passed.

## Reproducible benchmark
`python tools/benchmarks/journal_bench.py --library target/release/libatomdb.so --rows 100000 1000000` after building native library. 1000 rows per committed batch, synthetic two-column unsigned ID / signed integer, one unique integer index, each exact row checked, native integrity check, reopen last row. Same plaintext workload and encryption, both final physical sizes match. Shared Linux environment/temp filesystem with concurrent compilation/regression; not controlled SSD/power-loss durability comparison.

| Rows | Journal | Insert s | Index s | Verify s | File bytes | Peak RSS KiB |
|---:|---|---:|---:|---:|---:|---:|
|100000|off|1.119389|0.562725|0.395650|13231024|83672|
|100000|on|1.042452|0.585408|0.321526|13231024|83728|
|1000000|off|9.980132|10.572603|3.872540|132575304|93848|
|1000000|on|10.649780|9.917228|3.317280|132575304|93920|

All rows validated exactly in each run. Peak RSS is per Python benchmark process cumulative maximum. This is scoped authenticated commit-intent WAL functionality, not general logical WAL/PITR or full multi-writer MVCC. Windows/Android/macOS journal runtime not validated in this release.

Full Linux release server-pq regression: 224 passed, zero failed, seven intentional crash-child helpers ignored.
