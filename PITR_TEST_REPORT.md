# Authenticated physical PITR archive verification

Development-only checkpoint, ATOM DB 0.4.0 (no version increment). This is independent physical COW-page redo by native transaction generation, not SQL statement WAL or wall-clock PITR. No claim of certification or production readiness.

## Executed build and integration tests

Linux x86_64, Rust 1.90.0, release profile LTO=false, codegen-units=8, offline locked dependencies.

- `cargo check --offline --locked --features server-pq`: passed (14.69s) with durable source-association implementation and dedicated API.
- `cargo test --offline --locked --release --features server-pq --test pitr -- --test-threads=1`: **3 passed, 0 failed** (31.94s). Verified:
  - Raw base and two native commits, exact selected-generation recovery without source file, large overflow blob, rollback, no-clobber existing destination, ciphertext authentication, wrong key, damaged/truncated/missing segment, genuine divergent branch and independent checkpoint, ordinary encrypted/journaled open blocked, association corruption blocked, and canonical archive path/alias destination refused.
  - Empty authenticated base, one record, final row deletion, exact independent restored native generations and record checks.
  - Relational tables, exact schema metadata and generated counters, foreign keys and composite/unique/covering/full-text indexes, schema rename/add/drop, Myanmar and emoji text, rolled-back SQL, source credential-only rewrap and dedicated reattachment, fresh independently encrypted recovery.
- Earlier pre-association native process-fault test: `cargo test --offline --locked --release --features server-pq --lib pitr::tests::real_pitr_crash_and_uncertain_archive_publication_recovery -- --test-threads=1 --nocapture`: **1 passed, 0 failed** (28.64s; six cases). Final association-aware unit fault tests independently passed as follows:

- `cargo test --offline --locked --release --features server-pq --lib pitr::tests:: -- --test-threads=1`: **2 passed, 0 failed, 2 intentional child-process helper ignores** (37.64s). Tests invoke the helper binaries themselves:
  - Three abrupt initialization exits: before marker publication, after marker visibility, after marker directory sync. Unacknowledged orphan base remains inspectable without association; visible marker blocks normal reopen and permits only verified dedicated continuation.
  - Six commit windows: before archive publication, after visible record, after archive directory fsync, after native header publication, injected definite prepublication failure and uncertain postpublication failure. Native source remains fail-closed; pending native journal can be inspected but not selected for ordinary native recovery. Restore exact authenticated prior/intended state independently according to archive publication, without changing source or journal bytes.

## Actual scale smoke benchmark

Executed current release `target/release/examples/pitr_bench RECORDS WORKSPACE_TEMP_PARENT` for 100,000 and 1,000,000 deterministic 32-byte values (4KiB logical pages, initial bulk commit plus ten 1% update commits, total 12 archive segments including base). Both old and newest independently restored files matched every expected key/value and passed native integrity checks. Native encrypted commit journal baseline uses the same durability settings. Shared cloud VM with ext4 virtual disk, concurrent compilation/test processes; CPU/physical storage model unavailable, so results are descriptive, not controlled performance claims.

| Measure | 100,000 rows | 1,000,000 rows |
|---|---:|---:|
| Baseline journal writes | 0.404241 s | 1.129146 s |
| Archived journal writes | 0.880947 s | 2.911687 s |
| Source encrypted file | 5,964,072 B | 58,379,600 B |
| Additional archive | 5,897,088 B | 57,806,480 B |
| Archive authentication | 0.210616 s | 0.582608 s |
| Dedicated reattach with full exact prefix comparison | 2.611819 s | 2.444984 s |
| Earlier generation recovery | 2.710390 s | 5.354217 s |
| Latest generation recovery | 1.786821 s | 3.707974 s |
| Latest independent exact check | 1.271700 s | 2.506258 s |
| Peak child RSS | 68,336 KiB | 68,408 KiB |
| Total wall time | 14.456539 s | 24.505363 s |

Raw results: `benchmarks/pitr-linux-20261226.json`. The earlier and latest recovery durations must not be directly compared for throughput: shared VM scheduling, cache state and source generations differ. 100M/1B PITR were not measured.

## Additional actual 10M record archive benchmark

Same raw 32-byte encrypted native workload, 10,000,000 records, 100,000 subsequently updated, 12 authenticated segments. Independently restored original and latest versions and verified all 10 million exact values plus native integrity in each. Exit 0, peak child RSS 68,916 KiB, total wall 123.686989s. Baseline journal writes 12.924113s; archived journal writes 26.631904s. Native encrypted source 582,650,688 bytes plus archive 577,015,088 bytes. Archive inspect 3.007251s, reattach exact prefix 12.111553s; earlier generation restore 22.258874s then separate exact check 8.881589s; latest generation restore 16.763001s then separate exact check 8.164317s. Shared VM with concurrent suite, not cold-cache/hardware-certified or billion-record result. Raw run in JSON.

## Limits

Unix exclusive locks, private files and directory durability. Windows archive mode is not implemented; modern ordinary open guard remains cross-platform. Manual marker removal/rename/copy, hostile filesystem access or older binaries cannot be controlled by sidecar-aware software. Recovery explicitly creates a new encrypted native DB; no in-place repair, external checkpoint service, archive key rotation, online managed DEK rollover, retention manager, logical SQL WAL, wall-clock recovery or automatic distributed replay. Adversarial suffix rollback requires an independent trusted checkpoint. Process-exit/injected failures are not hardware-certified power-loss tests.
