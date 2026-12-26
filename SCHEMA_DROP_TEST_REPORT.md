# DROP TABLE identity-safety checkpoint

Linux cloud VM AMD EPYC 9V74, Rust 1.90.0, locked release server, LTO=false/codegen-units=8, encrypted 4096-byte pages, tmpfs, ordinary warm cache. One sample per scale; synthetic numeric posting-indexed discard table and one retained record in different table. Full pre-drop exact engine integrity; post-drop retained row exact plus history/ID verification after compaction. Explicitly no deletion of any user data.

| Dropped rows | Retained rows | Before bytes | After logical drop | Compacted bytes | DROP commit | Compaction |
|---:|---:|---:|---:|---:|---:|---:|
| 100,000 | 1 | 8,524,256 | 8,528,392 | 20,640 | 0.000249s | 0.385422s |
| 1,000,000 | 1 | 71,685,112 | 71,689,248 | 20,640 | 0.000115s | 0.818999s |

Cumulative max child process RSS 73,496 KiB incl creation, index, full verify, drop, compact and check. DROP measures only metadata transaction; reclaim is a distinct safe no-overwrite compaction and remaining data/history retain bytes. No physical media secure erase or durability-latency claim; old snapshots and source remain available until explicitly retired.

Focused schema DROP tests2 + actual TLS7 passed. Multiple parent edges, reject parent even empty child, reserved current/retired name, highest ID monotonic across drop-all, marker-only logical counts, prior snapshot and rollback, encrypted backup/restore/compaction and selected recovery. Live existing ACL principal denied replacement table, remote admin/writer DROP denied, old persisted ACL restart refuses missing table name. Prior exact ADD COLUMN checkpoint tree b9bff5b423553eefc40dc430bc912b19646c94ae executable created old fixture, new CLI dropped explicit synthetic table; prior CLI re-create reserved name and mutate remaining table both rejected catalog type, unchanged SHA-256 34f33b950deeb60377ee1edfee227c2b5af243ed7041c7414acfbe5362dcec1f. New CLI retained row remained exact and check 1 table/1 record. Final combined suite **175 passed, 0 failed, 6 intentionally ignored crash helpers**; actual TLS 7/7. History descriptor corruption and retirement-cap tests also passed. The legacy regression previously asserted DROP unsupported; updated the expectation to reject CASCADE and verify the newly supported RESTRICT behavior.

Reproduce:
```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --locked --release --features server -- --test-threads=1
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --locked --release --features server --example schema_drop_bench -- 1000000
```

No current Windows, Android, macOS/iOS runtime claims.
