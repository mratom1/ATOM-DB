# Coverage-guided fuzzing and hostile-file traversal hardening

Scope: ATOM DB 0.4.0, Linux x86_64, Rust 1.90.0 stable. No new external dependencies or existing DB engine. No source version bump. This is a bounded engineering checkpoint, not a production security certification.

## Actual LLVM feedback-guided campaign

The compiler probe emitted real `__sanitizer_cov_trace_pc_guard` calls. The standalone fuzz package instruments only the atomdb library with `-C passes=sancov-module -C llvm-args=-sanitizer-coverage-level=3 -C llvm-args=-sanitizer-coverage-trace-pc-guard`. Uninstrumented C callbacks retain global edge hits, and the Rust driver keeps mutated inputs only when they reach a previously unseen guard. No LLVM coverage claims based on seed mutation alone.

Reproduce with the pinned Rust compiler and offline locked dependencies:

```sh
cd fuzz
./run.sh 20000 6a31b41d9c240ee7
```

The engine API targets are plaintext raw/relational hostile database files with and without CRC repair, record-stream import, embedded SQL scripts/prepared-tokenizer parser, remote event decoder. The harness validates accepted file tree counts against actual scan order/count and input bytes unchanged, and failed import/SQL committed-generation rollback. Synthetic inputs only. Round-robin final target selection prevents starvation by richer SQL paths.

| Campaign | Seed | Inputs | Instrumented guards | Distinct reached guards | Retained corpus / bytes | Runtime | Crashes |
|---|---|---:|---:|---:|---:|---:|---:|
| Initial prior to traversal hardening | addb519f72460153 | 5,000 | 27,509 | 2,274 | 84 / 691,300 | 7.549s | 0 |
| Final hardened, balanced modes | 6a31b41d9c240ee7 | 20,000 | 27,657 | 2,391 | 117 / 1,407,419 | 19.475s | 0 |

Initial mode counts [154, 334, 568, 180, 166, 2745, 853]; final [2857, 2856, 2856, 2856, 2856, 2862, 2857], in order raw, raw repaired CRC, relational, relational repaired CRC, record stream, SQL, remote event. Both campaigns actually completed within their limits. Corpus grew from 13 initial seeds, proving feedback was used. These are observed guard counts, not line-coverage percentages. Rust compile times initial 3m29s and hardened 1m12s. The campaign executable is not ASan/MSan/TSan or libFuzzer; those independent forms of hostile-memory analysis remain pending.

The final run uses 512 KiB max input, 256 max corpus entries / 64 MiB retained bytes, virtual-memory limit 2 GiB and wall-clock limit 300s. Current input is saved before target execution for timeout/signal replay; caught panics save crash.bin. No actual crash artifact remained on successful completion. Fuzz package lock versions are an exact subset of existing Cargo.lock dependencies plus the fuzz driver package itself.

## Hostile valid-CRC tree hardening

A static audit identified a real traversal-amplification weakness: duplicate child IDs in a valid-CRC inner page and shared empty-subtree DAGs could pass local checks and cause repeated traversal. Empty leaves remain legal after real deletes. Repairs in src/lib.rs:

- Reject repeated child IDs within a decoded inner node, including the leftmost child. Scratch is bounded by one page's pointer count.
- Recursive walk and verify_tree carry a decrementing per-tree budget equal to the committed page count; iterative RecordCursor carries the equivalent snapshot page budget. Exhaustion returns Corrupt. Existing depth limit remains.
- Preserve actual empty leaves left by delete-all and old on-disk page formats; no data rewriting, no identifier/version changes.

Public regression file tests/hostile_files.rs covers forged valid CRC headers, corrupt page shape, record-stream lies with valid CRC and rollback, local duplicate-child and cross-parent empty-DAG fixtures, and legitimate delete-all/reopen/scan/cursor.

Limits: the per-tree traversal budget prevents exponential amplification, but is not a complete global uniqueness proof across all different parent nodes where unreachable historical pages leave enough budget. Nonempty shared subtrees violate disjoint fence checks during full verification. Optional future hardening: enforce monotonic returned key order on direct walk (cursor already checks), and bounded/disk-backed global page ownership validation. A sparse huge file can still have a large committed-page budget; production admission size, deadlines and broader resource controls remain necessary. Coverage is limited to named public API targets; encrypted hostile opens (Argon2id cost), actual TLS sessions, and all private decoder paths are not part of this campaign. Existing seeded malformed-decoder, authenticated tamper and TLS tests are independent evidence, not included in campaign counts.

## Actual focused hostile-file results

All five public-entry hostile-file tests passed against the exact hardened
instrumented engine library produced by the final campaign (5 passed, zero
failed / ignored; 0.03s). To reproduce without contending for the normal Cargo
target lock after building the fuzz package:

```sh
rustc --edition=2024 --test tests/hostile_files.rs \\
  --extern atomdb=fuzz/target/release/deps/libatomdb.rlib \\
  --extern tempfile="$(echo fuzz/target/release/deps/libtempfile-*.rlib)" \\
  -L dependency=fuzz/target/release/deps \\
  -C "link-arg=$PWD/fuzz/target/guards.o" -o fuzz/target/hostile-files-test
fuzz/target/hostile-files-test --test-threads=1
```

The normal Cargo focused test invocation was canceled while waiting for the
shared repository build lock (no test failure); the repository-wide final
regression should include `tests/hostile_files.rs` with its regular engine
configuration. No claim is made for other operating systems from these runs.

## Managed/durable checkpoint regression

Executed `cd fuzz && ./run.sh 50000 9f3ce1a7842bd650` against current source; exit 0. 50,000 balanced inputs, 27,612 instrumented guards, 2,448 distinct reached guards, retained corpus 130 / 1,456,657 bytes, modes [7142, 7142, 7142, 7142, 7142, 7148, 7142], 54.721s, zero crashes; fresh offline build 3m09s. Same existing seven targets, not direct comprehensive fuzzing of new managed manifest or durable account journal (targeted hostile/crash tests cover those). See QA transcript.

## PITR, point MVCC, distributed continuation regression

Executed `cd fuzz && CARGO_BUILD_JOBS=2 ./run.sh 50000 69c0a31e4f77412b` against current source (fresh native instrumented build, 2m07s); exit 0. 50,000 inputs balanced across existing seven targets, 28,007 instrumented guards, 2,443 distinct reached guards, 130 retained seeds / 1,644,296 bytes, modes [7142, 7142, 7142, 7142, 7142, 7148, 7142], 72.491s, zero crashes. This runs the same existing hostile-file/raw/relational/record-stream/SQL/remote-event coverage targets, not exhaustive new archive/marker/router fuzz coverage. Targeted new authenticated marker/redo tamper and process crash tests, distributed wrong-pin/identity/transport tests and point model regression supplement this campaign. No security certification.
