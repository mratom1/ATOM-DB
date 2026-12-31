# Measured ATOM DB core benchmark (Linux, 2026-12-24)

All recorded measurements are retained with their actual source, version and hardware. See README.md for the measured published 0.4.1 vs pre-publication 0.4.2 CI-built candidate comparison; exact historical measurements are not relabeled as final 0.4.2 binary runs. Historical 0.4.0 results are not renamed.

Rust 1.90.0 optimized release (thin LTO). Host reported AMD EPYC 7763, 9 logical CPUs, Linux 6.18.64 x86_64, 10,206,448 kB RAM (~9.7 GiB). Virtual filesystem, underlying SSD/NVMe unknown. Single-threaded test; 4 KiB pages, 64-byte synthetic value (8-byte LE key + zero padding), sorted sequential keys, seeded random lookups. Each transaction uses real `sync_data` then alternate superblock and `sync_all`; sorted bulk publishes one atomic transaction. No encryption implemented or enabled. Reopened after load, OS cache warm/mixed; cold-cache not measured. No OS cache flushing or fabricated measurements. `check` verifies every reachable record's structure/CRC, index ordering/fences and count; 10,000 random lookup values also matched expected bytes. Child peak RSS is measured high-water across subprocesses by Linux `getrusage`, not total system page cache or per-row memory.

| Rows | Sorted load seconds | Rows/s | Lookup P95 ms | DB bytes |
|---:|---:|---:|---:|---:|
| 100,000 | 0.196 | 509,067 | 0.0753 | 8,953,856 |
| 1,000,000 | 1.066 | 938,300 | 0.1710 | 89,411,584 |
| 10,000,000 | 6.800 | 1,470,531 | 0.1733 | 893,960,192 |
| 100,000,000 | 71.617 | 1,396,308 | 1.8405 | 8,939,425,792 |

Incremental path (100k records, batches of 1,000, 100 durable commits): 14.529 s, 6,883 rows/s, lookup P95 0.172 ms, 1,222,434,816 bytes (~1.22 GB). This is a known severe write-amplification problem, not hidden by the sorted benchmark. Both file sizes include old immutable pages. Peak child high-water RSS ~10–10.3 MiB across measured runs; OS cache excluded. 100M integrity verification took 87.349 seconds and overall process 162.808 seconds; P99 4.032 ms, maximum 20.027 ms. 100M load and check completed on this test host.

Raw P50/P95/P99/max, reopen, full integrity scan, file/CPU/RSS metrics in `benchmarks/bulk-linux.json`, `benchmarks/bulk-100m-linux.json` and `benchmarks/incremental-linux.json`. No joins, mixed concurrency, cold cache, equivalent competing-engine comparison, power failure or SQL benchmarks yet.

Reproduce:
```sh
cargo build --release --offline
python3 benchmarks/run.py --records 100000 1000000 10000000 --output benchmarks/bulk-recheck.json
python3 benchmarks/run.py --records 100000 --batch 1000 --output benchmarks/incremental-recheck.json
# For suitably provisioned disks: estimates are conservative; script skips if insufficient space
python3 benchmarks/run.py --records 100000000 1000000000 --output benchmarks/large-recheck.json
```
1 billion sorted records at this record/page size would require roughly 89 GB just for the file, plus filesystem/headroom. The available virtual disk is 20 GB; no billion-record test has been run. Larger, random, skewed values can require substantially more. Do not infer production throughput from this workload.

Benchmark executable SHA-256 `a78a0e31d8ad76bfefad1f018a5a5bb18ac3de1661bfd843aef9bd41f5a327ff`. The packaged binary adds logical import/export after those benchmark runs (storage implementation, benchmark workload and durability unchanged); actual packaged CLI import/export smoke and all final tests passed.

## 0.2.0 — repeat comparable workload with exact full-record validation
Release SHA-256 `50cf571d5765ae2af44ff5cba9dd6cf7fbe2bc3c57ffcaba4309e5c4341d32`. Same 4KiB format and durable commit settings. 8 MiB logical read-page cache + 8 MiB logical dirty staging. Every key and all 64 bytes of every record verified against deterministic generator on uncached full traversal, not just 10k random comparisons. OS cache state is not controlled. Separate runs, observed storage latency variability; not a claim of deterministic speedup.

| Rows | Sorted load sec | P95 ms | Verify seconds | DB bytes |
|---:|---:|---:|---:|---:|
|100,000|0.093409|0.017983|0.057460|8,953,856|
|1,000,000|0.984656|0.092583|0.610498|89,411,584|
|10,000,000|11.439715|0.113863|5.862426|893,960,192|
|100,000,000|70.166292|2.842046|58.591977|8,939,425,792|

100M full verification passed, P50 0.03745ms, P99 7.885122ms, max 36.696931ms. At 100M, P95 regressed relative to 0.1.0 (1.840465ms) despite median improvement and 20,692 cache hits / 19,308 misses; disk miss latency remains a bottleneck. 10M run load was slower as well. Need repeated controlled warm/cold benchmarks and more profiling. Process RSS high-water ~11.5 MiB for this run, excludes OS page cache, not a universal RAM bound. SQLite direct comparison in `benchmarks/comparative/RESULTS.md` (different SQL versus direct B+ implementation; no general performance claim).

100k incremental same 100 commits, 1,000 per transaction: **1.931476s vs 14.528730s**; **19,148,800 bytes vs 1,222,434,816** (98.43% less), P95 0.024907ms vs 0.172222ms. 10k sampled plus exact full record comparison all passed. Old committed pages still accumulate; this is write coalescing, not automatic reclamation. Raw JSON: `benchmarks/incremental-0.2-linux.json`, `benchmarks/bulk-0.2-linux.json`.

## 0.3.0 — slicing CRC, LRU, compaction
Same host/protocol; 8 MiB read and dirty budgets, single durable transaction and full exact value check. Cache conditions uncontrolled as before.

| Rows | Sorted load sec | P95 ms | Full exact verify sec | DB bytes |
|---:|---:|---:|---:|---:|
|100,000|0.055278|0.008977|0.031398|8,953,856|
|1,000,000|0.464558|0.045606|0.198302|89,411,584|
|10,000,000|6.843054|0.036268|2.409685|893,960,192|
|100,000,000|27.208307|1.231476|32.750037|8,939,425,792|

100M: 3,675,348 rows/s, median 0.018745ms, P99 3.482436ms, max 52.586ms, 21,018 cache hits / 18,982 misses, 2,048 cached pages. Child RSS high-water ~11.7 MiB (not OS cache or strict total memory bound). SQLite direct comparator 165.142s and P95 0.204ms, file 7.60GB: ATOM DB 0.3.0 ~6.07x faster on this specific sorted load, SQLite P95 ~6x faster and file smaller. No comparative SQL/concurrency claims. 100k incremental same 100 commits: 1.912s, 19,148,800 bytes, P95 0.019296ms.

Compaction churn benchmark 100k records, 5 rounds of updates/deletes, 50k live: source 95,727,616 bytes, new compacted file 4,485,120 bytes, 95.31% smaller, compaction 0.162s, exact value comparison all 50k plus source unchanged guarantee. Churn 11.529s. Benchmark source `examples/churn.rs`: `cargo build --release --offline --examples --bins` then `target/release/examples/churn NEW_SOURCE.atomdb NEW_COMPACT.atomdb` (new files only). Raw reports `benchmarks/churn-0.3-linux.json`, `benchmarks/bulk-0.3-linux.json`, `benchmarks/incremental-0.3-linux.json`.

0.3.0 benchmark executable SHA256: 421e7c36eb31f91a9460fc288577262e6536d1b20cb4232a3cc53fd4964e6a8e

## 0.4.0 actual relational workload
Two independent tables, same u64 IDs in each, Unicode TEXT (`မြန်မာ`) and UNSIGNED numeric columns (different exact values in each table), sorted bulk per table; one atomic multi-table durable commit. On the same Linux x86_64 virtual host; release Rust 1.90; 4 KiB pages; 10k seeded random table/ID lookups after full verification; no external engine. Verification includes both catalog/index integrity and **exact expected typed value** comparison of all rows after reopen. Cache warmed by verification, not cold. Distinct row shape vs 64-byte prior raw record benchmark (do not compare rates directly).

| Tables | Total rows | Commit seconds | Full exact verification sec | P95 lookup ms | DB bytes |
|---:|---:|---:|---:|---:|---:|
|2|200,000|0.079449|0.084206|0.014828|13,099,008|
|2|2,000,000|1.226746|1.333079|0.047559|130,588,672|
|2|20,000,000|10.829058|25.232361|0.054272|1,305,485,312|

Reproduce with `cargo build --release --offline --examples` then `target/release/examples/relational_bench NEW_FILE.atomdb 10000000` for 10M rows per table (20M total). Benchmark JSON in `benchmarks/relational-0.4*-linux.json`. Synthetic SQL correctness and transaction/crash regression tests passed; this is typed storage API bulk, not SQL parser throughput. No billion record v2, general SQL performance, concurrency, cold-cache, server or distributed claims.

## Opt-in live encrypted backing benchmark
Paired same-engine 100k, 1M and 10M synthetic Linux records (64-byte values, sorted bulk commit with sync enabled, 4KiB pages), plus Windows 100k, 1M, 10M and 100M, actual exact full-value verification. Reproduce using examples/encrypted_bench.rs. See TEST_REPORT_SECURITY.md for complete measured results, hardware, settings, and explicit limitations. Windows 100M encrypted insert 29.929540s vs plaintext 26.862727s, exact every record. No 1B encrypted claim.

## Offline encrypted copy-compaction churn
Linux 100,000 initial keys, 5 rounds of 1,000-key durable transactions, 50,000 live records, 64-byte values and 4KiB pages: encrypted physical bytes 96,666,552 → 4,533,016 (95.311% reduction), 2.326588s churn, 0.915315s compaction including checks, rekey and byte-for-byte comparison, then independent reopen+full verification 0.232316s. Exact all 50,000 visible records. Reproduce cargo run --release --locked --offline --example encrypted_churn -- 100000. See TEST_REPORT_SECURITY.md for hardware/settings/limitations.

Windows same workload: churn 4.289242s, compaction 0.417934s, independent reopen+verify 0.112232s, identical physical sizes and 95.311% reduction; exact all 50,000 records verified.

## Numeric UNIQUE B+ secondary index checkpoint
Linux same 100,000 synthetic relational rows, 64 deterministic equality lookups (forced table scan compared to persistent unique index; every returned value matched), P95 scan 38,085.407us vs index 90.530us, index build 1.751194s, all 100,000 index mappings verified, native bytes 9,588,736→16,044,032. One warm/mixed cache run; no universal performance claim. Reproduce unique_index_bench example, full hardware/settings in TEST_REPORT_ENGINE.md.

Linux 1M exact indexed mappings and 64 comparisons: scan P95 313,873.300us vs index 251.563us, index build 15.662936s. Windows 100k: scan P95 23,656.1us vs index 37.2us, index build 0.741271s. Windows 1M: scan P95 584,607.5us vs index 198.4us, index build 14.331862s. All sample workloads verified; one run each, no production performance guarantee.

## Nonunique encrypted numeric posting-tree benchmark
Linux 100k encrypted rows, 80k hot-value duplicates and 128 other groups; 32 selective queries, exact 5,001 matches compared to forced scans; hot 80,000 posting streamed, full 100,000 mappings verified. Forced scan P95 136,088.896us vs posting P95 6,233.075us; index build 4.464847s and full check .247258s. Measured high COW build overhead: physical 9,686,472→170,738,176 bytes, packed encrypted compaction 12,197,024 bytes in 2.236081s, all 100k verified. One synthetic run; see TEST_REPORT_ENGINE.md and nonunique_index_bench example.

Windows same encrypted 100k skew test: build 1.585824s, check 0.150281s, 80k streamed hot group 0.106868s, forced scan P95 90,356us vs posting 2,332.4us, packed compaction 1.436273s. Exact 5,001 selective matches and all 100,000 values verified; same physical sizes as Linux.

## Exact UTF-8 encrypted text hash equality benchmark
Linux 100k synthetic Myanmar dictionary-like text rows verified, 64 exact forced-scan versus text-hash lookup comparisons. Scan P95 119,631.878us vs text hash P95 337.313us, index build 2.722440s. Encrypted physical bytes pre-index 14,347,744→indexed 19,120,688→packed 17,730,992; compaction 2.690397s. All 100k mappings checked, no production guarantee. See TEST_REPORT_ENGINE.md.

Windows actual encrypted text equality 1M: exact all million entries and 64 comparisons, P95 forced scan 537,709.3us vs hash 102.9us, index build 40.665103s, physical 143,208,960→2,931,133,528→176,971,128 bytes after verified compaction (38.044280s). Substantial COW index-build amplification remains a measured optimization target.

Linux tmpfs 1M encrypted text equality exact all million entries and 64 comparisons, P95 forced scan 1,387,431.048us vs hash 1,904.948us; index build 93.652994s, full check 49.879107s, verified compaction 96.457558s, identical physical sizes to Windows. tmpfs is not persistent disk durability evidence.

## External exact encrypted rollback checkpoint
Linux tmpfs synthetic raw 100k and 1M, 4KiB pages, 64B sorted records, exact all values verified. Capture including integrity+digest: 0.090816s / 0.908344s; anchored open incl KDF + digest + integrity: 0.368049s / 1.179029s, committed ciphertext 9,045,392 / 90,288,840 B. O(committed bytes); no persistent disk proof or 1B claim. See TEST_REPORT_SECURITY.md.

## Shared immutable snapshot benchmark
Encrypted raw 100k/1M tmpfs synthetic rows, concurrent writer 1000 updates/1000 deletes/1 insert committed between old reader batches. Exact all old 100k/1M and current 99,001/999,001 values. Writer .010113/.010378s; old scan incl writer .091945/.940737s; new scan .075526/.972031s; retained physical growth 198,528 B each. One run, no physical disk proof. See TEST_REPORT_DISTRIBUTED.md.

## Optional encrypted commit-intent journal benchmark
Paired same engine encrypted raw 100k/1M rows (100 commits, batches 1000/10000), tmpfs, all syncs enabled, exact all values compared. COW .642815/6.928371s vs journal .824506/10.171551s; physical sizes identical 19,339,896/182,579,544 B, no pending sidecar after success. See TEST_REPORT_SECURITY.md. Not physical disk proof.

## Optional live credential rewrap
Linux tmpfs encrypted raw 100k/1M exact values, post-envelope ciphertext byte-identical, unchanged physical 9,045,392/90,288,840B and data generation. Rewrap .490363/.919494s, new credential open .676308/.553965s, host contention; fixed envelope writes, no data-key change. See TEST_REPORT_SECURITY.md.

### Globally sorted hash index bulk construction

