# Primary-key range MVCC verification (development)

Native implementation: src/mvcc_points.rs, src/snapshot.rs.
Executable integration: tests/mvcc_ranges.rs.
Reproducible benchmark: examples/mvcc_ranges_bench.rs.

## Actual focused tests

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

## Performance: observed real commits and exact values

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
