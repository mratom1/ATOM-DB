# CSV / JSON Lines migration verification — 2026-12-26

Scope: native ATOM DB 0.4.0 development preview. Implementation is `tools/migration/records.py`, with explicit input schema, bounded typed parsing, real prepared native SQL, isolated staged creation, reopened exact row verification, index integrity checking, and exclusive no-clobber publication. Export uses two read-only native SQL streams and exact serialized roundtrip verification. It does not use SQLite or another engine for storage.

## Actual commands and results

Baseline native SDK library: Linux x86_64 `target/release/libatomdb.so` (SHA-256 `3036b3ac6b8128beed9ad6ed06b1355526ee2d314ceaf497e44cb6a6e055f19a`, previous verified 0.4.0 SDK checkpoint). No new native code or binary ABI change was required by this migration slice; rerun against any subsequent source build.

```sh
python -m py_compile tools/migration/records.py tools/migration/test_records.py tools/migration/benchmark_records.py
ATOMDB_NATIVE_LIBRARY="$PWD/target/release/libatomdb.so" python tools/migration/test_records.py
```

Latest actual result: **8 tests passed, 0 failed, 23.187 seconds**. Verified:

1. Encrypted new database import with password + external key file; base-type rows cover Myanmar UTF-8, emoji, quotes, multiline CRLF, NULL vs empty, escaping literal backslashes, binary NUL/0xff, i64 min/max, u64 maximum primary and secondary values, and IEEE negative zero. Both native text/nonunique and unsigned/unique index queries were exercised. Wrong password/key rejected. Source SHA unchanged before/after import and export. Both CSV and JSONL exact encrypted reimports passed.
2. Sorted CSV input including escaped leading backslash and multiline text. Keyset verification path.
3. Malformed JSON, duplicate/unknown/missing properties, nonfinite or lossy integer-to-REAL input, invalid base64, lone Unicode surrogate, incorrect types/bounds/nullability rejected; no destination appeared.
4. Malformed CSV/header/Boolean/escape, encoded logical record beyond 16 MiB and malformed UTF-8 rejected; no destination appeared.
5. Duplicate primary ID and unique-index failure rejected; no destination appeared.
6. Cancel, plaintext opt-in enforcement, export acknowledgement, manifest mismatch/injection, duplicate index mapping and source/destination no-clobber checks. Existing destination bytes unchanged.
7. Empty JSONL import and CSV header-only export.
8. Mutated source where parsed values were identical but first-byte whitespace changed between reads; raw source SHA mismatch prevented publication.

Command-line integration example (private fixture directory and password file, same native SDK): actually imported `records.example.jsonl` → encrypted database → CSV → second encrypted database. Both databases 33,048 bytes with 3 verified records; output CSV 199 bytes, SHA-256 `773824aaba2e5294c928cf4cca7a7c935edbad2e7443a7d781551387678a309b`. Reimport source matched that exact hash. Actual command elapsed times 1.496s, 0.863s, 0.990s respectively. Reproduction commands in `README.md`.

## Measured benchmark (actual; no simulated rows)

```sh
python tools/migration/benchmark_records.py --count 100000 \
  --library target/release/libatomdb.so --workdir /workspace/scratch/6b847ae3edc3
```

Native engine baseline SHA above. Host reported Intel Xeon Platinum 8573C, about 9.7 GiB visible RAM, Linux 6.18.64 x86_64 / glibc 2.41, Python 3.12.16, ext4 /dev/vdb workspace volume. Shared virtual environment; CPU allocation/cache/device flush behavior not independently controlled; other development tasks may have run concurrently. Encryption unchanged; real fsync and new-file publication. Fixture: 100,000 monotonically ascending unsigned primary IDs, 4,096 English strings, Myanmar strings/nulls, signed score, binary payload/null, nonunique text index. No intentionally disabled durability.

| Measurement | Executed result |
|---|---:|
| Input JSONL | 10,307,168 bytes |
| Encrypted import + index build + reopen + every-record verification + integrity check + publication | 37.107351 s |
| Verified encrypted DB | 70,063,800 bytes |
| CSV export + every-record exact native comparison + publication | 19.850687 s |
| Verified CSV | 5,307,202 bytes |
| Peak process RSS | 90,780 KiB |

Raw result including SHA-256 hashes: `benchmark_records_linux_100k.json`. Input and output were synthetic fixtures, cleaned up after the benchmark; no user database modified. Result applies to this conversion workload, including parsing and exact verification, not to raw database insert speed, uncontrolled cold-cache, billion-record deployment, or arbitrary workloads.

## Remaining boundaries and blockers

- Only one-table explicit base-type interchange; no full relational schema dump, UUID/DECIMAL/DATE/JSON extended ABI types, multi-table FK reconstruction or schema migration of defaults/checks/triggers. No Parquet, PostgreSQL, MySQL, MongoDB connector here. These need explicit mapping, compatible drivers and independently provisioned test fixtures. SQLite remains its separate pre-existing connector.
- Export is deliberately plaintext with explicit authorization. Python memory, interpreter copies, swap and abandoned plaintext export temporary file are outside cryptographic guarantees. Native cooperative file lock protects normal concurrent users, not hostile filesystem directories.
- No resumable transfer; cancellation is cooperative between rows/batches and before publication, not inside a blocking native index build. Process/power-loss simulations and Windows/macOS file publication/runtime not executed in this slice; hard-link filesystem capability required. The same source is suitable for testing a matching Windows or macOS SDK, but source compatibility alone is not runtime verification.

## မြန်မာလို အနှစ်ချုပ်

အမှန်တကယ် ပြောင်းရွှေ့စမ်းထားသော record များ၏ count၊ value နှင့် Unicode တူညီမှုအတွက် မှတ်တမ်းဖြစ်သည်။