Text and composite hash index create/rebuild use authenticated bounded external sorting of fixed-size hash/u64-ID pairs, then sorted singleton/posting chunks, rather than globally random COW insert order. Exact collision/uniqueness and format unchanged; see [SQL_DETAILS.md](SQL_DETAILS.md#doc-hash-index-bulk-build) and actual benchmark report. Temporary budget and uncommitted COW tail limits remain explicit.

See [TEST_REPORT_ENGINE.md](TEST_REPORT_ENGINE.md#doc-foreign-keys-test-report) for actual 100k/1M encrypted FK and packed numeric posting benchmarks, including incomplete old 1M baseline and temporary capacity caveat.

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-schema-rename) for transactional metadata-only table and column rename, reserved historical table names, backward compatibility and explicit ACL re-provisioning on restart. See [actual tests and benchmark](TEST_REPORT_ENGINE.md#doc-schema-rename-test-report).

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-schema-add-column) for transactional append-only column migration, canonical fill/default/CHECK, preserved index/FK metadata, bounded COW rewrite and limitations. [Actual tests and benchmark](TEST_REPORT_ENGINE.md#doc-schema-add-column-test-report).

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-schema-drop) for explicit transactional DROP TABLE RESTRICT, durable identity/name history, logical counts, ACL safety, compaction and limitations. [Actual tests and benchmark](TEST_REPORT_ENGINE.md#doc-schema-drop-test-report).

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-uuid-type) for exact fixed 128-bit UUID storage, strict typed bindings, unique/nonunique equality index, ABI v2 opt-in and compatibility. [Executed tests and benchmark](TEST_REPORT_ENGINE.md#doc-uuid-type-test-report).

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-decimal-type) for 38-digit exact decimal, hash equality, precise SUM and terminating AVG, capability-negotiated C ABI and documented limits. [Actual tests and benchmark](TEST_REPORT_ENGINE.md#doc-decimal-type-test-report).

## SQLite migration (verified, development)

See TEST_REPORT_SDK.md. 100,002 rows in 7.406201 s (128-row batches) and 8.759021 s (1024-row batches); 1,000,002 rows in 134.285865 s, encrypted target, two indexes, exact data comparison, full integrity and reopen checks, peak RSS 114,480 KiB. Shared tmpfs, concurrent regression load, not a raw storage benchmark. Source SHA256 unchanged.

## Relational authenticated commit-intent journal

See TEST_REPORT_SECURITY.md. 1M synthetic encrypted rows, 1000-row committed batches: COW 9.980132 s and journaled 10.649780 s inserts, both 132,575,304 physical bytes with unique index; exact rows/integrity/reopen verified. Shared Linux temp storage under concurrent regression, not physical SSD durability or universal performance claim.

## New authenticated-journal scale run (2026-12-26, 0.4.0 unchanged)

Actual Linux x86_64 shared VM (Intel Xeon Platinum 8573C, 10,206,444 KiB visible RAM, ext4 /dev/vdb virtual filesystem). Rust 1.90.0 release, LTO=false, codegen units 8, server-pq. All values below are measured, not estimates. Other build/test processes ran simultaneously; device characteristics, OS-cache drop and hardware flush behavior were not independently controlled. This is not an equivalent SQLite/PostgreSQL comparison or a cold-cache guarantee.

`examples/journal_scale.rs` creates an independent encrypted raw database with authenticated intent journaling enabled; 4 KiB pages, 64-byte synthetic record payloads with ID and state marker. Single sorted bulk transaction, then a separate transaction updating exactly 1,000 evenly spaced records, journal removed only after durable header sync. Reopen and 10,000 deterministic random indexed lookups, then exact ordered verification of **every** key and every value byte, checking the updated marker. No durability disabled. Disposable TempDir mounted on ext4 workspace (not tmpfs).

| Records | Bulk commit seconds | Update commit seconds | Exact full verify seconds | Indexed P50 / P95 / P99 / max (µs) | Physical bytes | Cumulative peak child RSS KiB | Verified |
|---:|---:|---:|---:|---|---:|---:|---:|
| 100,000 | 0.146798 | 0.139133 | 0.080168 | 1.766 / 17.496 / 37.499 / 3821.406 | 13,222,752 | 72,112 | 100,000 |
| 1,000,000 | 1.783720 | 0.158005 | 0.932704 | 17.319 / 44.271 / 979.070 / 4316.218 | 94,784,672 | 72,364 | 1,000,000 |
| 10,000,000 | 17.549689 | 0.222346 | 11.640690 | 22.567 / 110.732 / 1756.508 / 10072.019 | 910,374,920 | 75,428 | 10,000,000 |
| 100,000,000 | 284.463366 | 0.511888 | 152.643366 | 66.775 / 1776.387 / 3724.679 / 14747.211 | 9,035,145,728 | 76,284 | 100,000,000 |

100M total wall time 442.77s. Peak RSS is reported as aggregate child maximum so far, in KiB (not OS page cache); the last value is under 75 MiB. The 100M insertion time is higher than historical non-journaled and differently provisioned runs; do not compare unlike workloads. New verification guard and intent digest are included. Artifact and exact metadata: `benchmarks/journal-scale-linux-20261226.json`.

Reproduction (requires approximately 10 GB free workspace space for 100M; use an isolated disposable directory; one billion records beyond this host's 20 GB volume is NOT a passed benchmark):
```sh
cargo build --locked --release --features server-pq --example journal_scale
mkdir -p /path/to/disposable-benchmark
TMPDIR=/path/to/disposable-benchmark target/release/examples/journal_scale 100000000
```
No hardware power-cut proof, mixed analytical comparison or billion-record claim.

## Managed actual fresh-DEK rotation (unreleased 0.4.0)

See TEST_REPORT_SECURITY.md; native journaled relational encrypted 100k, 1M, 10M rows, exact rekey and reopen checks. On shared Linux ext4 VM the 10M 64-byte BLOB workload rotated 1,038,098,736-byte active file to same-size new physical epoch in 42.181541s, verified all 10M after reopen (20.349343s). Peak child RSS 67,424 KiB; old file retained. This is a serialized maintenance window, not lock-free zero-time cutover. 100M/1B actual rekey not executed due disk limits; the separate earlier 100M journal workload is not a rekey benchmark.

## Point concurrency and authenticated physical generation recovery (Linux, development)

Actual synchronized 100,000 encrypted raw 64-byte-record fixture with eight threads, 100 waves and 16 disjoint keys per writer: 800 attempted commits. Whole-generation validation accepted 100, rejected 700; exact point-set validation accepted all 800, no conflicts. Elapsed update stages 0.423894s and 0.767282s respectively (1,600 vs 12,800 actual updated rows). All 100,000 reopened values verified. This is avoidable conflict reduction, **not** a speed ratio or external-engine comparison. See DISTRIBUTED_DETAILS.md.

Authenticated native physical redo archive verified 100,000 and 1,000,000 32-byte raw record fixtures, 12 segments each, previous/current generation restored to new independently encrypted file with all values exact. 1M source 58,379,600 bytes + archive 57,806,480 bytes; baseline journal writes 1.129146s, archived writes 2.911687s, full previous generation recovery 5.354217s, current 3.707974s, peak child RSS 68,408 KiB, separate exact verification 2.986672s / 2.506258s. Shared Linux ext4 virtual host; not cache-controlled comparison. See TEST_REPORT_DISTRIBUTED.md and benchmarks/pitr-linux-20261226.json. Additional actual 10M raw 32-byte generation recovery: 12 segments, 100k updated, archive 577,015,088 bytes in addition to source 582,650,688 bytes, latest restore 16.763001s and complete exact check 8.164317s; earlier restore 22.258874s and exact check 8.881589s. Peak child RSS 68,916 KiB. Baseline/archived writes 12.924113s/26.631904s. Full 10M exact values verified at both generations. No 100M/billion PITR or distributed throughput benchmark claimed.

## Authenticated recorded-time recovery benchmark

Executed historical and latest recorded-time restore and exact byte/count
verification for 100k, 1M and 10M native raw records. For 10M (32-byte
values, 4KiB pages, encrypted journal and archive), selection 0.988166 s,
historical restore 8.583761 s, current restore 7.943447 s, peak RSS
75,288 KiB. See [TEST_REPORT_DISTRIBUTED.md](TEST_REPORT_DISTRIBUTED.md#doc-recorded-time-pitr-test-report)
for actual host, workload and caveats. 100M/1B recorded-time restore unexecuted.

## Exact primary-key range MVCC benchmark

Real encrypted 100k, 1M and 10M datasets, 800 synchronized disjoint
range/write attempts per mode. Range validation committed 800/800 with
zero conflict versus 100/800 whole-generation, 12,800 vs 1,600
actual updates; exact data reopened and checked in both modes. At 10M
range update stage 1.258735s, baseline 0.278746s; full range verification
4.916507s, peak child RSS 74,796 KiB. This is conflict reduction, not
8x throughput. See [TEST_REPORT_DISTRIBUTED.md](TEST_REPORT_DISTRIBUTED.md#doc-mvcc-range-transactions-test-report).

## Authenticated archive replica shipping benchmark

Actual encrypted 100k, 1M, 10M raw fixture export/import and exact
pre-update/latest follower restore. For 10M 32-byte values, bootstrap
571,147,488 bytes, suffix after 100k updates 5,722,696 bytes. Local
export/import 6.092784/3.269467s initial, 2.107852/1.961932s suffix,
peak child RSS 75,340 KiB; both restored versions fully verified.
Not WAN throughput or consensus. See [TEST_REPORT_DISTRIBUTED.md](TEST_REPORT_DISTRIBUTED.md#doc-replica-archive-shipping-test-report).

Strict-PQ remote relational replica pull: actual 100k, 1M and 10,000,000 exact recovered rows; see [replica transport test report](TEST_REPORT_DISTRIBUTED.md#doc-replica-archive-shipping-test-report) and [measured benchmark log](qa_reports/linux-replica-pull-bench.txt). Per-row relational update COW amplification is measured explicitly; no WAN or billion-record claim.

Unindexed native/SQL point update coalescing: 1M exact same-host physical suffix 163,843,000 → 709,112 bytes; 10M historical row baseline 2,048,031,752 → 6,984,280 bytes. See [executed comparison](qa_reports/linux-batch-update-bench.txt) and [existing replica report](TEST_REPORT_DISTRIBUTED.md#doc-replica-archive-shipping-test-report). Times scoped to observed workloads; not WAN or all-indexed throughput.

## Replicated raw local quorum and native application (2026-12-26)

Reproducible `cargo build --offline --locked --release --features server-pq --example replicated_apply_bench` and `target/release/examples/replicated_apply_bench 100000 4096` / `target/release/examples/replicated_apply_bench 1000000 4096`. Two independently locked native node stores, 3 configured members, two distinct majority acknowledgements, authenticated encrypted logs and independently synced floor output, dedicated encrypted mode-3 native databases, 64-byte deterministic records and 4096-entry maximum batches. Measured data below is local durable sequential bulk workload, not WAN throughput or single-record random query latency. Reopened both native files and checked every value, count and idempotence; no external existing DB engine.

    os=Linux-6.18.64-x86_64-with-glibc2.41
    available_cpus=9
    model name	: AMD EPYC 7763 64-Core Processor
    MemTotal:       10206448 kB
    Filesystem     Type 1K-blocks    Used Available Use% Mounted on
    /dev/vdb       ext4  20466256 2526124  16875172  14% QA-workspace
    rustc 1.90.0 (1159e78c4 2025-09-14)
    records=100000 row_bytes=64 batch=4096 local_nodes=2 configured_members=3 page_size=4096 durable=true independently_synced_floors=true encrypted=true committed_index=25
    elapsed_s=3.554946 quorum_log_s=0.807004 native_apply_two_s=2.725077 exact_reopen_verify_two_s=2.143350 end_to_end_records_per_s=28129.83
    batch_p50_ms=117.099 batch_p95_ms=294.948 batch_p99_ms=343.607 batch_max_ms=343.607
    native_a_bytes=18624368 native_b_bytes=18624368 log_a_bytes=8612576 log_b_bytes=8612576 floor_a_bytes=6656 floor_b_bytes=6656 exact_verified_records_per_replica=100000
    peak_child_rss_kib=71552 user_cpu_s=6.758928 system_cpu_s=1.020878 input_blocks=0 output_blocks=8

    os=Linux-6.18.64-x86_64-with-glibc2.41
    available_cpus=9
    model name	: AMD EPYC 7763 64-Core Processor
    MemTotal:       10206448 kB
    Filesystem     Type 1K-blocks    Used Available Use% Mounted on
    /dev/vdb       ext4  20466256 2526180  16875116  14% QA-workspace
    rustc 1.90.0 (1159e78c4 2025-09-14)
    records=1000000 row_bytes=64 batch=4096 local_nodes=2 configured_members=3 page_size=4096 durable=true independently_synced_floors=true encrypted=true committed_index=245
    elapsed_s=41.748371 quorum_log_s=13.081668 native_apply_two_s=28.096874 exact_reopen_verify_two_s=29.155370 end_to_end_records_per_s=23953.03
    batch_p50_ms=108.294 batch_p95_ms=509.145 batch_p99_ms=1025.723 batch_max_ms=1556.666
    native_a_bytes=186798264 native_b_bytes=186798264 log_a_bytes=85932456 log_b_bytes=85932456 floor_a_bytes=62976 floor_b_bytes=62976 exact_verified_records_per_replica=1000000
    peak_child_rss_kib=72224 user_cpu_s=67.167519 system_cpu_s=11.662539 input_blocks=0 output_blocks=0

[100k raw benchmark log](qa_reports/linux-native-apply-bench-100k.txt), [1M raw benchmark log](qa_reports/linux-native-apply-bench-1m.txt). No billion-record distributed claim.

## မြန်မာလို အနှစ်ချုပ်

အမြန်နှုန်းများသည် hardware၊ record size၊ cache၊ encryption၊ durability နှင့် workload တို့အပေါ် မူတည်သည်။ 64-byte record တစ်သိန်းကို local quorum နှင့် encrypted replica နှစ်ခုတွင် 3.55 စက္ကန့်၊ တစ်သန်းကို 41.75 စက္ကန့်ဖြင့် သိမ်းခဲ့ပြီး ပြန်ဖွင့်၍ နှစ်ခုလုံး၏ record အားလုံး တိတိကျကျ တူကြောင်း အတည်ပြုခဲ့သည်။ တစ်သန်းအတွက် native file တစ်ခု 186.8 MB၊ log တစ်ခု 85.9 MB၊ peak RAM 70.5 MiB ဝန်းကျင်ရှိသည်။ WAN သို့မဟုတ် ဘီလျံချီ distributed benchmark အောင်ပြီးဟု မဆိုလိုပါ။

## Actual 1,000,000,000-record encrypted dense snapshot — 2026-12-26

This is a specialized native **immutable, contiguous u64 ID, fixed-width 8-byte payload** workload, not a mutable SQL, distributed or arbitrary variable-width record benchmark. Dedicated mode 4 uses the existing authenticated native backing and B+ tree index, packed leaves with checked implicit offsets. The exact source experiment uses `examples/dense_bench.rs` (native mode4, compared with normal native raw mode1 on identical deterministic values). No compression trick or omitted values: every one of the 1,000,000,000 values is physically stored, an eight-byte payload per record. Both small and billion runs closed and reopened the encrypted database, visited all keys in sequence, compared every value, checked recorded count and authenticated pages, then tested 10,000 deterministic random lookups. Commit uses normal durable publication. Benchmark ran on a shared Linux x86_64 cloud ext4 virtual disk; physical hardware details not exposed, no controlled cache flush, other tests active, no cold-cache or competitors' performance claim. See exact host and log-derived measurements in `benchmarks/dense-linux-20261226.json` and original logs.

| Actual workload | Durable build | Physical file | Exact full verify | Random P95 |
|---|---:|---:|---:|---:|
| 100k dense | 6.713279 s | 930,432 B | 0.005827 s | 0.492 µs |
| 100k raw | 1.210769 s | 3,291,168 B | 0.024003 s | 1.923 µs |
| 1M dense | 1.520349 s | 8,143,792 B | 0.030091 s | 0.962 µs |
| 1M raw | 0.662722 s | 32,144,608 B | 0.223550 s | 449.481 µs |
| 10M dense | 1.890542 s | 80,211,816 B | 0.307298 s | 249.607 µs |
| 10M raw | 8.587939 s | 320,613,432 B | 3.945427 s | 2177.065 µs |
| **1B dense** | **99.151913 s** | **8,009,924,040 B** | **58.879535 s** | **3.628463 ms** |

1B exact values verified: **1,000,000,000**; 10,085,534 records/s build (including KDF/durable commit), 0.545230 s reopen, P50 406.441 µs / P95 3628.463 µs / P99 8563.940 µs / max 58545.854 µs, child peak RSS 66,824 KiB (65.26 MiB), user CPU 103.588612 s, system CPU 60.827384 s. Successful exit code 0; temporary file was removed and disk capacity recovered. Small cases include shared host noise, especially KDF/open and durable write timings; dense is not uniformly faster. 1B ordinary mutable native/SQL or equivalent concurrent/distributed workload remains unexecuted; no comparison against external database engines at this scale.

Reproduction:
```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo build --release --locked --example dense_bench
# choose an owned scratch directory with >=11 GB free for safe 1B run
target/release/examples/dense_bench 1000000000 /path/to/scratch dense
target/release/examples/dense_bench 10000000 /path/to/scratch dense
target/release/examples/dense_bench 10000000 /path/to/scratch raw
```

### မြန်မာလို စမ်းသပ်မှုနည်းလမ်းနှင့် ရလဒ်
1 ဘီလီယံ record ကို cloud 20 GB virtual ext4 disk ပေါ်တွင် အမှန်တကယ် ထည့်ပြီး 8,009,924,040 bytes (8.01 GB) ရှိသော native encrypted file ထွက်ခဲ့သည်။ Record တစ်ခုကို 8-byte payload အပြည့် ထည့်ထားပြီး u64 key ကို contiguous index အလိုက်တွက်ယူသည်။ Data တစ်ခုလုံးကို RAM ထဲမထည့်ပါ။ Commit ပြီး file ကိုပိတ်၊ password ဖြင့်ပြန်ဖွင့်၊ 1,000,000,000 record အားလုံး၏ key အစဉ်နှင့် value bytes ကို တစ်ခုချင်း တူညီကြောင်း စစ်ပြီးနောက် random lookup 10,000 ကြိမ်ကိုလည်း တန်ဖိုးမှန်ကြောင်း အတည်ပြုခဲ့သည်။ Write 99.15 စက္ကန့်၊ full verification 58.88 စက္ကန့်၊ peak process RAM 65.26 MiB နဲ့ အောင်ခဲ့သည်။ Database ကို အသုံးပြုပြီးသား production user data အပေါ် မစမ်းသပ်ဘဲ synthetic data သီးသန့် သုံးခဲ့သည်။

ဒီ mode သည် record အရှည်တူပြီး key အစဉ်လိုက် immutable snapshot များအတွက် ရည်ရွယ်ထားသည်။ Arbitrary mutable SQL၊ UPDATE/DELETE၊ general joins၊ distributed 1B workload အတွက် သက်သေမဟုတ်ပါ။ Benchmark တွင် disk cache ကို သီးသန့် flush မလုပ်ထားသလို cloud တွင် အခြား tests ပြေးနေသောကြောင့် အမြန်ဆုံး database ဟု ယှဉ်ပြိုင်ကြေညာရန် မလုံလောက်ပါ။ တူညီသော 10M synthetic workload တွင် dense file 80.21 MB၊ raw 320.61 MB ဖြစ်ပြီး အရွယ်အစား ~75% သက်သာခဲ့သော်လည်း 100k/1M build timing တွင် raw က မြန်ချိန်ရှိသည်။

## Same-host comparative matrix (2026-12-27; development)
64-byte records (uint64 key encoded LE then zero padding), ordered distinct keys, 10,000 deterministic indexed point queries and exact full-record verification in every engine. Single-threaded clients; background release compilation was active, OS cache mixed/uncontrolled. Engine-specific server and client configurations, durability on, unencrypted at rest for the main comparison; this measures the specified workloads, not equivalent functionality or universal ranking.

| Engine | Data/index MB (decimal) | Durable bulk load s | Client point P95 µs | Exact scan s |
|---|---:|---:|---:|---:|
| ATOM DB 0.4 mode 5 | 68.55 | 0.480 | 52.37 | 0.280 |
| ATOM DB legacy raw | 89.41 | 0.602 | 40.44 | 0.233 |
| SQLite 3.46.1 | 74.65 | 1.912 | 11.06 | 1.044 (incl integrity check) |
| LMDB 0.9.31 | 83.98 | 1.124 | 3.64 | 0.055 |
| RocksDB 9.10 uncompressed | 77.42 | 3.478 | 61.96 | 1.320 |
| RocksDB 9.10 Snappy | 14.87 | 4.298 | 85.88 | 1.664 |
| PostgreSQL 17.12 | 131.89 | 9.068 | 1116.01 | 1.854 |
| MariaDB 11.8.9 InnoDB | 109.05 | 23.500 | 9327.05 | 2.497 |
| MySQL 8.4.13 InnoDB | 109.05 | 13.462 | 6865.41 | 6.044 |
| MongoDB 7.0.14 WiredTiger Snappy | 29.86 | 19.482 | 7643.52 | 5.708 |
| DuckDB 2.0.1 | 23.34 | 2.908 | 4346.23 | 3.775 |

Data size: SQLite/ATOM/LMDB database file; RocksDB whole data directory after flush; PostgreSQL heap+indexes, global cluster 323.59 MB; MariaDB actual ibd file (allocated estimate 99.22 MB), global directory 272.01 MB; MySQL ibd file (allocated estimate 99.22 MB), whole directory 322.51 MB; Mongo collection storage+indexes, whole directory 344.73 MB; DuckDB file after CHECKPOINT. WAL/redo/global system catalogs not always part of table size. LMDB default sync single transaction, Rocks synchronous WAL batches of 10k, PostgreSQL binary COPY single transaction with fsync/synchronous_commit/full_page_writes enabled, MariaDB/MySQL LOAD DATA single transaction with flush_log_at_trx_commit=1 and doublewrite enabled, Mongo w=1/j=true batches 10k then fsync, DuckDB explicit transaction & checkpoint. PostgreSQL shared_buffers 8MiB, MariaDB/MySQL buffer pool 32MiB, Mongo 256MiB, DuckDB limit 256MiB and one worker; unlike resource budgets and client overhead explicitly prevent engine-wide claims. MongoDB 8.0.12 binary failed CPU topology startup in this VM; 7.0.14 was the actually executed version. Source and exact logs in benchmarks/comparative/matrix. No existing DB engine is linked into ATOM DB; comparators are isolated.

**မြန်မာရှင်းလင်းချက်။** တူညီသော 64-byte တန်ဖိုးနှင့် key တစ်သန်းကို engine မျိုးစုံဖြင့် သိမ်း၊ တစ်သောင်း random lookup ပြုလုပ်ပြီး record အားလုံး အမှန်တကယ်ပြန်စစ်ခဲ့သည်။ LMDB သည် read latency ကောင်းပြီး RocksDB Snappy/MongoDB/DuckDB သည် ထပ်နေသော data ကို ချုံ့ရာတွင် အားသာသည်။ Server DB ၏ latency တွင် client နှင့် loopback network overhead ပါဝင်သည်။ Test run အတွင်း regression build လည်း run နေသောကြောင့် အမြန်ဆုံးဆိုသော claim မပြုပါ။ Table size နှင့် global log/catalog size သည် မတူပါ။

The separate accelerated-CRC mode-5 same-host rerun at 10M: native packed 685,371,392 B, 3.981434 s, P95 11.662 µs; SQLite 757,690,368 B, 16.711931 s, P95 13.956 µs. Encrypted native packed 692,068,568 B, 6.434150 s, P95 49.944 µs. All native records exactly verified; SQLite comparator sampled values + integrity/count in that earlier run. One workload, not a blanket claim.

### Scope of later feature tests
Native mode4 fixed-width existing-value updates, resource profiles, streaming fixed-file import, local SQL snapshot, remote snapshot and raw quorum clients have separate integration evidence. The mode-6 compression checkpoint and its verification are recorded separately below. No claim of general mutable SQL 1B.

### Comparative runner verification
The comparative script executes every engine in a fresh Bash process, explicitly preserves failures before cleanup, validates that every expected receipt has the requested exact-record count, and exits nonzero if any comparator fails. Regression tests use synthetic receipts only to exercise failure and missing/incorrect-count paths. Historical measured receipts remain unchanged. Earlier LMDB point latency measured fetching a borrowed mapped pointer; the revised LMDB harness includes allocating and copying the complete 64-byte value before stopping the timer, matching the native owned-value result more closely. New and old timing scopes must remain labeled; server clients still have additional protocol overhead.

မြန်မာ။ Benchmark runner တွင် engine တစ်ခု မအောင်ပါက suite တစ်ခုလုံးကို pass မပြဘဲ အမှားပြန်ပေးသည်။ Record အရေအတွက် အတိအကျ စစ်ထားကြောင်း receipt တစ်ခုချင်းစစ်သည်။ အရင် LMDB ရလဒ်သည် memory-mapped pointer ရချိန်သာ တိုင်းခဲ့ခြင်းဖြစ်၍ ယခု data အပြည့် copy လုပ်ချိန်ပါ ထည့်တိုင်းမည်။ အရင်ရလဒ်ကို အသစ်နှင့် မရောထွေးပါ။

### Exact 10M and 100M compressed raw development runs
The 10M matrix used the same sorted 64-byte compressible fixture and exact reopened value verification, with mixed system caches, background compilation, different client overhead and storage accounting. Missing or failed comparators are not counted as passed. These are measurements of specific raw/native or comparator workloads, not a general SQL ranking.

| Engine/mode | Records | Physical or documented data/index MB | Durable insert s | Point P95 µs | Exact verified |
|---|---:|---:|---:|---:|---:|
| ATOM mode 5 packed | 10M | 685.371 | 7.559 | 18.234 | 10M |
| ATOM mode 1 raw | 10M | 893.960 | 4.724 | 69.199 | 10M |
| SQLite | 10M | 757.690 | 22.442 | 46.077 | 10M |
| LMDB borrowed result (historical timing scope) | 10M | 839.651 | 11.906 | 8.135 | 10M |
| RocksDB uncompressed | 10M | 773.923 | 39.576 | 26.750 | 10M |
| RocksDB Snappy | 10M | 148.383 | 31.677 | 60.854 | 10M |
| PostgreSQL | 10M | 1,317.216 | 91.444 | 2932.238 | 10M |
| MariaDB actual .ibd | 10M | 1,010.827 | 258.634 | 9814.535 | 10M |
| DuckDB (bounded range verification) | 10M | 230.175 | 55.288 | 23078.676 | 10M |
| ATOM mode 6 compressed, plain | 10M | 90.923 | 30.747 | 129.883 | 10M |
| ATOM mode 6 compressed, encrypted | 10M | 91.815 | 12.862 | 72.055 | 10M |
| ATOM mode 6 compressed, encrypted | 100M | 1,003.133 | 61.587 | 93.595 | 100M |

Mode 6 results were obtained with the pre-hash-probe-correction development implementation on the tail-run workload; the subsequent hash fix improves repeat-sequence detection without altering the storage format or justification for this prior measured result. Mode 6 is not yet a general SQL table format. The 10M DuckDB global full ORDER BY exceeded 256 MiB and failed, then the separate 100,000-key-range verification run exactly read all 10M values; do not present that as a successful global-order query. MySQL and MongoDB 10M exact numeric receipts were not retained and are not reported as passed. LMDB owned-copy 1M separate run: 83,980,288 bytes, 0.945334 s insert, 3.977 µs P95, exact 1M. Timings vary under shared cloud contention: plain vs encrypted numbers are not a controlled comparison, and compressible results must not be extrapolated to arbitrary data.

မြန်မာ။ Record 64 byte တွင် ထပ်နေသော 56 byte များပါသော synthetic data ကို သန်း ၁၀ နှင့် သန်း ၁၀၀ စမ်းပြီး အချက်အလက်အားလုံး ပြန်ဖတ်စစ်ထားသည်။ Mode 6 encrypted 10M မှာ 91.815 MB၊ 100M မှာ 1,003.133 MB ဖြစ်သည်။ Data မချုံ့နိုင်လျှင် အရွယ်အစားနှင့် မြန်နှုန်းရလဒ် မတူနိုင်သည်။ DuckDB 10M ကို 256 MiB ကန့်သတ်မှုဖြင့် အကုန် ORDER BY လုပ်စဉ် မအောင်ခဲ့သော်လည်း 100,000-key အပိုင်းခွဲပြီး ပြန်စစ်ရာ အကုန်တိကျခဲ့သည်။ အခြား engine တို့နှင့် hardware/resource budget တူညီခြင်းမရှိသည့်အတွက် အမြန်ဆုံးဟု မကြေညာပါ။ နောက်ဆုံး compression probe အမှားပြင်ထားသော code ကို သီးသန့် regression gate ပြန်စစ်သည်။

### Encrypted compressed raw 1 billion record exact verification (2026-12-27)
On the same Linux x86_64 cloud virtual ext4 storage, the pre-probe-correction mode-6 development benchmark durably committed 1,000,000,000 ordered 64-byte synthetic values (64 GB logical payload before keys/metadata), reopened the encrypted database and verified *every* key and value byte. Database file: 10,185,086,080 B. Insert/commit: 631.805271 s; 10,000 deterministic point lookups P50 318.757 µs, P95 5411.841 µs, P99 11181.611 µs, maximum 150810.802 µs; exact full verification 583.923630 s. Configured read/dirty buffers 8 MiB each, not an OS-wide RSS cap. Shared host was simultaneously executing the full regression build/test, and OS caches were not controlled. The highly compressible tail-run encoding is unchanged by the later LZ4 probe correction. Results are for native raw bulk load and point retrieval, not SQL, distributed operations, high-entropy 1B data, or a general database speed ranking. Exact log in benchmarks/comparative/matrix/compressed-1b.log.

မြန်မာ။ Encrypted mode 6 ဖြင့် 64-byte ထပ်နေသော raw record တစ်ဘီလီယံ (တန်ဖိုးစုစုပေါင်း 64 GB) ကို အမှန်တကယ် durability ပါထည့်သိမ်းပြီး ဖိုင် 10.185 GB ထွက်သည်။ 631.81 စက္ကန့်တွင် commit ပြီး၊ ဖိုင်ကို ပြန်ဖွင့်ကာ record တစ်ဘီလီယံလုံးကို byte အလိုက် 583.92 စက္ကန့်အတွင်း တိတိကျကျ စစ်ပြီးအောင်သည်။ 10,000 indexed lookup ၏ P95 5.412 ms ဖြစ်သည်။ Cloud မှာ အခြား regression test များပြေးနေပြီး cache condition တူညီမှု မထိန်းနိုင်သောကြောင့် အခြား workload အတွက် အလားတူရမည်ဟု မဆိုလိုပါ။ SQL, distributed 1B သို့မဟုတ် မချုံ့နိုင်သော 1B payload အတွက် သီးခြားလက်တွေ့စမ်းရန်လိုသည်။

### Durable mixed-write comparison (1M initial records, development)
30,000 distinct synthetic mutations (10,000 random-distributed existing updates, 10,000 deletes and 10,000 appends), 1,000 triplets per durable transaction, exactly verified all 1M surviving records after reopen. Timings vary with shared workload (the native test ran close to the end of the 1B and regression workloads), so the most actionable result is physical file growth from copy-on-write, not an absolute speed ranking.

| Mode | Before MB | After MB | Growth MB | Mutation seconds | Verified |
|---|---:|---:|---:|---:|---:|
| SQLite 3.46.1 | 74.650 | 75.395 | 0.745 | 5.359 | 1M |
| ATOM raw | 89.412 | 179.864 | 90.452 | 7.307 | 1M |
| ATOM packed | 68.551 | 156.471 | 87.921 | 7.831 | 1M |
| ATOM compressed | 9.048 | 73.023 | 63.975 | 27.871 | 1M |
| ATOM compressed encrypted | 9.141 | 73.741 | 64.600 | 3.609 | 1M |

This reveals a substantial limitation: copy-on-write currently grows the native file during scattered updates even when compression reduces initial size. Safe generation-aware reclamation/compaction of packed and compressed raw pages remains a priority. Do not hide churn growth by reporting only freshly packed snapshots. Native benchmark source `examples/mixed_raw_bench.rs`, SQLite comparator in `benchmarks/comparative/matrix/sqlite_mixed.c`, exact logs alongside. Native exact results were from the pre-probe-correction development build.

မြန်မာ။ Record တစ်သန်းရှိပြီး update/delete/insert တစ်သောင်းစီ ပြုလုပ်၍ ကျန်ရှိသော record တစ်သန်းလုံး ပြန်စစ်ခဲ့သည်။ ATOM compressed encrypted မှာ 9.14 MB မှ 73.74 MB သို့ ကြီးလာပြီး SQLite မှာ 0.75 MB ခန့်သာတိုးသည်။ Native copy-on-write သက်တမ်းကုန် page များကို လုံခြုံစွာ ပြန်အသုံးချခြင်းနှင့် ဖိုင်ချုံ့ပြန်ခြင်းကို အထူးဦးစားပေးရမည်။ အမြန်နှုန်းက shared system workload ကြောင့် မတည်ငြိမ်သဖြင့် အထက်ပါ နံပါတ်များကို အကြွင်းမဲ့ ranking မလုပ်ရ။

### Same-mode safe raw compaction after mixed writes
The explicit copy-based compaction utility was tested on the same 1M-record and 30K-mutation workload. Encrypted mode 6 source grew to 73,740,704 B; verified new same-format file is 9,239,784 B (64,500,920 B smaller, 6.086916 s copy/verification, exact 1M after reopen). Mode 5 source 156,471,296 B; verified new file 68,550,656 B (87,920,640 B smaller, 1.544140 s copy/verification, exact 1M). Source files were not overwritten; these results show a smaller verified replacement file, not immediate live reclamation or automatically reduced total storage while keeping both files. In-place space reuse remains separate.

မြန်မာ။ Record တစ်သန်းကို mutation ၃သောင်း ပြုလုပ်ပြီးနောက် mode 6 encrypted 73.74 MB မှ 9.24 MB၊ mode 5 156.47 MB မှ 68.55 MB သို့ compact copy ထုတ်နိုင်ပြီး record အားလုံးပြန်စစ်မှု အောင်ခဲ့သည်။ မူလဖိုင်မပျက်ဘဲ ဖိုင်အသစ်ထုတ်ခဲ့ခြင်းဖြစ်ပြီး live DB page အလိုအလျောက် ပြန်သုံးခြင်း မဟုတ်ပါ။

### Generation-aware live raw page reuse: same 1M / 30K mutation workload
After enabling live reuse on the exclusive native packed/compressed handle, both header roots remain protected; the file is not replaced. Incremental retirement quarantines replaced tree pages until a subsequent successful durable header publication. Overflow blobs retired by replacement are conservatively collected by a later bounded reachability refresh.

| Mode | Initial MB | Append-only prior after MB | Scan-only reuse after MB | Incremental reuse after MB | Reused allocations | Exact verified |
|---|---:|---:|---:|---:|---:|---:|
| Compressed encrypted | 9.141 | 73.741 | 39.515 | 26.756 | 11,360 | 1M |
| Packed | 68.551 | 156.471 | 104.874 | 87.237 | 16,903 | 1M |

Incremental encrypted mutation 4.552438 s and packed 2.341011 s, three refreshes each; first scan-only runs 18.198493s and 10.130270s respectively with five refreshes. These separately scheduled cloud runs are not controlled latency comparisons. Every surviving row was reopened and byte-exact verified. Physical file growth is reduced, not eliminated; explicit compact-copy is still needed to reduce a high-water mark. Real SQL/table databases use a different mode. The new policy remains opt-in.

မြန်မာ။ Database ကို အစားမထိုးဘဲ live page ပြန်သုံးမှု ပြုလုပ်၍ encrypted 73.74 MB အစား 26.76 MB၊ packed 156.47 MB အစား 87.24 MB ဖြင့် record တစ်သန်းလုံး အတိအကျပြန်ဖတ်နိုင်ခဲ့သည်။ အရင် generation ကို မသုံးတော့ကြောင်း durable commit အတည်ပြုမှသာ page ဟောင်းများကို ပြန်သုံးသည်။ File အရွယ်တိုးမှု လုံးဝပျောက်သွားခြင်းမဟုတ်သေးပါ။ SQL database အတွက် သီးခြား implementation လိုသည်။

### Real public museum and sports data (2026-12-27, cloud)

The public-domain [MoMA collection metadata](https://github.com/MuseumofModernArt/collection) CSVs contained 16,027 artists and 161,080 artworks; a derived bridge contained 176,922 references. All 354,029 typed rows were checked exactly after reopening. Baseline encrypted native size 1,289,646,120 bytes; SQLite (unencrypted) 89,788,416 bytes. Native same-format encrypted compaction prior to inline numeric singleton optimization 1,219,937,976 bytes; after the singleton optimization, 563,194,944 bytes. The latter is a full exact logical row/index comparison using the actual prior-format native file, not a synthetic estimate. The remaining gap is material and neither encryption nor numeric index format should be ignored. A real three-table artist join yielded 40/40 matched query runs; timing under concurrent tests is not a controlled speed ranking.

The public [Lahman SQLite archive](https://github.com/jknecht/baseball-archive-sqlite/releases/tag/2022) contains 27 tables and 610,197 rows; strict initial importer rejected the absence of `id INTEGER PRIMARY KEY`. Explicit mapped data-only import successfully verified all 610,197 rows on reopen in 287.95 seconds, source SHA-256 unchanged; encrypted native 120,882,832 bytes vs source SQLite 69,300,224 bytes. The source contains 37 nonfinite REAL values in one column; whole-column IEEE-754 binary64 BLOB mapping preserves original bits but not numeric SQL semantics. This initial comparison does **not** include 78 source indexes in native output, so it is not feature-equivalent.

မြန်မာ။ MoMA အစစ်အမှန် public data 354,029 rows ကို တန်ဖိုးတိုင်း စစ်ပြီး native index singleton ကို ပြင်လိုက်သည့်အခါ 1.290 GB မှ 563.2 MB သို့ လျှော့ချနိုင်ခဲ့သည်။ SQLite 89.8 MB ထက် ကြီးနေသေးသည်။ Lahman SQLite data 27 tables၊ 610,197 rows ကိုလည်း source မပြောင်းဘဲ exact စစ်ထားသည်။ Infinity ပါသော column တွင် မူရင်း bits ထိန်းထားသည့် BLOB conversion ကို အသုံးပြုထားသဖြင့် numeric SQL အပြည့်အစုံ ရသည်ဟု မဆိုလိုပါ။ လက်ရှိ data-only စမ်းသပ်ချက်သည် source index 78 ခုကို မပါသေး၍ တန်းတူ performance claim မပြုရ။

Lahman subsequent explicit index recreation: all 78 source index descriptors mapped/created, all 610,197 rows verified again after reopen and native integrity check. Encrypted indexed physical file 1,489,555,544 bytes; index creation and exact verification took 483.46 seconds under concurrent workloads. This is a real storage/performance gap, not a fair claim of full SQL or ordered B-tree equivalence: binary text/composite indices use exact equality hashing. Source database remains unchanged.

မြန်မာ။ Lahman source index descriptor 78 ခုလုံးကို native index အဖြစ် ဖန်တီးပြီး 610,197 rows အားလုံးကို ထပ်မံ exact စစ်ထားသည်။ Encrypted file 1.49 GB ဖြစ်လာပြီး source SQLite ထက် အများကြီးကြီးနေသည်။ Text/composite hash index များ၏ query ordering သည် source B-tree အတိုင်း အပြည့်အစုံမဟုတ်ပါ။

A second MoMA compaction after the relational medium-inline allocation change produced **194,780,744 bytes** with all 354,029 logical records and index mappings verified exactly. The original native 1,289,646,120-byte file thus falls by 84.9%; it remains about 2.17× the unencrypted SQLite 89,788,416-byte comparator. The original legacy 512-byte universal inline threshold caused whole overflow pages for ordinary medium rows; the new relational-only policy uses the existing inline encoding up to half-leaf capacity. This does not imply a universal storage ratio.

မြန်မာ။ Relational row အရွယ်အစားအလိုက် inline သိမ်းဆည်းပုံ ပြောင်းပြီး MoMA native ဖိုင်ကို 194.8 MB အထိ ထပ်မံလျှော့လိုက်နိုင်သည်။ 354,029 records နှင့် index များကို မူရင်းနှင့် တိတိကျကျ ပြန်စစ်သည်။ 1.290 GB မူရင်းထက် 84.9% သေးပြီး SQLite 89.8 MB နှင့် 2.17 ဆခန့် ကွာနေသေးသည်။

Lahman indexed real-data compaction using both storage changes: 1,489,555,544 bytes → 510,522,984 bytes, all 27 tables / 610,197 logical records and index entries verified by compaction. This is a 65.7% reduction of the initial indexed native file, but remains substantially larger than the source SQLite file.

မြန်မာ။ index 78 ခု ပါဝင်သော Lahman native DB ကိုလည်း 1.49 GB မှ 510.5 MB သို့ လျှော့နိုင်ပြီး 27 tables၊ 610,197 records နှင့် logical index များကို တိကျစွာ စစ်ထားသည်။ မူရင်း SQLite ထက် ကြီးနေသေးသည်။

Lahman repeated real player/batting JOIN (50 sampled players; native alias join vs source SQLite) produced 50/50 exact ordered query results. Observed P95: SQLite 34.90 ms, ATOM DB 24.08 ms with concurrent background benchmarks, not an isolated ranking.

မြန်မာ။ Lahman source player/batting JOIN query ကို 50 ကြိမ် စမ်းသပ်ရာ PostgreSQL မဟုတ်ဘဲ source SQLite နှင့် native ATOM DB ရလဒ် အစဉ်လိုက် အတိအကျတူသည်။

### NYC TLC public yellow taxi January 2025

Official source [NYC TLC Trip Record Data](https://www.nyc.gov/site/tlc/about/tlc-trip-record-data.page), January 2025 Parquet: 3,475,226 trip records, 59,158,238-byte compressed columnar file. Native encrypted DB 738,979,080 bytes. Python callback/Parquet conversion + typed streaming bulk + source digest took 1,154.96 seconds; every-row typed reopen verification 567.98 seconds. Indexed 100 point lookups P95 6.18 ms; GROUP BY payment_type COUNT(*) 23.54 seconds and all six groups matched an independent source aggregation. Concurrent jobs affected timings. PyArrow direct projected Parquet column count on the same data took 0.97 seconds (columnar analytical read, not equivalent transactional storage). This identifies a real gap in analytical projection and SDK conversion overhead; no fastest-database claim. Source SHA-256 and measured exact counts are in qa_reports/real-world-nyc-taxi.json.

မြန်မာ။ NYC TLC ရဲ့ public taxi ခရီးစဉ် 3,475,226 records အားလုံးကို native encrypted DB ထဲ ထည့်ပြီး ပိတ်ဖွင့်၊ တန်ဖိုးတိုင်းနှင့် payment type အလိုက် group ခြောက်ခုလုံး တူညီကြောင်း စစ်ထားသည်။ Python conversion အပါအဝင် 1,154.96s ကြာပြီး native point lookup P95 6.18ms၊ GROUP BY 23.54s ဖြစ်သည်။ Parquet column တစ်ခုကို projection သီးသန့်ဖတ်၍ aggregate လုပ်ရာ 0.97s ကြာသည်။ ထိုကွာဟမှုသည် analytical projection နှင့် conversion optimization လိုနေကြောင်း ပြသပြီး transactional DB နှစ်ခု တန်းတူ benchmark မဟုတ်ပါ။

The next numeric 2–8-ID inline posting optimization reduced the same fully verified MoMA native file from 194,780,744 bytes to **139,561,008 bytes**, preserving all 354,029 logical rows and indexes. Relative to the original native 1,289,646,120 bytes this is an 89.2% reduction; the native encrypted database is now about 1.55× the unencrypted SQLite comparator. Three actual large-department ordered listing queries were exact in SQLite, the original native, and medium-inline compacted native; compacted native was faster than the original but still slower than SQLite, while background jobs were running.

မြန်မာ။ Numeric posting 2–8 row IDs ကို inline သိမ်းနိုင်အောင် ထပ်တိုးပြီး MoMA native DB ကို 139.6 MB အထိ ထပ်မံသေးစေသည်။ 354,029 logical rows နှင့် index များ exact စစ်ထားသည်။ မူရင်းထက် 89.2% သက်သာပြီး SQLite ထက် 1.55 ဆခန့် ကြီးသည်။ ရွေးချယ်ထားသည့် listing queries သုံးခုတွင် result တူပြီး native compacted copy မြန်လာသော်လည်း SQLite ထက် နှေးနေသေးသည်။

Lahman small numeric postings show little additional benefit: 510,522,984 → 510,506,440 bytes, still 610,197 logical rows and all recreated indexes exact. That contrasts with MoMA's 55.2 MB additional savings and shows that optimization benefit is data/index dependent. The majority of Lahman source index shapes use native text/composite equality routes; small hash buckets and broader relational row encoding still warrant profiling and separate work.

မြန်မာ။ Lahman တွင် small numeric posting ပြောင်းလဲချက်က ထပ်မံသက်သာမှု အလွန်နည်းသည် (510.523 MB → 510.506 MB)။ MoMA မှာ အများကြီး သက်သာပေမဲ့ အခြား workload အားလုံးတွင် ထပ်တူ မဖြစ်နိုင်ပါ။ Text/composite index နှင့် row storage ကို ဆက်လက် profile လုပ်ရန် လိုသည်။

Actual public MoMA copied database CRUD test: indexed field update, deletion, insertion, explicit rollback and exact reopen checks passed; native integrity totals still 354,029 rows. The copied source database SHA-256 remained unchanged. Measured mutation sequence 0.56 seconds under concurrent jobs (not pure single-operation latency).

မြန်မာ။ Public MoMA data မိတ္တူဖြင့် indexed field update၊ delete၊ insert နှင့် rollback အစစ်အမှန် စမ်းသပ်မှု အောင်သည်။ မူရင်းဖိုင် hash မပြောင်းဘဲ ပြန်ဖွင့်ပြီးလည်း 354,029 rows နှင့် indexes တိကျကြောင်း စစ်ထားသည်။

Equivalent full-data SQLite reference for the same public NYC data: 3,475,226 typed rows exact after reopen; SQLite unencrypted physical 351,686,656 bytes, source conversion/digest/import 623.50s, exact reopen verification 519.36s, point lookup P95 0.189785 ms, group count 3.537s (six buckets). Native encrypted comparison 738,979,080 bytes, 6.179ms point P95, 23.544s group count. Both include Python source conversion/digest; CPU load differed over long concurrent runs. They are actual observed results, not security-equivalent controlled benchmarks. Native remains slower for this workload.

မြန်မာ။ NYC Taxi 3,475,226 records တူတူကို SQLite နှင့် ATOM DB နှစ်မျိုးလုံး exact စစ်သည်။ SQLite 351.7MB၊ lookup P95 0.19ms၊ group 3.54s ဖြစ်ပြီး encrypted native 739MB၊ P95 6.18ms၊ group 23.54s ဖြစ်သည်။ မတူသော encryption နှင့် concurrent workload အခြေအနေများကို ဖော်ပြထားပြီး native အပိုင်းမှ ဆက်တိုးတက်ရန်လိုသေးသည်။

### NYC Taxi packed rows and checked aggregation — repeat on the same data

A verified encrypted compaction of the original 738,979,080-byte relational database preserved **all 3,475,226 logical rows**, taking 82.903 seconds including the exact source/destination logical comparison. The new DB is **299,880,640 bytes**, 59.42% less than the original native DB and 14.73% smaller than the unencrypted SQLite reference (351,686,656 bytes). The source was not altered. Both earlier and current native readers must be distinguished: current code reads the legacy rows, but an old reader does not support ATROW003.

The final Linux release benchmark used AMD EPYC 7763 (9 available virtual CPUs, ~9.7 GiB visible RAM), virtual 20 GB disk, the same January 2025 Parquet dataset and same SQLite input reference. No simultaneous build/index job was intentionally started during the point and scan retest. This is a shared VM, not an exclusive hardware reservation. The native DB is encrypted; SQLite isn't. The row comparisons were exact for every sampled lookup, and all six group counts matched. This is not a security-equivalent universal ranking.

| Same workload | ATOM DB packed/encrypted | SQLite plain |
|---|---:|---:|
| Physical bytes, no payment_type secondary index | 299,880,640 | 351,686,656 |
| Full row SELECT by ID, 1,000 requests, first pass P95 | 1.142439 ms | 0.476613 ms |
| Full row SELECT by ID, same keys repeated, P95 | 0.335248 ms | 0.116298 ms |
| Unindexed GROUP BY payment_type, COUNT(*) | 6.121302 s | 3.195631 s |

The unchanged old native file, opened with the new code, took 10.604701 s on that same checked projected scan. A direct C API benchmark also compared 2,000 full-row results per pass, including the native SQL callback, against SQLite prepared SELECT with exact normalized digest: P95 native 0.569095/1.015912 ms and SQLite 0.317534/0.389199 ms for the two passes. Timings vary; the remaining lookup and scan gaps are real. Evidence: qa_reports/real-world-taxi-final-retest.json and real-world-taxi-C-point-final.log.

မြန်မာ။ NYC ခရီးစဉ် 3,475,226 rows ကို exact values တစ်ခုချင်းစစ်ထားသော encrypted compact file သည် 739 MB မှ 299.88 MB သို့ လျော့ပြီး SQLite 351.69 MB ထက် 14.73% သေးသည်။ Index မပါသော group scan သည် 6.12s နှင့် SQLite 3.20s ဖြစ်သည်။ Full-row lookup ကို တူညီသော key 1,000 ကြိမ် ပြန်စမ်းရာ P95 0.335ms နှင့် SQLite 0.116ms ဖြစ်သဖြင့် SQLite ထက် မမြန်သေးပါ။ C API စမ်းသပ်မှု၏ row results လည်း exact ဖြစ်သည်။ SQLite file encryption မပါသဖြင့် နှစ်ဖက်၏ security အနေအထား မတူကြောင်း သတိပြုရမည်။ 

With the **same payment_type secondary index** on both databases, the final streaming numeric-index build took **11.095 s** (prior native build 239.327 s; the measured SQLite build 11.042 s). Native physical size after indexing was 385,309,720 bytes vs SQLite 383,545,344 bytes. Full native integrity validation after index creation took 19.022 s and returned one table / 3,475,226 rows. Five alternating runs of the same GROUP BY returned all six exact counts: native median **0.181739 ms**, SQLite median **419.304 ms**. This is a specific query answered using native index cardinality metadata, not a generic aggregation speedup. See qa_reports/real-world-taxi-index-fast.json. Construction, integrity and query times are reported separately.

မြန်မာ။ Database နှစ်ခုလုံးတွင် တူညီသော payment_type index ထည့်ထားပြီး build time သီးခြားတိုင်းခဲ့သည်။ ATOM DB 239.33s မှ 11.10s အထိ လျော့လာ၍ SQLite 11.04s နှင့် နီးပါးတူသည်။ Index ပါပြီးနောက် size 385.31 MB နှင့် SQLite 383.55 MB ဖြစ်သည်။ Full native integrity check 19.02s အောင်ပြီး rows 3,475,226 ခု၊ group ခြောက်ခု တိကျသည်။ တူညီသော query ငါးကြိမ်စီ median 0.182ms နှင့် 419.304ms ဖြစ်သည်။ ယင်းသည် group count ကို index metadata အသုံးချသော query သီးသန့်အတွက်သာ ဖြစ်သည်။

### Cross-dataset packed-row verification

The same previously published ATROW003 encoder and verified compaction (no dataset-specific configuration) was run against two different public datasets, preserving every logical row and every logical index entry. MoMA (354,029 rows, 3 tables, text-rich museum descriptions and link records) decreased from 139,561,008 to 115,948,584 bytes (37.98 s including exact verification). Lahman (610,197 rows, 27 tables, mapped 78 indexes) decreased from 510,506,440 to 436,083,256 bytes (72.71 s including exact verification, concurrent compilation). The unencrypted SQLite baselines remain 89,788,416 and 69,300,224 bytes, respectively. These are not universal size wins: the native file still has considerable index overhead, particularly the many duplicated text/composite index buckets. A read-only profile of 73 relevant source SQLite index groupings found 58,225 groups of 2–8 row IDs, 17,249 of 9–16, 5,335 of 17–32, and 1,369 above 32. This identifies a general small-posting optimization opportunity beyond one workload. It is a profile of source group sizes, not a measured byte saving.

မြန်မာ။ NYC Taxi အတွက်သီးသန့် မဟုတ်သော packed row engine ကို MoMA နှင့် Lahman အစစ်အမှန် data များတွင် ထပ်စမ်းပြီး record နှင့် index တိကျမှု အားလုံးအောင်သည်။ MoMA 354,029 rows 139.56MB→115.95MB၊ Lahman 610,197 rows 510.51MB→436.08MB ဖြစ်သည်။ SQLite မူရင်းဖိုင်များထက် ဆက်လက်ကြီးနေသေးသောကြောင့် text/composite index bucket အရေအတွက်ကို source တွင် read-only profile လုပ်ခဲ့သည်။ ID 2–8 ခုပါသည့် bucket 58,225 ခုရှိပြီး အပို page တစ်ခုချင်းစီ မလိုအောင် ချုံ့နိုင်မည့် အလားအလာရှိသည်။ အပြီးစမ်းသည့် byte အရေအတွက်ကို သီးခြားဖော်ပြရမည်။

The new general text/composite/full-text inline hash posting format was then applied to the same packed-row copies. All source rows and every logical index ID matched the compacted files. Lahman encrypted 436,083,256 → **196,240,752 bytes** (43.446 s including exact comparison, concurrent build), a 55.0% further reduction, and a 61.6% reduction relative to the earlier 510,506,440-byte compacted file. The native file is still about 2.83× the 69,300,224-byte plain SQLite database. MoMA remained **115,948,584 bytes**, 354,029 exact rows (30.306 s); its few text indexes mainly hold large groups, so this optimization does not reduce its size further. No special case was introduced for either dataset.

မြန်မာ။ Text/composite/full-text index အားလုံးအတွက် small posting encoding ကို သုံးပြီး Lahman 436.08MB→196.24MB အထိ ထပ်လျော့ခဲ့သည်။ 610,197 records၊ 27 tables နှင့် index logical entries အားလုံး တိကျသည်။ SQLite 69.3MB ထက် ကြီးနေသေးသည်။ MoMA တွင် အုပ်စုကြီးများသောကြောင့် ထပ်မံမလျော့ဘဲ 115.95MB အတိုင်းဖြစ်သည်။ Database အားလုံးတွင် အလိုအလျောက် တူညီစွာ သက်သာမည်ဟု မဆိုလိုပါ။

Final public cross-dataset query retest, same exact SQL results on source SQLite and both native layouts. No other compilation or index build was intentionally run during the test; cloud VM shared host and different encryption modes mean timings are observations, not universal rankings. Each primary/text/composite lookup had 200 requests; each join 50; each grouping three full runs. Native before/after both used the final code (different physical layouts). All native result rows matched SQLite. Values are P95 milliseconds except the two grouping rows (median elapsed milliseconds across three whole queries).

| Public data / query | Native earlier layout | Native latest layout | SQLite |
|---|---:|---:|---:|
| MoMA primary point | 2.156 | 2.085 | 3.247 |
| MoMA text grouping | 1,315.322 | 855.830 | 80.988 |
| MoMA numeric indexed grouping | 96.090 | 52.832 | 69.396 |
| MoMA three-table join | 4.028 | 2.232 | 5.447 |
| Lahman primary point | 1.594 | 0.556 | 5.576 |
| Lahman text indexed equality | 7.212 | 5.252 | 10.351 |
| Lahman composite equality | 3.338 | 2.290 | 0.783 |
| Lahman two-table join | 11.028 | 8.768 | 4.038 |

The latest native layout had lower observed latency than the preceding native layout on these eight shapes. SQLite remained faster for MoMA text aggregate, Lahman composite equality and Lahman join. Retest logs and exact query scripts accompany these results. See qa_reports/real-world-{moma,lahman}-broad-retest.json.

မြန်မာ။ တူညီသော SQL နှင့် parameter ကို သုံးပြီး MoMA နှင့် Lahman အတွက် primary lookup၊ text/composite index lookup၊ group နှင့် JOIN အမျိုးမျိုးကို exact တိုက်စစ်သည်။ Native layout အသစ်က ရွေးထားသော workload ရှစ်မျိုးစလုံးတွင် ယခင် native layout ထက် တိုင်းတာချိန် နည်းခဲ့သည်။ သို့သော် MoMA text GROUP BY၊ Lahman composite equality နှင့် Lahman JOIN တို့တွင် SQLite က ပိုမြန်နေဆဲဖြစ်သည်။ ဖိုင် encryption မတူခြင်းနှင့် shared VM timing ကွာခြားမှုကို ထည့်တွက်ရမည်။ ရလဒ်အားလုံး exact ဖြစ်သည်။

### Cache and API-path profiling, three different public databases

The new opt-in Rust example `rel_lookup_profile DATABASE PASSWORD_FILE TABLE IDS_FILE` compares native direct get and prepared SQL for the same verified row IDs, starts each API at a fresh bounded read-cache setting and checks every value. On 1,000 repeated IDs in NYC/MoMA/Lahman, 8 MiB held the sampled pages, with zero cache misses on the second pass; prepared SQL P95 0.014197 / 0.027121 / 0.013895 ms respectively. This is Rust in-process timing, not a direct SQLite C/Python comparison. Increasing cache beyond the working set is unnecessary.

A separate **same C API, equal cache budget, 5,000 queries per pass** NYC benchmark uses the new optional SDK buffer control, native encrypted packed DB and plaintext SQLite, with exact normalized row digest for all queries. Warm-pass P95 in ms: 8MiB native 0.119414 / SQLite 0.025017; 32MiB native 0.012363 / SQLite 0.010249; 64MiB native 0.021741 / SQLite 0.017714. Thus 32MiB is effective for this larger sampled working set, near parity with SQLite in that specific observed warm workload. Cold/first-pass timings varied (see actual log). No universal cache size, memory use or speed guarantee. Keep low-memory profiles and select larger cache if the actual working set warrants it.

မြန်မာ။ Rust direct get နှင့် SQL လမ်းကြောင်းကို NYC၊ MoMA၊ Lahman သုံးခုတွင် တစ်မျိုးစီ ID 1,000 အတိအကျ ပြန်စမ်းရာ 8MiB cache တွင် နောက်တစ်ကြိမ်ဖတ်စဉ် cache miss 0 ဖြစ်ပြီး SQL P95 0.014–0.027ms ဖြစ်သည်။ C API နှစ်ဖက်တူညီသော memory 32MiB နှင့် ID 5,000 ပြန်စမ်းရာ ATOM DB 0.0124ms၊ SQLite 0.0102ms ဖြစ်သည်။ 8MiB တွင် ATOM 0.1194ms ဖြစ်သဖြင့် workload ကြီးလာသည့်အခါ cache လုံလောက်ခြင်း အရေးကြီးသည်။ Mobile/low-memory အတွက် 8MiB သို့မဟုတ် နည်းသော config ကို ဆက်သုံးနိုင်ပြီး ရလဒ်အတိုင်း သင့်တော်သော profile ရွေးနိုင်သည်။ Database encryption ကွာခြားချက်နှင့် shared VM timing ကန့်သတ်ချက် ရှိသည်။

The larger native 5,000-key profile also confirms that cache demand is workload-dependent. On the repeated SQL pass at 8 MiB, NYC had 5,014 misses and MoMA 4,513; at 32 MiB each had zero. Lahman People had zero misses already at 8 MiB (838 cached pages). No reason to force 32 MiB on that working set. These are actual cache counters, not an estimated RAM requirement. All 1,000 and 5,000-key profiles check every returned row against a reference native read; the C paired benchmark separately validates against SQLite. The `qa_reports/real-world-{taxi,moma,lahman}-cache-5000.log` files retain both first/warm passes, direct/prepared API and 0/8/32/64 MiB settings.

မြန်မာ။ ID 5,000 ပြန်ဖတ်ရာတွင် NYC နှင့် MoMA တို့က 8MiB cache မှာ miss ရှိသော်လည်း 32MiB သို့ပြောင်းမှ miss 0 ဖြစ်သည်။ Lahman People မှာ 8MiB ဖြင့်ပင် miss 0 ဖြစ်ပြီး cache ပိုတိုးရန် မလိုသည်။ တူညီသော data အမျိုးအစားမဟုတ်သဖြင့် အမြဲတမ်း cache တစ်ပုံစံတည်း ပေးခြင်းထက် အလုပ်လိုအပ်ချက်ကို အခြေခံရွေးရမည်။

### Medium hash postings: real dataset verification

A further generic delta-varint hash posting format (9–128 IDs, bounded 256-byte body) was evaluated on copies of the public encrypted databases. All rows and every logical index ID matched the previous format. Lahman native **196,240,752 → 98,904,128 bytes**, 66.009 s including full exact comparison, concurrent gate work; this is 80.6% smaller than the older 510,506,440-byte compacted native copy, and about 1.43× the plaintext SQLite 69,300,224-byte source. MoMA **115,948,584 →115,944,448 bytes**, 48.898 s including exact comparison, a one-page difference. High-cardinality singleton and very large postings cannot benefit from this specific medium-group encoding; sparse IDs exceeding the bounded byte budget fall back to the tree. The same code is used for text, composite and full-text posting buckets in every table.

မြန်မာ။ 9–128 ID အုပ်စုများကို delta variable-length စနစ်ဖြင့် သက်သာစေသော hash posting format ကို public DB copy နှစ်ခုတွင် စမ်းပြီး row နှင့် index ID များအားလုံး တိကျကြောင်း စစ်ထားသည်။ Lahman 196.24MB→98.90MB၊ SQLite plain 69.3MB ဖြစ်သည်။ MoMA မှာ 115.95MB မှ page တစ်ခုစာသာ သက်သာသည်။ အုပ်စုအရွယ်အစား မတူသောကြောင့် workload အားလုံးအပေါ် အကျိုးသက်ရောက်မှု အတူတူ မဟုတ်ပါ။ 

### Delta layout: exact query and durable mutation retest

Native old/new layouts were opened by the same final code, compared to the same public source SQLite. All result rows matched. Shared VM timing remains variable; no other build was intentionally running. P95 lookup/JOIN milliseconds and median whole-query grouping milliseconds:

| Workload | Previous native | Delta native | SQLite |
|---|---:|---:|---:|
| MoMA primary point | 1.502 | 0.962 | 2.352 |
| MoMA text GROUP BY | 714.920 | 1155.284 | 112.096 |
| MoMA numeric GROUP BY | 103.335 | 158.764 | 123.050 |
| MoMA three-table JOIN | 1.968 | 2.061 | 3.241 |
| Lahman primary point | 0.156 | 0.109 | 0.333 |
| Lahman text index | 3.058 | 2.388 | 3.249 |
| Lahman composite equality | 0.971 | 0.955 | 0.147 |
| Lahman two-table JOIN | 2.820 | 3.410 | 0.428 |

This is not a universal latency improvement; text aggregates and several joins/composite queries remain slower, and some layout-to-layout timings regressed. Actual reports in qa_reports/real-world-{moma,lahman}-delta-retest.json.

On **separate disposable copies**, each workload performed 100 indexed-field updates, 100 deletes, and 100 inserts in one durable transaction; reopened exact changed-index query matched all 200 affected output rows, deletes were absent, explicit rollback matched unchanged results, native full integrity totals remained 354,029 and 610,197, SQLite quick check passed and SHA-256 of the original source files was unchanged. SQLite used WAL and synchronous FULL; ATOM DB was encrypted with native COW commit. The two modes are not security-equivalent.

| 300 operations / one transaction | ATOM DB encrypted | SQLite plain |
|---|---:|---:|
| MoMA mutation seconds | 0.311909 | 0.060035 |
| MoMA file bytes before→after | 115,944,448→128,997,664 | 89,788,416→90,021,888 |
| Lahman mutation seconds | 1.131736 | 0.030613 |
| Lahman file bytes before→after | 98,904,128→117,346,552 | 69,300,224→69,386,240 |

The large relational COW write amplification remains a priority. The earlier native live reuse applies to raw mode 5/6 only, not this relational workload; do not claim the issue is solved. The reproducible script broad_mutation.py and actual reports real-world-{moma,lahman}-mixed-copy-report.json record the measurement.

မြန်မာ။ Delta layout နှင့် ယခင် layout ကို တူညီသော engine code ဖြင့် SQLite source နှင့် SQL result အကုန်တိကျစွာ တိုက်စစ်သည်။ အချို့ lookup မြန်လာသော်လည်း GROUP BY နှင့် JOIN တချို့မှာ နှေးလာသည်။ ထို့ပြင် public DB မိတ္တူများတွင် update 100/delete 100/insert 100 ကို durable transaction တစ်ခုဖြင့် စမ်းသပ်ရာ rollback၊ index နှင့် data အားလုံး exact ဖြစ်သည်။ Lahman native 1.132s နှင့် SQLite 0.031s၊ native file 98.9→117.35MB ဖြစ်သဖြင့် relational COW write amplification ကို ထပ်မံပြင်ဆင်ရန်လိုသည်။ Raw mode page reuse ရှိပြီးဖြစ်သော်လည်း SQL relational ကို အလိုအလျောက် မဖြေရှင်းသေးပါ။

Explicit safe encrypted compact-copy after these **real mutations** reclaimed all of the observed growth: MoMA 128,997,664→115,940,312 bytes (13.429s) and Lahman 117,346,552→98,908,264 bytes (26.680s), exact logical rows and indexes after reopen. The source mixed copy was retained; this is an explicit non-destructive operation, not transparent live SQL reuse. New useful records remain, so the compacted size need not be exactly the pre-mutation size.

မြန်မာ။ ပြင်ထားသော public DB မိတ္တူများကို encrypted compact-copy သီးသန့်ပြုလုပ်ရာ MoMA 129.00→115.94MB၊ Lahman 117.35→98.91MB ဖြစ်ပြီး record နှင့် index အားလုံး ထပ်စစ်အောင်သည်။ ဤနည်းသည် မူရင်းမပြောင်းဘဲ file အသစ်ထုတ်ခြင်းသာဖြစ်ပြီး live relational page reuse အလိုအလျောက် လုပ်နိုင်ပြီဟု မဆိုလိုပါ။

### Relational two-header reachability census

A read-only scanner traverses both authenticated headers, catalog descriptors, row trees, unique/nonunique/composite/full-text index trees, nested postings and overflow pages. It counts current reachable pages separately from older-header-only pages; the latter are protected, not free. Actual public mixed copies (300 mutations already committed):

| Public workload | Allocated pages | Current reachable | Fallback-only protected | Unreachable by both | Logical unreachable bytes |
|---|---:|---:|---:|---:|---:|
| MoMA | 31,176 | 28,094 | 715 | 2,367 | 9,695,232 |
| Lahman | 28,360 | 24,089 | 840 | 3,431 | 14,053,376 |

This is an exact reachability census at the two ordinary committed headers, not a guarantee of reclaimability when historical snapshots/archives are retained. No source DB was modified. The earlier raw reuse regression plus relational census gate passed 25 tests, two intentional crash helpers ignored. Subsequent opt-in allocator must use the protected union and preserve semantic root references; census results alone do not enable reuse.

မြန်မာ။ Relational ဖိုင်၏ authenticated header နှစ်ခုမှ catalog/table/index/posting/overflow tree များကို စစ်၍ current reachable page၊ fallback အဟောင်းအတွက် ထိန်းရမည့် page နှင့် နှစ်ခုလုံးမှ အမှန်တကယ် မရောက်နိုင်သော page များကို သီးခြားရေတွက်သည်။ Lahman write ပြီးနောက် page 3,431 ခု (logical 14.05MB) သည် header နှစ်ခုလုံးမှ မလိုတော့သော်လည်း page 840 ခုသည် fallback အတွက် ဆက်လက်ထိန်းရသည်။ MoMA တွင် 2,367 pages မရောက်နိုင်တော့ပါ။ Source DB ကို မပြောင်းဘဲ စစ်ထားသည်။ 

### Opt-in relational reclamation: first real mixed-copy measurements

The ordinary exclusive relational handle can opt into a two-header-protected free page pool. The initial allocator candidate was exercised from the **already-mutated same input files** on independent disposable copies. Both append-only and reuse executed the same 100 updates, 100 deletes and 100 inserts in a durable transaction, then matched indexed result rows, deleted IDs, rollback, full native integrity, and unchanged source SHA. Reuse does not call compact-copy or truncate the file. The first read-only marking/full check on opt-in was timed separately.

| Public dataset | Append-only growth | Reuse growth | Reused pages | Mutation time append-only / reuse | Enable time |
|---|---:|---:|---:|---:|---:|
| MoMA | 13,586,760 B | 5,620,824 B | 1,926 | 1.084 / 0.490s | 5.519s |
| Lahman | 19,823,848 B | 8,578,064 B | 2,719 | 1.040 / 1.793s | 13.103s |

All 354,029 MoMA / 610,197 Lahman rows and index integrity checks passed. The file growth reductions were respectively 58.6% and 56.7%; reuse can still append pages when no permissible ID is available. The measured mutation speed is workload-dependent; Lahman initial candidate was slower and enabling incurs an up-front full verification/census cost. These are initial allocator measurements; the subsequent cache invalidation candidate is measured separately. The source databases and previous copies remained unchanged.

မြန်မာ။ ရှိပြီးသား write များပါတဲ့ DB မိတ္တူတူတူကို append-only နှင့် opt-in reuse နှစ်မျိုးဖြင့် 300 writes ထပ်စမ်းသည်။ MoMA မှာ 13.59MB→5.62MB၊ Lahman မှာ 19.82MB→8.58MB သာ ဖိုင်တိုးပြီး row/index/rollback အားလုံး exact ဖြစ်သည်။ Reuse ဖွင့်ချိန် full integrity/census စစ်ဆေးမှု အချိန် သီးခြားလိုသည်။ Lahman write time က initial candidate မှာ နှေးသေး၍ read-cache နှင့် allocation path ကို ထပ်စစ်နေသည်။ ဤသည် သီးသန့် exclusive relational အတွက် opt-in ဖြစ်ပြီး shared/JOURNAL/PITR တွင် မသုံးရပါ။

Final cache-corrected reuse candidate: 1,000 exact native Rust point requests repeated with reuse enabled on the actual mixed MoMA and Lahman copies, 8MiB cache warm SQL P95 **0.016430ms** and **0.014427ms**, respectively, with **zero** misses in both second passes (3,000 cache hits). At 32MiB the two warm SQL P95 values were 0.038001ms and 0.009738ms, also zero misses. These are in-process timings on a shared VM, not an equivalent SQLite API comparison. The cache is no longer cleared on every read transaction; the exact overwritten frame is invalidated on physical reuse. Final affected regression gate 66 passed, three intentional crash-child helpers ignored, plus exact first-phase group/census regression and recovery tests. 

မြန်မာ။ Reuse ဖွင့်ထားပြီး public MoMA/Lahman မိတ္တူများတွင် 1,000 point queries တူညီသော ID အလိုက် ပြန်ဖတ်စမ်းရာ 8MiB cache နဲ့ warm P95 0.0164ms နှင့် 0.0144ms၊ နှစ်ခုလုံး cache miss 0 ဖြစ်သည်။ Read တစ်ကြိမ်စီ cache အကုန်မဖျက်တော့ဘဲ တကယ်ပြန်ရေးမည့် physical page entry ကိုသာ invalidate လုပ်သည်။ 

Final cache-corrected allocator retest from the same two already-mutated copies (same 300-operation durable transaction, full exact native integrity, changed-index results matched, rollback and original SHA unchanged):

| Dataset | Append-only mutation | Reuse mutation | SQLite mutation (reuse trial) | Append-only growth | Reuse growth | Enable time |
|---|---:|---:|---:|---:|---:|---:|
| MoMA | 0.330746s | 0.495250s | 0.025522s | 13,586,760 B | 5,620,824 B | 3.679747s |
| Lahman | 0.756964s | 0.569895s | 0.100641s | 19,823,848 B | 8,578,064 B | 9.967237s |

Reuse counts remained 1,926 and 2,719, without incremental relational promotion. The file-growth improvement is reproduced exactly; write latency is mixed (Lahman faster than native append-only observed; MoMA slower); neither is generally faster than SQLite's unencrypted configuration. The initial enable cost is separate and substantial. Native and SQLite timings were sequential on a shared VM, and SQLite's WAL file size is measured after checkpoint. Source checks passed, no customer data touched. Evidence: qa_reports/real-world-{moma,lahman}-final-{append,reuse}-reuse.json.

မြန်မာ။ Final cache ပြင်ထားသော engine ဖြင့် တူညီသော DB မိတ္တူနှစ်ခုကို 300 writes ထပ်စမ်းရာ growth လျော့မှု နှစ်ခုလုံး တိကျစွာပြန်ရသည်။ MoMA native append 0.331s၊ reuse 0.495s ဖြစ်၍ write latency ပိုနှေးနေသော်လည်း file growth 13.59→5.62MB လျော့သည်။ Lahman native append 0.757s၊ reuse 0.570s ဖြစ်ပြီး growth 19.82→8.58MB လျော့သည်။ SQLite နှင့် encryption မတူသလို initial enable cost 3.68/9.97s ကို သီးခြားတိုင်းထားသည်။ Source မပြောင်း၊ အားလုံး exact ဖြစ်သည်။

### Contiguous indexed UPDATE runs (real public databases)

Compare 1,000 same-ID point updates in one durable transaction against identical untouched source copies. The native per-row method and grouped native method use the same encryption and indexes; SQL grouped mode performs the same point changes. All updated rows were checked exactly after reopen and the full table/index integrity check passed; the source hashes were unchanged. SQLite results use the same logical updates, plain database, WAL and synchronous FULL, checked after checkpoint; this is not encryption-equivalent.

| Dataset | Native per-row | Native grouped | SQL grouped | SQLite plain | Native growth per-row → grouped |
|---|---:|---:|---:|---:|---:|
| MoMA links | 4.323752s | 1.355214s | 1.649071s | 0.079266s | 46,054,360 → 41,922,496 B |
| Lahman batting | 1.896149s | 1.429898s | 1.038427s | 0.184729s | 52,944,936 → 44,681,208 B |
| NYC Taxi trips | 1.785702s | 1.786729s | 0.853522s | 0.176637s | 49,048,824 → 44,916,960 B |

The timings are single sequential runs in a shared VM; do not infer a deterministic cross-machine speedup or convert these to an overall ranking. Catalog coalescing removes repeated catalog writes, not all per-row index/tree writes. SQLite remains substantially faster/smaller in these mutation runs.

The same mixed 300-write durable workload (100 updates, 100 deletes, 100 inserts), starting from the previous mixed copies, had the following results. Exact changed index matches, full native integrity, rollback and original source hashes passed.

| Dataset | Append time | Reuse time | SQLite time (reuse trial) | Append growth | Reuse growth | Reuse enable |
|---|---:|---:|---:|---:|---:|---:|
| moma | 1.400587s | 0.639033s | 0.130141s | 13,177,296 B | 5,211,360 B | 6.143786s |
| lahman | 0.521008s | 1.106692s | 0.082280s | 19,004,920 B | 7,759,136 B | 10.264660s |

Compared to the preceding allocator phase, exact file growth declined further for both datasets. Mixed-write elapsed time fluctuated and was not consistently improved, including the reuse mode. Per-index COW and repeated insert/delete catalog writes remain bottlenecks. Evidence: qa_reports/real-world-{moma,lahman,nyc}-indexed-update-{native,sqlite}.log and corresponding indexed-batch reports. Runner: examples/indexed_update_run_bench.rs and benchmarks/real_world/indexed_update_sqlite.py.

မြန်မာ။ MoMA၊ Lahman နှင့် NYC Taxi (3,475,226 rows) မူရင်း public DB ကို လူအများသုံးနိုင်မည့် တူညီသော engine ဖြင့် 1,000 UPDATE စီ စမ်းသည်။ Native တစ်ခုချင်းနှင့် native/SQL အစုလိုက်တို့ကြား encryption၊ index မတူခြင်း မရှိပါ။ ပြောင်း row အတိအကျ၊ reopen၊ full integrity၊ မူရင်း SHA စစ်ဆေးမှု အောင်သည်။ SQLite သည် plaintext WAL FULL ဖြစ်၍ encryption တူညီမှုမရှိပါ။ File growth လျော့သော်လည်း SQLite နှင့်ယှဉ်လျှင် နှေးနေသေးသည်။ 300 mixed writes အတွက် reuse ဖွင့်ချိန်ကို သီးခြားပြထားပြီး အချိန်ပိုင်း mixed results ဖြစ်သည်။ ကျန် index တစ်ခုချင်း COW နှင့် insert/delete catalog writes အားနည်းချက်ကို ဖုံးကွယ်မထားပါ။

### Contiguous DELETE + INSERT on public projected tables

Each variant deletes the same 1,000 selected rows in one durable transaction and reinserts the original projected values in a second durable transaction. The old and new native builds use the same encrypted source copy and index set; SQLite is plaintext WAL synchronous FULL. Full selected-table row equality was verified when building the native fixture. Every mutation run checked all changed rows, complete reopened integrity/counts, and original fixture hashes. Projection/index counts differ from earlier whole-schema benchmark results; do not compare their absolute file sizes as if the schema were identical. The initial native fixture was not compacted.

| Dataset (full selected table, projected fields) | Rows | Native old DELETE | Native new DELETE | Native old INSERT | Native new INSERT | SQLite DELETE + INSERT | File growth old → new |
|---|---:|---:|---:|---:|---:|---:|---:|
| moma | 176,922 | 1.956135s | 1.204965s | 3.182696s | 2.391842s | 0.607751s | 85,271,912 → 77,008,184 B |
| lahman | 112,184 | 1.412777s | 0.775773s | 1.994165s | 1.054882s | 0.177104s | 90,355,056 → 82,091,328 B |
| nyc | 3,475,226 | 1.867822s | 1.612258s | 1.286942s | 2.166983s | 0.488450s | 133,601,072 → 125,337,344 B |

Old/new combined elapsed: MoMA 5.138831→3.596808s, Lahman 3.406942→1.830655s, NYC 3.154764→3.779241s (regression). File growth improved by 8,263,728 bytes for all three measured 2,000-mutation workloads, but remains vastly larger than SQLite. NYC insert time regressed in this single sequential VM run; do not claim a universal throughput increase or disregard the regression. Separate build SHA-256, local gate, projected fixture logs and old/new/SQLite measurements are preserved in qa_reports/real-world-{insert-delete-*,moma-projected-dml-*,lahman-projected-dml-*,nyc-projected-dml-*}. Benchmark runner: benchmarks/real_world/dml_public_projection.py. No user/customer data involved.

မြန်မာ။ အများပြည်သူသုံး MoMA links 176,922 rows၊ Lahman batting 112,184 rows၊ NYC trips 3,475,226 rows ၏ သတ်မှတ် column များကို တူညီသော index များဖြင့် စမ်းသည်။ ID တူတူ 1,000 ဖျက်/1,000 ပြန်ထည့်ရာတွင် commit နှစ်ကြိမ်၊ row တန်ဖိုး exact၊ reopen integrity နှင့် source hash အားလုံး အောင်သည်။ MoMA နှင့် Lahman ပေါင်းစပ်အချိန်တက်သော်လည်း NYC INSERT ပိုနှေးခဲ့သည်။ File growth သုံးခုလုံးလျော့သော်လည်း SQLite ထက် များစွာကြီးနေသေး၍ COW index page write amplification ဆက်ပြင်ရမည်။ Native encryption ပါပြီး SQLite plaintext ဖြစ်၍ security တူညီသည်ဟု မဆိုပါ။ အရင် whole-schema benchmark နှင့် အကြွင်းမဲ့ file size တိုက်ရိုက်မနှိုင်းရပါ။

### Performance acceptance gate (next write-amplification iteration)

Keep the same three public projected source copies and deterministic 1,000-ID DELETE/INSERT workload, and retain the above results as the measured baseline rather than declaring this checkpoint a universal win. First target: at least 50% reduction in transaction file growth relative to the new baseline for all three datasets, no combined write-time regression under repeated comparable runs, exact values and integrity, and crash/rollback/security guarantees intact. Compare UPDATE, point lookup and indexed/unindexed GROUP BY as regression controls, peak RAM, and SQLite equivalent indexed FULL durability (explicitly note encryption mismatch). This is an engineering acceptance target, not achieved data.

မြန်မာ။ နောက်ဆုံး COW write-growth target ကို data သုံးမျိုးလုံးအတွက် လက်ရှိ baseline ထက် အနည်းဆုံး 50% လျှော့ရန်၊ စမ်းသပ်မှုထပ်မံလုပ်ရာတွင် write time မပိုဆိုးရန်၊ exact row/integrity/crash recovery နှင့် security မပျက်ရန် သတ်မှတ်သည်။ UPDATE၊ lookup၊ GROUP BY၊ RAM ကိုပါ ပြန်စစ်ရမည်။ Target သတ်မှတ်ချက်ဖြစ်ပြီး အောင်ပြီးသားရလဒ် မဟုတ်ပါ။

### Transaction-private COW recycling and bounded read cache

This is the fixed write-amplification acceptance workload defined above. Each data source was held byte-identical; all projected rows and indexes were verified, 1,000 rows deleted and restored in two separate durable transactions, every changed row and full reopened integrity checked. Baseline is ed4dceee (same native encrypted file and indexes). The measured candidate recycles only replaced transaction-private frames within one contiguous indexed DML run, and shares the existing bounded read CLOCK cache for private frames. Three repetitions per dataset, alternating baseline/candidate order; all observed growth values were deterministic. Wall and process CPU times are medians, peak Linux process RSS includes Python SDK and fixture verification. Raw per-run logs preserve spread including shared-VM outliers.

| Public projection | DELETE+INSERT growth baseline → candidate | Median wall | Median process CPU | Median process RSS MiB |
|---|---:|---:|---:|---:|
| moma | 77,008,184 → 20,651,048 B (-73.2%) | 1.681685s → 1.229321s | 1.493966s → 1.177401s | 92.52 → 92.88 |
| lahman | 82,091,328 → 19,319,256 B (-76.5%) | 1.625643s → 1.094061s | 1.540924s → 1.056537s | 92.43 → 92.87 |
| nyc | 125,337,344 → 35,966,656 B (-71.3%) | 3.162209s → 2.141478s | 2.709196s → 2.035294s | 123.98 → 124.28 |

The 50% growth-reduction target and no median combined write-time regression passed for all three measured projected workloads. Not a universal speed claim: SQLite remains ahead on this durable write workload and physical growth is still substantial. Earlier all-role recycling without the private read cache passed growth but NYC median regressed; a plain-only recycler was rejected after MoMA growth reduction was only 46.1%. The final variant preserves file-growth improvement while reducing CPU/time. No committed or previous-generation page can enter the run-local pool.

Additional 1,000 UPDATE regression controls, same projected source, three repetitions per baseline/candidate pair:

| Dataset | UPDATE growth baseline → candidate | Median time | Median CPU |
|---|---:|---:|---:|
| moma | 41,959,720 → 8,875,856 B (-78.8%) | 0.783735s → 0.740924s | 0.733201s → 0.713257s |
| lahman | 44,329,648 → 8,528,432 B (-80.8%) | 1.342736s → 0.773357s | 1.319586s → 0.691469s |
| nyc | 40,718,920 → 9,314,272 B (-77.1%) | 1.682939s → 0.676382s | 1.576279s → 0.624197s |

All changed rows, indexed and bounded groups and reopened integrity passed. High-cardinality full unindexed MoMA artwork grouping exceeds the existing bounded aggregation memory budget in both native baseline and candidate; SQLite succeeds. This is a genuine missing disk-spill capability, not a successful full grouping result. Bounded id<=1000 grouping produced exact results. Other full unindexed groups were exact. Sequential VM point/group latency varied; same-process alternating read controls provide a separate measure.

မြန်မာ။ Transaction တစ်ခုအတွင်းသာ ဖန်တီးပြီး မလိုတော့သော COW page ကို ပြန်သုံးခြင်းနှင့် လက်ရှိကန့်သတ်ထားသော cache ကို private page အတွက်ပါ အသုံးပြုခြင်းဖြင့် သတ်မှတ်ထားသော 50% write-growth target ကို MoMA၊ Lahman၊ NYC သုံးခုလုံး ကျော်သည်။ တစ်ခုလျှင် 3 ကြိမ် alternating ပြန်တိုင်းပြီး median write wall time နှင့် CPU time လည်း သုံးခုလုံး သက်သာသည်။ UPDATE 1,000 စီတွင်လည်း growth 77–81% ဝန်းကျင်လျော့သည်။ RSS သိသိသာသာမတိုးပါ။ သို့သော် SQLite ထက် physical growth များပြီး MoMA full unindexed high-cardinality aggregation သည် baseline/candidate နှစ်ခုလုံး memory budget ကျော်နေသည်။ အောင်ပြီဟု မဖော်ပြပါ။ Indexed နှင့် bounded group စစ်ဆေးမှု exact ဖြစ်သည်။ အစောပိုင်း candidate တစ်ခု NYC median နှေးခဲ့သဖြင့် ပယ်ပြီး plain-only candidate မှာ 50% target မမီတာကြောင့် မသုံးပါ။

Paired read controls loaded both native libraries in one process on equal source copies and alternated query order, 5,000 exact warmed full-row point lookups per engine. Group timings are three alternating runs on exact post-update source copies.

| Dataset | Paired point wall P95 baseline → candidate | Indexed group baseline → candidate | Full unindexed group baseline → candidate |
|---|---:|---:|---:|
| moma | 0.063689 → 0.053771 ms | 0.055359s → 0.102607s | budget exceeded in both |
| lahman | 0.088034 → 0.124834 ms | 0.059276s → 0.050520s | 0.051773s → 0.039926s |
| nyc | 0.330948 → 0.250718 ms | 0.000092s → 0.000208s | 3.427960s → 3.011144s |

Point and grouping results were exact wherever supported, but measured read timing remained mixed (Lahman point, MoMA indexed group and several small bounded groups slower). This prevents a universal no-regression claim. Source input files were byte-identical and no live/customer data was used.

Wide synthetic row controls use deterministic pseudorandom printable payloads and three indexes, the same old/new encrypted data, two durable transactions and exact restore/reopen integrity. 100 selected IDs for 4 KiB payloads, 12 selected IDs for 64 KiB payloads (bounded SQL script size). These are additional workload coverage, not a comparison to a production database or the public projections.

| Payload width | Rows | DELETE + INSERT time baseline → candidate | Growth baseline → candidate |
|---|---:|---:|---:|
| 4,096 B | 20,000 | 0.295069s → 0.191112s | 8,280,272 → 3,350,160 B (-59.5%) |
| 65,536 B | 2,000 | 1.045151s → 0.523670s | 1,646,128 → 1,220,120 B (-25.9%) |

The extra wide workloads both improved elapsed time, and the 4KiB case exceeded the 50% file-growth reduction target. The 64KiB case only achieved 25.9% growth reduction: transaction-private page recycling currently covers tree pages, not general obsolete large-value overflow chains. This is a remaining focused write-space limitation. The fixed public-table DML target was achieved, but the expanded wide-row target and all-read timing gate are not yet met.

မြန်မာ။ Native library နှစ်ခုကို process တစ်ခုထဲတွင် အလှည့်ကျဖတ်၍ point lookup 5,000 စီနှင့် GROUP BY ကို exact စစ်သည်။ အချို့ပိုမြန်သော်လည်း Lahman lookup၊ MoMA indexed grouping နှင့် သေးငယ်သော bounded group အချို့ ပိုနှေးသည်။ ထို့ကြောင့် workload အားလုံးတွင် no-regression ဆိုသည့် အာမခံချက် မရှိသေးပါ။ 4KB payload 20,000 rows နှင့် 64KB payload 2,000 rows အတွက် သီးခြား indexed synthetic data ကိုပါ စမ်းရာ 4KB file-growth 59.5% လျော့၊ 64KB 25.9% သာ လျော့သည်။ နှစ်ခုစလုံး time ပိုမြန်ပြီး exact recovery/integrity အောင်သည်။ 64KB payload အတွက် tree page မဟုတ်သည့် အသုံးမဝင်တော့သော overflow chain များ ပြန်အသုံးချရန် လိုသည်။ Public DML target အောင်သော်လည်း wide-row နှင့် read gate အပြည့်အစုံ မအောင်သေးပါ။

Evidence: qa_reports/real-world-private-cache-dml-matrix.json, real-world-private-cache-control-matrix.json, real-world-private-cache-paired-read.json, real-world-private-cache-wide.json, real-world-private-cache-variant-comparison.json, binary SHA and actual regression logs. Scripts: benchmarks/real_world/dml_public_projection.py, dml_public_controls.py, paired_read_controls.py, wide_dml_controls.py.


### Adaptive encrypted GROUP BY COUNT(*) (public projected tables)

The same complete projected input tables and exact SQLite results were used: MoMA 176,922 links, Lahman 112,184 batting rows, NYC 3,475,226 trips. The unindexed MoMA artwork_id count had 159,823 distinct groups and exceeded the prior group memory budget on all three trials; the new native path returned all 159,823 exact ordered counts. Final candidate cold-open three-pair median was 1.7263 s; plaintext SQLite reference 0.2298 s. Native encrypted storage and plaintext SQLite are not security-equivalent. Source hashes and native database bytes were unchanged after queries.

Other cold-open controls were mixed, including fluctuating Lahman stint results. A 15-pair randomized warm-handle control (same source and all outcomes checked against SQLite) measured MoMA artist_id 0.05747→0.05510 s, Lahman teamid 0.06350→0.05759 s, Lahman stint 0.04034→0.04742 s, NYC payment_type 0.0000332→0.0000340 s, and NYC fare_amount 1.60229→1.51918 s. A separate isolated nine-pair, ten-query-per-batch Lahman stint test (90 exact queries for each native build) yielded median 0.51297→0.47601 s, CPU paired ratio 0.939; therefore the earlier small-query timing regression was not stable across controls. This is workload-specific, not a universal speed claim. Reproduce with benchmarks/real_world/group_count_spill_controls.py and the documented flags; raw observed measurements are retained in qa_reports/group-count-spill-public.json.

မြန်မာ။ MoMA artwork_id အုပ်စု 159,823 ခုသည် အရင် version တွင် သုံးကြိမ်လုံး memory budget ကြောင့် မရခဲ့သော်လည်း ယခု candidate တွင် အုပ်စုအားလုံး SQLite နှင့် တိကျစွာ တူညီသည်။ Native encrypted 1.7263s နှင့် plaintext SQLite 0.2298s ဖြစ်၍ လုံခြုံရေးတန်းတူ benchmark မဟုတ်ပါ။ Low-cardinality query များတွင် warm/cold timing ကွာခြားမှု ရှိပြီး Lahman stint အတွက် တစ်ကြိမ်ချင်း control တချို့နှေးသော်လည်း query 90 စီ စမ်းသော batch control တွင် 0.513s မှ 0.476s သို့ တိုးတက်သည်။ Source bytes မပြောင်းလဲပါ။ Database အားလုံးထက် မြန်သည်ဟု မဆိုပါ။

### Local SDK primary-key lookup: exact warm randomized controls

Real public full-selected-table projections MoMA 176,922 rows, Lahman 112,184, NYC 3,475,226. The baseline native SQL and new additive C ABI/Python point function were tested with the same 5,000 deterministic IDs, two identical bounded cache budgets (8 and 32 MiB), three randomized same-process pairs and exact SQLite reference rows. All source/copy bytes were unchanged. The direct API avoids SQL parse/binding and extra result events; it is not a claim that arbitrary SQL became faster. Median of three P95 wall observations in ms:

| Dataset / cache | Existing prepared | New direct |
|---|---:|---:|
| MoMA 8 MiB | 0.065322 | 0.026219 |
| MoMA 32 MiB | 0.038532 | 0.022613 |
| Lahman 8 MiB | 0.081161 | 0.036899 |
| Lahman 32 MiB | 0.075812 | 0.042259 |
| NYC 8 MiB | 0.161732 | 0.109294 |
| NYC 32 MiB | 0.096741 | 0.065243 |

Existing prepared SQL timing varied between runs; P50 on the new library remained close to the prior library across these controls. Raw measurements, including candidate prepared results, are retained in qa_reports/sdk-point-public.json. Existing Rust and resource-profiling controls show an 8 MiB NYC warm sample had 4,793/15,000 page cache misses vs zero at 32 MiB, with Rust direct P95 0.019827→0.003617 ms. MoMA and Lahman had zero misses at both budgets. Existing cache profiles are opt-in, not larger defaults or hard total RSS ceilings. Instrumented miss phase diagnostics showed authenticated encryption and I/O dominate, allocation minor; no changes to encryption or storage format were made. These are workload-specific observed results, not equivalent-security SQLite timing or a fastest-engine guarantee.

မြန်မာ။ Public projected dataset သုံးမျိုးတွင် ID 5,000 စီ တိတိကျကျ SQL ရလဒ်တူညီအောင် စစ်ပြီး cache 8/32 MiB ဖြင့် စမ်းသည်။ လက်ရှိ SQL prepared နှင့် အသစ် direct row API ကို သုံးကြိမ်စီ ညှိ၍စမ်းသပ်ရာ အထက်ပါ P95 အတိုင်း ရသည်။ Arbitrary SQL အားလုံး မြန်သွားသည်ဟု မဆိုပါ။ NYC တွင် cache 32 MiB သတ်မှတ်ပါက ဤ warm repeated sample အတွက် page miss လျော့သည်။ MoMA နှင့် Lahman အတွက် 8 MiB လုံလောက်သည်။ Default RAM budget နှင့် encryption စနစ် မပြောင်းထားပါ။


### Native JSON path scoped comparison

Reproducible synthetic fixture: `ATOMDB_NATIVE_LIBRARY=... python benchmarks/real_world/json_path_comparison.py --work-dir NEW_DIRECTORY --rows 100000 --repeat 9`. Actual encrypted native ATOM DB vs plaintext SQLite JSON1 on the same cloud host, 100k records and exact same logical results. Warm/mixed alternating paired reads, concurrent TLS compilation; speed varies and security settings differ. P50 ms: full JSON path scan 204.55 vs 120.22; indexed ordinary-column residual 8.29 vs 9.68; primary JSON projection 0.043 vs 0.014. P95 ms: 448.91 vs 335.93, 31.82 vs 20.03, 0.171 vs 0.101. Native encrypted 13,867,968 bytes vs SQLite 9,015,296 bytes. All count and projection results exact. Native path-specific indexes are not yet implemented; a path-only filter scans documents. Report and hardware: qa_reports/json-path-comparison.json. Do not infer a universal ranking.

မြန်မာ။ JSON path scan၊ ordinary index နဲ့ JSON filter တွဲသုံးခြင်း၊ primary key ဖြင့် JSON value ထုတ်ခြင်းကို 100,000 records အစစ် fixture ဖြင့် တိုက်စစ်သည်။ Result တူသော်လည်း native encrypted DB နှင့် SQLite plaintext security setting မတူပါ။ Native path index မရှိသေး၍ path-only query သည် full scan ဖြစ်သည်။ P50/P95 တိုင်းတာချက်များကို report တွင် ထည့်ထားပြီး CPU concurrent build ကြောင့် အမြန်နှုန်း ပြောင်းနိုင်သည်။

## Authenticated JSONL snapshot resume — 2026-12-29

Native encrypted relational import using the public Linux x64 ATOM DB 0.4.0
SDK wheel, not an existing underlying DB engine. One million ordered
variable-length UTF-8 records, native atomic batches up to 512 rows,
separate authenticated checkpoint, deliberate child process exit 77 after
976 committed native batches (499,712 rows) before syncing the last external
anchor; new process reopened and resumed without replaying committed rows.
All 1,000,000 typed rows and native integrity checked before no-clobber
publication. No physical power cut, remote-source snapshot or general SQL
concurrency benchmark.

| Storage | Before restart | Resume, verify, publish | Total | File | Exact |
|--|--:|--:|--:|--:|--:|
| tmpfs | 12.029 s | 29.121 s | 41.151 s | 173,960,120 B | 1M |
| virtual ext4 /dev/vdb | 21.246 s | 37.205 s | 58.452 s | 173,960,120 B | 1M |

Ext4 parent process peak RSS 80,308 KiB; child 81,176 KiB. OS page cache
and total machine memory are excluded from RSS. Input file 68,668,887 B.
Exact output SHA-256 chain identical across runs. Shared VM; no cold-cache
control; 1B workload requires much more disk than available. The command
checks conservative free space and refuses insufficient capacity.

```sh
ATOMDB_NATIVE_LIBRARY="$PWD/target/release/libatomdb.so" python tools/migration/benchmark_resumable_jsonl.py --records 1000000 --scratch /owned/scratch
```

Raw receipts: [ext4](benchmarks/resumable-jsonl-1m-ext4.json) and
[tmpfs](benchmarks/resumable-jsonl-1m-tmpfs.json). Native wheel SHA in reports.
No performance claim for unexecuted 1B resume. 

မြန်မာ။ Record တစ်သန်းကို encrypted ATOM DB ထဲ ထည့်စဉ် record 499,712
ခု native commit ပြီးနောက် process ကို အမှန်တကယ်ဖြတ်ခဲ့သည်။ Disk ပေါ်မှ
authenticated checkpoint ပြန်ဖွင့်ပြီး ကျန် record များ ဆက်သွင်း၍
တစ်သန်းလုံး exact စစ်ပြီး final database ထုတ်ခဲ့သည်။ ext4 တွင် စုစုပေါင်း
58.452 စက္ကန့်၊ ဖိုင် 173.96 MB ဖြစ်သည်။ RAM disk နှင့် လက်တွေ့ virtual disk
တိုင်းတာမှုတို့ကို သီးခြားပြထားသည်။ 1B general import ကို မစမ်းရသေးပါ။

### Resumable 10M variable-length snapshot on virtual ext4

The source-built native 0.4.0 engine (pre-typed-batch path) completed actual
10,000,000-record encrypted JSONL migration after deliberate abrupt child
exit 77 following 9,765 committed 512-row batches (4,999,680 rows). The
new process resumed at the authenticated byte boundary, verified every typed
value and native integrity, then published. Source 706,688,850 bytes;
encrypted DB 1,817,494,848 bytes; initial 192.234792 s, resume + exact
verification + publication 359.001821 s, total 551.236613 s;
peak parent RSS 80,536 KiB, child 81,428 KiB. Concurrent Rust compilation
and tests on shared VM; no controlled comparison or physical power event.
[Raw JSON receipt](benchmarks/resumable-jsonl-10m-ext4.json).
The 1B command is available, but the conservative fixture preflight
requires over 300 GB of free scratch storage. The cloud has a 20 GB virtual
disk and this larger run has not been executed. Do not extrapolate a speed
ranking, high-entropy storage or mutable/concurrent SQL guarantees from this
ordered snapshot.

မြန်မာ။ Variable-length မြန်မာစာပါ record သန်း 10 ကို native encrypted
relational database ထဲ အမှန်တကယ်ထည့်ပြီး process ဖြတ်ခြင်းမှ ပြန်ဆက်နိုင်ခဲ့သည်။
4,999,680 records မှာ abrupt exit လုပ်ခဲ့ပြီး 10,000,000 rows အားလုံး
exact verification အောင်သည်။ 551.24 စက္ကန့်၊ ဖိုင် 1.817 GB၊ process
RAM 80 MiB ဝန်းကျင်။ Shared host တွင် အခြား build/test ပြေးနေခြင်းကို
ထည့်တွက်ရမည်။ 1B အတွက် disk မလုံလောက်သေးပါ။

## Variable-width high-entropy mutable relational SQL and concurrent snapshots

Actual native encrypted 1,000,000-row workload on Linux x86_64 virtual ext4.
Deterministic SplitMix64 pseudorandom bytes (48–511 byte variable BLOBs),
Myanmar labels and 1,024 indexed integer groups. This does not use
compressible zero-tail fixtures. Durable sorted initial load then secondary
index, exact closed/reopened scan and native integrity; 100 typed atomic SQL
transactions each performing 100 disjoint UPDATE/DELETE/INSERT triplets.
Two threads concurrently performed 10,000 deterministic old-generation
snapshot lookups each while the writer ran, each checked every value against
the original generation. Final database reopened, every surviving or inserted
row checked exactly, native table/index integrity verified. Physical writer
and readers share the native serialized owner lock; this is not an assertion
of parallel physical writes or a distributed SQL MVCC workload.

| Metric | Actual |
|--|--:|
| Rows initial/final exact | 1,000,000 |
| SQL mutations | 30,000 |
| Old-snapshot lookups exact | 20,000 |
| Initial load | 2.426300 s |
| Secondary-index build | 13.679696 s |
| Initial exact scan/integrity | 5.072236 s |
| Writer elapsed | 21.171362 s |
| Concurrent wall | 21.498285 s |
| Final verify/integrity | 5.212508 s |
| Entire process | 48.827477 s |
| Peak process RSS | 80,572 KiB |
| Batch commit P50/P95/P99 | 206.267 / 250.669 / 291.864 ms |
| Snapshot reader 0 P50/P95/P99 | 38.317 / 75.114 / 2237.350 us |
| Snapshot reader 1 P50/P95/P99 | 37.086 / 75.705 / 3804.778 us |
| Before/after physical bytes | 398,954,384 / 1,706,869,256 |

The large COW growth and high tail latency are **real limitations** of this
shared snapshot workload **before** the opt-in shared reuse change below. Do not extrapolate a speed ranking or claim automatic shared reclamation from these numbers. 8 MiB read and 8 MiB
dirty budgets; RSS excludes OS page cache. No independent cold-cache control.

```sh
cargo build --release --locked --example variable_sql_concurrency_bench
target/release/examples/variable_sql_concurrency_bench 1000000 /owned/scratch 10000
# 1B requires >=1 KiB/record + reserve (~1 TB); insufficient here, unexecuted.
```

[Actual log](benchmarks/variable-sql-concurrency-1m-linux.log).

### Same variable-width workload: protected shared snapshot reuse vs SQLite
Same fixture and verified 1,000,000 final rows, 30,000 SQL changes in 100
atomic commits, 20,000 exact old-snapshot reads. SQLite 3.50.4 official
amalgamation, WAL/FULL synchronous (durability enabled) with 8 MiB cache
per connection. ATOM has a shared serialized owner, 8 MiB read/dirty
budgets each; SQLite separate reader connections. Pre/post includes SQLite
main + WAL + SHM; after checkpoint shown separately. Single measured runs,
Linux x86_64 virtual ext4, no controlled cold cache; plaintext comparisons
are separate from encrypted ones.

| Configuration | Before (bytes) | While/following workload (bytes) | Writer s | Total s |
|--|--:|--:|--:|--:|
| SQLite plaintext | 349,552,640 | 581,814,896 (pinned); 362,291,200 (checkpoint) | 0.918 | 8.195 |
| ATOM plaintext append | 395,091,968 | 1,690,357,760 | 9.536 | 28.880 |
| ATOM plaintext initial shared reuse | 395,091,968 | 758,878,208 | 16.355 | 37.867 |
| ATOM encrypted append | 398,954,384 | 1,706,869,256 | 21.171 | 48.827 |
| ATOM encrypted initial shared reuse | 398,954,384 | 766,293,224 | 55.996 | 90.535 |
| ATOM encrypted cached pin union, threshold 2,048 | 398,954,384 | 766,293,224 | 46.791 | 82.787 |
| ATOM encrypted cached pin union, threshold 16,384 | 398,954,384 | 868,315,936 | 34.321 | 68.635 |

2,048 growth threshold: 227,412 reuse allocations, 12 census refreshes,
79,852 KiB peak RSS. 16,384: 202,745 allocations, seven refreshes, 78,104 KiB
peak RSS. The latter trades disk growth for lower census overhead; neither
matches SQLite writer latency. Reuse reduces encrypted final file size by
55.1% at threshold 2,048 versus append-only, **not** a universal file-size
or latency guarantee. No production-default policy change.

Reproduce with `cargo build --release --locked --example variable_sql_concurrency_bench`
and the arguments documented by the example. Compile the SQLite comparator
`tools/benchmarks/sqlite_variable_sql_concurrency.c` against the official SQLite
3.50.4 amalgamation; do not disable FULL durability. See individual actual
logs under `benchmarks/`.

မြန်မာ။ Shared snapshot ကို pin လုပ်ထားသည့်အချိန် COW page အဟောင်းများ
မပျက်စေဘဲ နောက်လွတ်နေသော page များကို ပြန်သုံးသည်။ 1.707 GB မှ
766 MB သို့ လျော့သော်လည်း census အကြိမ်များကြောင့် write ပိုနှေးသည်။
Threshold 16,384 တွင် 868 MB၊ 34.32 စက္ကန့် ဖြစ်သည်။ SQLite နှင့်
တူညီသော plaintext workload တွင် latency အားနည်းချက် အမှန်ရှိသေးသည်။

### General mixed indexed DML and compact pair sorting
On the same 1M deterministic high-entropy fixture, fixed the workload
harness to retain the original immutable snapshot until **both** readers and
the writer complete, regardless of their scheduling. New implementation
groups adjacent same-table point DML in one private catalog run, batches
checked numeric nonunique membership and primary/outer posting tree staging,
and backs off ineffective shared reclamation censuses. Compact pair sorting
uses bounded 16-byte pairs (4 KiB–16 MiB configurable via existing buffers);
larger sets still spill with authenticated encryption. All rows/indexes and
20,000 old-snapshot lookups were exact; SQLite is plaintext and synchronous
FULL/WAL. These are single measured runs, not broad speed rankings.

| Configuration | Initial bytes | After bytes | Index build s | Writer s | Batch P95 ms |
|--|--:|--:|--:|--:|--:|
| Native old plaintext append | 395,091,968 | 1,690,357,760 | 12.554 | 9.536 | 111.671 |
| Native staged plaintext append | 395,091,968 | 755,380,224 | 0.545 | 2.821 | 35.704 |
| Native old encrypted append | 398,954,384 | 1,706,869,256 | 13.680 | 21.171 | 250.669 |
| Native staged encrypted append | 398,954,384 | 762,761,080 | 1.388 | 5.631 | 70.737 |
| SQLite plaintext snapshot pinned | 349,552,640 | 581,814,896 | 0.681 | 1.051 | 21.440 |
| SQLite plaintext after checkpoint | 349,552,640 | 362,291,200 | — | — | — |

Native plaintext index construction is faster in this specific test (~20%),
and a prior staggered candidate run measured 0.430 s. Native writer and
physical size are still worse than SQLite for this particular workload;
do not compare encrypted native latency as if SQLite provided equivalent
encryption. No disabled durability. The SQLite main+WAL+SHM and ATOM native
physical file measurements are separately identified. Same input rows, 100
durable transactions, 30,000 row changes, old pinned snapshot.
Fixed 100k CI gate retains exact old snapshots, 3,000 mutations, and checks
both append/reuse absolute 80 MB ceilings with timings recorded. New
PostgreSQL comparator uses the same deterministic byte fixture on a
disposable loopback server with synchronous_commit/fsync enabled; do not
equate relation+index size with whole-cluster WAL or client TCP timings.

မြန်မာ။ Index build တွင် အခု workload အတွက် SQLite ထက် မြန်သော်လည်း
write နှင့် file size တွင် SQLite ကို မမီသေးပါ။ Mixed transaction တစ်ခုတွင်
catalog descriptor အကြိမ်ကြိမ် မရေးဘဲ index နှင့် row tree ကို bounded
private stage အဖြစ် စုရေးခြင်းဖြင့် encrypted write 21.17s မှ 5.63s သို့
လျော့သည်။ 100k file-size regression ကို CI ဖြင့် တားထားသည်။ လုံခြုံရေး
မလျော့ဘဲ ဆက်တိုက်တိုင်းတာရမည်။

The final adaptive encrypted **shared reuse** run recorded 606,734,616 bytes
after 1M/30k changes, 37,724 reused allocations and five censuses;
15.883 s writer time (including census overhead) and 5.520 s enable time.
Encrypted append remains the better writer-latency policy for this run.
The physical footprint is close to the plaintext SQLite pinned footprint,
but not smaller and not an equivalent encryption/security comparison.

### Matched 1M native vs PostgreSQL 17.12 (actual GitHub CI)
[Run 52535808475](https://github.com/mratom1/ATOM-DB/actions/runs/52535808475) completed successfully: exact same deterministic high-entropy fixture,
30,000 row mutations in 100 durable batches, 20,000 exact old-snapshot reads
and 1,000,000 final exact rows. Both plaintext, PostgreSQL fsync,
synchronous_commit and full_page_writes enabled. ATOM native local driver;
PostgreSQL loopback TCP with Python psycopg and row generator/verification.
This is end-to-end application time, NOT isolation of engine-only overhead.

| Metric | ATOM DB | PostgreSQL 17.12 |
|--|--:|--:|
| Initial file/relation + indexes bytes | 395,091,968 | 393,371,648 |
| After workload physical bytes | 755,380,224 | 399,515,648 |
| Initial load s | 3.917829 | 22.384159 |
| Index construction s | 0.661941 | 0.582329 |
| Writer s | 4.444459 | 7.670738 |
| Concurrent wall s | 4.601880 | 7.675672 |
| Final exact verification s | 1.700427 | 23.871551 |

PostgreSQL relation bytes include indexes and TOAST, but exclude cluster WAL;
not equivalent to total on-disk server storage. PostgreSQL gets stronger size
result on this comparison. Native application writer/load times are faster
on this host, yet client overhead means no universal server ranking.
မြန်မာ။ PostgreSQL နဲ့လည်း row မလွဲဘဲ တူညီသော workload အောင်သည်။ Native
local write/import အချိန်ပိုမြန်သော်လည်း PostgreSQL TCP/Python client overhead
ပါဝင်သဖြင့် engine တစ်ခုတည်း၏ နှိုင်းယှဉ်မှုဟု မဆိုလိုပါ။ Storage တွင်
PostgreSQL ပိုသေးသေးသာသာရှိသည်။

#### Packed encrypted external pair sort (large-workload path)
The compact pair sorter now uses 16-byte key/id pairs in authenticated
blocks of at most 64 KiB, with leveled eight-way merges. This avoids the
per-pair allocated Value and encryption frame overhead for workloads
larger than the memory budget. Six actual sorter unit tests and 37
integration tests (numeric/unique/text/fulltext/composite/partial/covering
indexes, sort and mixed atomic SQL) passed. 10M matched-workload benchmark
is underway; no numbers are asserted until the actual run completes.

### 10M variable-width mixed workload — actual native versus SQLite
Same deterministic 48–511 byte high-entropy payloads and Myanmar labels,
10M exact rows before and after, 30,000 changes in 100 committed batches,
20,000 exact retained snapshot reads. Sequential runs on the same Linux
x86_64 virtual ext4 host. SQLite 3.50.4 uses WAL/FULL with 8 MiB cache per
connection; native 8 MiB read and 8 MiB dirty budgets. Separate encrypted
native run; no durability disabled.

| Metric | Native plaintext | SQLite plaintext | Native encrypted |
|--|--:|--:|--:|
| Initial load s | 17.790748 | 26.534225 | 28.429552 |
| Index build s | 5.051070 | 9.629480 | 14.144513 |
| Writer s | 2.349956 | 2.169076 | 5.526311 |
| Batch P95 ms | 43.937 | 34.738 | 80.224 |
| Initial physical bytes | 3,912,491,008 | 3,519,361,024 | 3,950,703,024 |
| After workload / pinned bytes | 4,314,447,872 | 3,823,956,368 | 4,356,585,248 |
| Final exact verification s | 22.938545 | 18.606636 | 54.163499 |

SQLite after unpin/checkpoint: 3,536,433,152 bytes including SHM, no WAL.
Native plaintext bulk 1.49× and index 1.91× faster for this fixture;
write latency and file size still lag. Native encrypted 10M also exact.
The larger workload used compact authenticated external pair blocks, not
only the in-memory sorting path. This does not establish 100M–1B variable-width
performance; 13 GB free test disk cannot hold the required larger fixture.
မြန်မာ။ 10M မှာ native plaintext bulk insert/index သည် ပိုမြန်သော်လည်း
mixed update/write နှင့် file size တို့မှာ SQLite အားသာနေသေးသည်။
Encrypted native 10M exact အောင်သည်။ 100M/1B variable-width မစမ်းရသေးပါ။
