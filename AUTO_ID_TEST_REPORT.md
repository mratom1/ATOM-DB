# Durable auto ID development checkpoint: actual measurements

Linux cloud VM AMD EPYC 9V74, Rust 1.90.0, offline release with optional
server, LTO=false/codegen-units=8; encrypted 4 KiB pages on tmpfs. No physical
drive durability or general throughput claim. Synthetic single unsigned
8-byte value, generated primary key; all assigned IDs/values and full
integrity verified. Two modes: native sorted generated bulk in one durable
transaction on an empty nonindexed row tree; SQL automatic ID INSERT in
1,000-row prepared statement transactions. Distinct durability batch
workloads, not a fair SQL-vs-native database comparison.

| Mode | Exact rows | Insert s | Full row + integrity s | DB bytes |
|---|---:|---:|---:|---:|
|Native sorted generated bulk|100,000|.036026|.057723|4,222,816|
|SQL 1,000-row transactions|100,000|1.001872|.069051|9,947,040|
|Native sorted generated bulk|1,000,000|.342438|.482926|41,972,088|
|SQL 1,000-row transactions|1,000,000|11.516691|.773413|99,867,816|

Cumulative process peak RSS 69,148 KiB (100k workload), 74,240 KiB (1M).
Reopened every dataset, deleted largest assigned ID, inserted again and
checked the next ID was exactly 100001 / 1000001 with data integrity intact.

Focused regression: 4 passed, 0 failed. Covers opt-in/ordinary tables,
DEFAULT/omitted primary IDs, explicit high IDs, duplicate/constraint rollback,
indexed writes, rename and column addition, delete and sequence persistence,
u64::MAX exhaustion, native explicit and generated bulk,
FK checks/atomicity, encrypted reopen/compaction/backup/restore/recovery.
Separate semantic watermark corruption test passed: truncated descriptor
rejected, lowered watermark with real valid checksummed data detected both by
integrity check and lookup; auto write fails rather than silently repairing
corrupted sequence. The generated bulk initially rejected an emptied row tree
with an empty physical root; fixed by checking no reachable rows, clearing
the root only in transactional metadata and preserving old snapshots.
All corrected focused tests passed. The first expanded TLS regression fixture expected a single-table serialized ACL and failed when the new test intentionally configured two; corrected the fixture assertion to require both sorted names. Actual TLS generated IDs, atomic rollback and permissions test then passed. Final full Linux rerun: **207 passed, 0 failed, 6 intentional crash helpers ignored**; all 12 relational TLS tests passed.

Exact preceding JSON CLI created legacy JSON table and current CLI retained
`{"x":12345678901234567890.00}`, added auto table, deleted ID2 and generated
ID3. Prior engine rejected new catalog read/write and left the file SHA-256
8d69514cf004abd5236869b9044b4660c1729ab1c060e781e112a5f73ae6b343 unchanged.
New engine verified 2 tables, 3 records. Separate dynamically linked native
C smoke compiled with -Wall -Wextra -Werror and verified generated ID3:
C ABI smoke passed. No user database modified.

Reproduction:
```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --locked --release --features server -- --test-threads=1
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example auto_id_bench -- 1000000
```
