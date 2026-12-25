# Sorted encrypted hash-index build verification (unreleased 0.4.0)

Exact verified parent composite tree 4a888fb9d94024e5ae8208580f18b51784021ad5. Linux x86_64 Rust1.90 locked offline, release LTO=false/codegen units8. Current source retains ATCAT005/006 format; independent Rust engine, existing XChaCha20-Poly1305 sorter. No product version bump.

Actual focused 8/8: 2 new sorted-build tests (5.68s), 3 composite lifecycle (11.40s), 3 text lifecycle (3.12s). New encrypted 30k source exceeds 4MiB pair run, 9k hot identical references span 1024-ID chunks; exact every hot text/composite row, integrity, delete/update/reindex and reopen. Actual failed 25k encrypted UNIQUE index with duplicate tuple: committed generation unchanged, no published index descriptor, every committed row exact after reopen, every byte of previous committed physical image unchanged. A failed build may leave unreachable tail bytes under existing append-only COW semantics; no whole-file equality claim for arbitrary write failure. Existing forced collision, malformed descriptor, secure sort tamper, backup/compaction/recovery and SQL tests also rerun in full.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo run --release --locked --offline --features server --example composite_index_bench -- 100000
cargo run --release --locked --offline --features server --example composite_index_bench -- 1000000
cargo run --release --locked --offline --features server --example text_index_bench -- 100000
```

## Measured same-workload optimization

AMD EPYC 7763 Linux 6.18.64 x86_64 VM, 9 exposed CPUs, ~9.7GiB RAM, tmpfs (not physical disk/durability evidence), 4096-byte encrypted pages, ordinary cache, single samples. Same composite benchmark source/data, sorted insert of synthetic UTF-8 label with 1,024 recurring values plus unsigned group ordinal, unique pair. Full mapping check after reopen, 32 seeded SQL prepared exact lookup vs forced-scan/reference validation. Python parent independently sampled actual encrypted temporary run directory/files every 20ms, owner-only mode assertions and zero leftover run dirs on completion. Reported spill peaks are sampled lower bounds. Exact all mappings and queries passed.

| Records | Baseline build s | Sorted build s | Baseline indexed bytes | Sorted indexed bytes | Pre-index bytes both |
| ---: | ---: | ---: | ---: | ---: | ---: |
|100,000|5.505158|2.701622|13,309,608|15,228,712|8,503,576|
|1,000,000|118.674541|45.506474|2,867,964,400|152,097,224|84,771,416|

1M immediate indexed physical file 94.70% smaller (18.86× lower), build 2.61× faster. At 100k build 2.04× faster but file about 14.4% larger; do not claim universal file-size improvement. Exact 1M lookup P50/P95 176.061/289.744µs vs baseline 230.022/995.239µs; 100k P50/P95 123.391/198.122µs vs baseline 104.606/1580.449µs; variable cache/load, not isolated latency superiority proof. 1M forced scan P50/P95 226,764.122/550,608.023µs, 100k 34,707.611/60,884.385µs. Full check 100k .546887s, 1M41.990602s (baseline .682718/39.527200s), not uniformly faster. Insert .089347/.886263s, total wall4.954098/98.193422s. Actual observed peak temporary runs5/47, bytes4,000,225/46,946,904, zero cleanup remnants. Cumulative child peak RSS83,740/86,836KiB, includes Argon2, index, insertion and verification, not isolated build peak.

Shared exact UTF-8 text index 100k additional benchmark: 100k verified mappings, 64 exact queries, build3.207031s/check.808557s, pre14,347,744→indexed21,072,880→packed17,730,992 B, verified compaction2.603832s. Earlier text baseline build2.722440s/indexed19,120,688 B (different sample; small-scale regression). Sorted text hash P95 476.525µs vs forced scan177,482.992µs, total wall12.854480s, actual 5 runs/4,000,225B sampled temporary peak, zero leftovers. This is not a universal build speedup, no physical-disk comparative or billion-row proof. No new Windows/Android/Apple runtime validation.

## Final full regression

138 passed, 0 failed, six intentional crash-child helpers ignored on exact final source. Final sorted-build tests, all previous forced collision/descriptor fuzz, composite/text/unique/nonunique, encrypted lifecycle, transaction, snapshot, SQL sorting/join/analytics, native FFI and TLS regression tests passed. No source format change.
