# Browser OPFS candidate verification

## 0.4.2 published exact CI scope (2026-12-31)

[Actual Chromium and Firefox adaptive PQ runtime](https://github.com/mratom1/ATOM-DB/actions/runs/52803102304) passed on exact release source 616673b. Both [published browser archives](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2) passed actual native OPFS mandatory PQ and adaptive format, owner rotation, six denials and exact authenticated reopen; payload bytes match. Earlier reports below retain their original scope. Safari/WebKit, physical mobile browser and full production browser deployment remain separate.


Base source `2ca25c1242b9868b091e65ff253da5c58f4ae88f`; Rust 1.90.0;
Chrome for Testing headless shell 159.0.8154.112; local Linux cloud host.

- Baseline: `cargo build --release --locked --no-default-features --bin atomdb --target wasm32-wasip1` passed. Ordinary Node WASI `create` returned exit 1, `operation not supported on this platform`. It was not worked around by disabling locks.
- Candidate: `cargo build --release --locked --no-default-features --features browser-opfs --bin atomdb --target wasm32-wasip1` passed. Runtime uses direct Worker OPFS sync file handle, not an in-memory database.
- `ATOMDB_CHROME=/path/to/chrome-headless-shell node sdk/browser/test.cjs`: 12/12 Chromium checks passed. Test-only worker terminated after flushed data append, before header commit; restart kept prior committed rows, subsequent write succeeded. Offline with full browser restart verified via real Chromium service-worker cache, not a mocked network.
- Exact 1,000 rows × 10 columns with Unicode; encrypted native file 194,352 bytes; one observed run insert 466.1ms, SQL full read 667.0ms, create+schema 1306.6ms. Includes password re-derivation, serialization and actual OPFS flush; not large-scale or cross-engine performance evidence. All rows matched, native `rel-check` verified 1000 rows.
- Firefox launch timed out before a page due to local graphics/font-cache startup failures. WebKit could not launch because local GTK4/Graphene libraries were missing. No Firefox/Safari-runtime pass claimed.

Full Chromium cases: encrypted create, SQL CRUD Unicode, delete/integrity, actual ciphertext magic and no plaintext marker, wrong-password/downgrade/no-clobber SHA-256 unchanged, raw max u64 Unicode CRUD, cross-tab lock contention, existing WAL refused, independent OPFS exclusive handle contention, durable interrupted append with browser restart, post-crash integrity/write, and full offline browser restart/reopen. This is a scoped candidate, not production or full browser compatibility certification.

Native Linux regression: `CARGO_PROFILE_TEST_OPT_LEVEL=2 CARGO_PROFILE_TEST_DEBUG_ASSERTIONS=true CARGO_PROFILE_TEST_OVERFLOW_CHECKS=true cargo test --locked --no-default-features --lib -- --test-threads=1` — 78 passed, 0 failed, 8 intentional child-test skips (83.27s test execution). Existing WASI no-feature fail-closed result retained. Candidate module SHA-256 `becbe964ae3d2fe0abd746965a8928633c1a413493e4805068563b8440d351ab`.

## Persistent reactor, physical lock and workload continuation

Earlier browser CI [run 52756532888](https://github.com/mratom1/ATOM-DB/actions/runs/52756532888) passed Chromium and Firefox actual 12-case runtime jobs. WebKit failed the worker secure-storage/Web Locks capability gate before database creation. The new adapter adds mandatory exclusive OPFS sentinel lock (including the pre-open path) with optional Web Locks as an additional guard. Database descriptor still requires a separate real exclusive OPFS access handle. No lock bypass.

`session-test.cjs` exercised a persistent native C ABI reactor, typed SQL parameters, Unicode, binary BLOB, UINT64 max, exact reopen, same-file contention, atomic rollback on duplicate INSERT, and sorted JSONL import with duplicate rollback. Chromium passed.

`scale-test.cjs` exercises actual encrypted 10-column variable-width rows, binary and Unicode fields, every value independently regenerated and verified. Ordinary 1M SQL batches inserted in 67.9037s (258,768,800 bytes), all 1M rows read back exactly; the first post-read mutation attempt exceeded the native 512-statement limit and was refused. The mutation harness now batches within the existing public bound. Sorted streaming 100,000 rows: input 19,689,571 bytes, import 5.1176s, exact read 2.8733s, DB 12,623,032 bytes, 10,000 updates and 10,000 deletes in 1.2088s, final 90,000 records and 15,795,344 bytes. This evidence is workload-specific, not a fastest or production-readiness claim.

Full encrypted sorted-import run on the same Linux Chromium host (one run): 1,000,000 records × 10 columns; 198,896,228-byte JSONL input generation 6.0293s; durable import **47.6123s**, 128,116,696-byte DB (compared to ordinary batched inserts 258,768,800 bytes); every row and all ten fields matched in 29.869s after reopen; native check verified 1,000,000. After 10,000 primary-key updates plus 10,000 deletes (bounded 512-statement transactions), 1.1324s mutation, native integrity 990,000 records, 131,309,688 bytes. First updated ID verified and row count exact; a separate harness revision checks every updated/deleted ID. Not a cross-engine speed claim. The earlier branch's core, PQ/migration, PostgreSQL and MySQL/MariaDB/MongoDB CI all passed; WebKit failed at its capability gate, not a confirmed database crash.

Final split-module build (`browser-opfs` CLI + `browser-session` reactor) and Chromium regression all passed: legacy 12/12; typed session, atomic duplicate rollback, streaming duplicate rollback and lock checks; full 100,000-row × 10-column encrypted import 5.0856s, exact read 2.5507s, physical size 12,623,032 bytes, 10K update + 10K delete 1.0321s, ALL 10,000 updated and ALL 10,000 deleted IDs verified, native 90,000 rows and 15,795,344 bytes. Module SHA256: reactor bb5cee79c198d6edb1863dc745e6a41b9bedcc7736ec6e2fd81d1342babf9562; CLI a018738f8e7722fa72f18736c0020a5a7b2d2bf66830a5ea844a8fa78f44b4c4.


## Native PQ reactor (same AWS-LC 1.20.0 provider)

The first WASI C-link attempt lacked clang; downloaded official WASI SDK 35.0 archive and verified SHA-256 `92848e3c1e3ba924d88489232ab916af7e7ff143ae9dd5f0e437ee0ba4e88d72`. Actual check and link passed. Initial C-library-bearing cdylib trapped in command-export destructors; explicit WASI `crt1-reactor.o` and exported `_initialize` corrected the reactor lifecycle. Reproducible `build-pq.sh` passed; SHA-256 `6458d297880cf0452b56155cadb8356c9af2fed9e86e5cc10cc285fc10572e82`.

Chromium actual `pq-test.cjs`: ML-KEM-768 generation, native ATOMENC3 creation, SQL insert, wrong password/plain downgrade, wrong private key, tampered and stale anchors, owner rewrap, revoked old owner rejection, new owner exact data and offline reload all passed (six denials; two records). `pq-interop-test.cjs`: installed exact released Linux x64 Python SDK 0.4.1 wheel (SHA-256 `5690033c20d0c79474525668e69b4a646b0e9d6df0bb03bff09f3099316476df`), generated synthetic owner keys and actual encrypted files: browser → native SDK and native SDK → browser both opened and matched Myanmar UTF-8 and binary BLOB exactly. Synthetic fixtures removed; no production key handling.

Actual PQ-only **1,000,000 rows × 10 variable-width columns**: source 198,896,228 bytes (6.7782s preparation); bulk insert 39.7145s, native file 128,116,696 bytes, all one million rows/all fields exact after external-anchor reopen, read 23.9523s. Two explicit full-prefix anchor captures total 26.0487s (not hidden inside reported insert/read); initial create+schema 18.3ms, reopen verification separate. 10,000 updates + 10,000 deletes 0.8824s, all 10,000 updated IDs and all 10,000 deleted IDs verified; final native integrity 990,000 rows; 131,309,688 bytes. These are single-host observed timings, not broader statistical claims. Anchor cost is real and needs further optimization while preserving existing semantics.

On the second branch CI run 52759438683, Chromium and Firefox passed typed session and storage tests. Linux WebKit returned `secure=true; opfs=undefined; crypto=function; webLocks=true`; the OPFS API itself is absent in that runner. Use macOS WebKit persistent-context runner (not a fake in-memory OPFS substitute); physical Safari remains unverified. Browser authenticated journal/PITR, independently durable anchor coordination, protected key custody/fresh DEK rotation and broader stress/security review remain explicit production gates.

### OPFS read hot path follow-up (30 Dec 2026)

Same cloud Linux Chromium headless shell 159, same deterministic 1,000,000
rows × 10 typed fields, 4 KiB page size, PQ-only ATOMENC3, 2,000 rows
per query, independently regenerated exact all fields after anchored reopen.
Prior full read: 23.9523 s. With request-local 128 KiB raw-frame read-ahead
and one DataView per result event: **11.5443 s** (2.07× observed speedup).
No database format, crypto, flush, or lock semantics changed.

| Measurement | Prior | Optimized |
|---|---:|---:|
| Full exact read + JS verification | 23.9523 s | 11.5443 s |
| Committed bulk write | 39.7145 s | 41.7541 s |
| Initial encrypted bytes | 128,116,696 | 128,116,696 |
| 10k updates + 10k deletes | 0.8824 s | 0.7515 s |
| After mutations | 131,309,688 bytes | 131,309,688 bytes |

Both runs are individual observations, not a controlled multi-run median.
Anchor capture is separate (19.4029 s total in optimized run); no rollback
anchor has been bypassed or truncated. All updated/deleted IDs matched.
The one-second full scan target is not met.

Run: `ATOMDB_ROWS=1000000 ATOMDB_BULK=1 ATOMDB_PQ=1 node sdk/browser/scale-test.cjs`.
Regression: `node sdk/browser/read-window-test.mjs` verifies two physical
reads for 20 contiguous 4 KiB requests, write/truncate invalidation,
EOF, request reset, buffer clearing, and the write lock. Persistent session
typed CRUD/rollback/reopen and actual PQ-only rotation/downgrade/offline tests
passed again. The window stores only the underlying raw file bytes in Worker
memory; every logical frame still goes through the native authenticated
decrypt/check path. It is cleared after each query and invalidated before
any write/allocate/truncate. No persistent cache or additional file is created.

### Native packed result transfer and page-size comparison (30 Dec 2026)

The native Rust read-only SQL path now encodes an entire result into one
bounded buffer. The Worker transfers its ArrayBuffer by ownership rather than
structured cloning a JS object for every row. Native full-width projections move
owned decoded fields rather than cloning them, and the ordinary C ABI uses
bounded stack descriptors for common-width rows with the same type negotiation.
No storage or crypto format has changed.

Same 1,000,000 rows × 10 variable typed columns, native ATOMENC3 PQ-only,
same cloud Chromium, 2,000 rows per read. Each read was repeated three times
with independent exact comparison of all fields. Bulk write and mutations
are one observed run per page size; timings exclude input generation and
separate rollback anchor capture.

| Page size | Binary packet read median | Full decode + independent exact check median | Bulk write | Bytes before / after 10k update+10k delete |
|---:|---:|---:|---:|---:|
| 4 KiB | 3.7194s | 7.9991s | 45.0853s | 128116696 / 131309688 |
| 16 KiB | 4.4052s | 8.7230s | 22.7344s | 124539136 / 129630576 |
| 64 KiB | 5.4056s | 10.2154s | 20.6910s | 124016584 / 134312016 |

Ordinary 4 KiB row-object query: three-run median 10.1781s transfer,
12.0497s full exact read. New packed transfer median **3.7194s**, full
read+decode+verify median **7.9991s**. Native integrity and every mutated or
deleted ID passed; all three sizes reopen via an independently captured anchor.
Default stays 4 KiB; larger pages favor bulk write here but can increase
COW space cost (64 KiB grew more). The full-read subsecond target remains unmet.

`ATOMDB_ROWS=1000000 ATOMDB_BULK=1 ATOMDB_PQ=1 ATOMDB_PAGE_SIZE=4096 ATOMDB_READ_RUNS=normal,packed,normal,packed,normal,packed node sdk/browser/read-compare.cjs`.
Repeat with `ATOMDB_PAGE_SIZE=16384` or `65536` and
`ATOMDB_READ_RUNS=packed,packed,packed`.

Native FFI 16/16 plus relational 7/7 passed (one intentional child crash
helper ignored); wide 41-column and reordered/repeated projection exact.
Actual browser typed query and native packed query match all 13 value tags;
DML through packed API denied. Synthetic malformed packets rejected.
PQ owner/rotation and offline reopen tests run with same native browser module.

#### Batch-size follow-up (same 4 KiB database, one million rows)

Alternated nine entire reads in one reopened PQ-only database. Each group has
three actual exact reads, all 10M field values independently compared.

| Rows per packed query | Read + transfer median | Decode and exact verification included |
|---:|---:|---:|
| 2,000 | 3.7243s | 7.8467s |
| 20,000 | 2.8613s | 7.1882s |
| 50,000 | 2.7480s | 6.8082s |

The 50k batch fits for this workload; other rows may exceed the 8 MiB cap.
Use smaller batches for wider records, not an unbounded result allocation.
No data loss, no security reduction, same 128116696 bytes before mutations.
Subsecond full read remains unmet.

`ATOMDB_ROWS=1000000 ATOMDB_BULK=1 ATOMDB_PQ=1 ATOMDB_READ_RUNS=packed:2000,packed:20000,packed:50000,packed:2000,packed:20000,packed:50000,packed:2000,packed:20000,packed:50000 node sdk/browser/read-compare.cjs`.
