# Actual managed DEK rotation and recovery verification

Linux x86_64, Rust 1.90 release, server-pq/AWS-LC. Existing native storage format and version 0.4.0 unchanged. Managed relational epoch directory and wrapped file credentials opt-in, Unix directory durability required.

Executed focused native unit command:
`CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 CARGO_BUILD_JOBS=2 cargo test --offline --locked --release --features server-pq --lib managed_rotation::tests -- --test-threads=1 --nocapture`

**6 passed, 0 failed, 2 ignored** (intentional child-abort entry points exercised by parent); 62.80s. Verified independent fresh data key material (old/new unwrapped DEKs compared in test only), same database identity, exact old disk bytes preserved, old snapshot readable on newly encrypted physical pages, stale optimistic commit conflict, old journal ciphertext fails under fresh key, prior exact anchor stale, new anchor verified, FK/index integrity and Unicode, legacy ATOMENC1 import, external checkpoint replay rejection, manifest tamper and no-overwrite checks. Real child abort stages before manifest rename, after rename, after directory sync, before journal intent, after intent, after header publication; successful explicitly inspected intended journal recovery into fresh-DEK epoch, exact intended rows/schema, original DB/WAL byte-for-byte preserved, wrong generation/old credentials denied. Real concurrent writer 50 inserts across serialized fresh-key cutover, exact 52 total rows after reopen.

Executed `cargo build --offline --locked --release --features server-pq --lib --bins` and `python3 tools/qa/managed_dek_e2e.py`, actual server using genuine generated ML-DSA-65 X.509 chain and AUTH3 owner proof. **PASS:** same already authenticated TCP client remains usable after trusted local operator fresh-DEK rotation, exact Unicode CRUD before/after, stale retry epoch rejected, old epoch file hash unchanged; on actual server restart, new storage credential opens managed current, old credential rejected; original file remains recoverable using historical credentials. Remote account key and DB identity unchanged.

Executed `python3 tools/qa/managed_local_sdk_e2e.py` **PASS**: C ABI through real Python ctypes, managed encrypted database, 64-bit maximum ID, exact Unicode, new key with external DB key file, epoch CAS, old credential denial, reopened minimum checkpoint and exact result integrity. Unix-only managed API reports explicit unsupported on Windows. No user DB test.

## Actual large-scale managed rotation

`cargo build --offline --locked --release --features server-pq --example managed_rotation_bench`, actual disposable directory on ext4 in shared cloud VM, Intel Xeon Platinum 8573C, 10,206,444KiB visible RAM, other builds/tests running. Synthetic relational rows id+64-byte BLOB, journaled commit, no indexes in this workload. One new epoch, fresh DEK, two passes over committed logical page bytes plus native semantic check, exact reopened row scan; previous epoch file retained. Measurements include full quiesced operation, not zero downtime.

| Records | Native committed pages | Source/new bytes each | Insert s | Full quiesced rekey s | Reopen s | Exact post-reopen verification s | Peak child RSS KiB |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 100,000 | 2,513 | 10,406,136 | 0.173325 | 2.263158 | 0.831418 | 0.220998 | 67,208 |
| 1,000,000 | 25,102 | 103,834,240 | 2.430830 | 7.586679 | 1.149680 | 3.136518 | 67,424 |
| 10,000,000 | 250,988 | 1,038,098,736 | 21.266035 | 42.181541 | 0.813505 | 20.349343 | 67,424 |

Each count exactly verified; peak child RSS is aggregate maximum so far across the sequential subprocesses, not OS file cache. 10M operation 87.277s wall including init, import, rotation, reopen and verification. 100M fresh DEK rewrite would require retaining at least two 10+ GB epoch files, beyond free cloud space; not executed. 1B not claimed. Reproduce with TMPDIR on a dedicated volume; test results not comparative throughput guarantees. Quiesced time is an explicit production latency limitation; use maintenance window/backpressure for large rotation. No hardware power-loss proof, no secure erasure or adversarial rollback guarantee unless caller independently retains checkpoint and exact anchor. Old retained epoch files remain sensitive historical material.

## Combined deployed-service boundary regression

Executed `python3 tools/qa/durable_auth_managed_e2e.py`, `python3 tools/qa/managed_local_sdk_e2e.py`, and `python3 tools/qa/managed_dek_e2e.py` against the final release executable/shared library. All exit 0. Strict PQ certificate and account key authentication, two actual DEK cutovers, durable AUTH3 live revocation, old configuration startup rejection after restart, and current checkpoint acceptance verified. Four already authenticated developer clients concurrently committed 200 prepared transactional inserts and exact per-row readback across the second DEK cutover. After restart, all 202 expected rows matched exactly, including Myanmar text; no stale owner key login. Default server auth inflight/rate limits remained unchanged; the fixture establishes sessions sequentially within the five-attempt window before concurrent requests. Python wheel freshly installed offline without library override also passed exact encrypted create/query/rekey/reopen. This does not imply nonblocking rekey at scale.
