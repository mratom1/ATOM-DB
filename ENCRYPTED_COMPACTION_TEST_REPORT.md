# ATOM DB 0.4.0 — encrypted compaction verification
Base exact main 3c6c577eba8534a30ce3ebaa037b67babecc8b02, tree 3a38ed825df159c537d6f773adfc612251477667. No version bump. Native v1/v2 and authenticated ATOMENC1 layout unchanged. Development checkpoint, not production certification.

## Executed tests
- Linux Rust 1.90.0 x86_64, CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline -- --test-threads=1: 49 passed, 0 failed, 3 intentional child-abort helpers ignored (invoked by successful parent tests). Unit 5, backup 4, encrypted compaction 4, encrypted live 7, prepared 4, relational 6, storage 19. New compaction suite final 7.56 seconds; isolated earlier suite 4/4 in 5.85 seconds.
- Windows Rust 1.99.0 x86_64-pc-windows-msvc on real Dell PC, same release LTO=false/codegen-units=8 and test command: 49 passed, 0 failed, 3 intentional child-abort helpers ignored. Unit 4, backup 4, encrypted compaction 4, encrypted live 8, prepared 4, relational 6, storage 19. New compaction suite 2.67 seconds. All six new/changed source/test/benchmark file SHA256 hashes matched byte-for-byte with Linux frozen candidate.
- Tests cover repeated update/delete/overflow churn, exact byte comparison and source preservation, explicit independent destination credentials and new salt/identity, wrong/missing key rejection, no raw plaintext marker in output, destination same/existing rejection, empty databases, raw-mode/relational-mode separation and plaintext guard, several relational tables including empty table, table IDs/names/schema/type/nullability preservation, UTF-8 text, min/max integer values, negative zero, boolean, NULL, overflow BLOBs and all visible rows, damaged reachable authenticated overflow page refusal and no leftover staging. Parent crash tests remain passing. No attacker-replay prevention or actual power-cut test claimed.
- Actual Linux CLI smoke: protected raw source containing Myanmar record and deleted record, compact with distinct output password and key file; output checked one visible record and Myanmar value read correctly; legacy plaintext compaction refused without creating output. Relational protected source had two tables (one empty), one Myanmar row, new destination credentials, compact report and rel-check returned 2 tables and 1 row, SELECT returned Myanmar value. Exit 0 for entire smoke, expected refusal explicitly required.

## Synthetic churn benchmark
Command: CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --release --locked --offline --example encrypted_churn -- 100000
Same independent encrypted raw engine, 100,000 initial u64 keys, 64-byte values, 4096-byte pages, five rounds of repeated updates and a final delete of the even keys, 1,000-key transactions, ordinary durable commits (sync enabled). 50,000 live keys. Random distinct passwords generated in process, disposable encrypted files. Compaction includes source structural/AEAD checks, fresh destination encryption and sorted packing, commit, reopen/check, exact key/value compare and no-clobber publish. Separately reopens and independently verifies every key/value against expected result.

Linux host: AMD EPYC 7763, 9 reported vCPUs, ~9.7GiB RAM, Linux 6.18.64 x86_64, ext4 virtual /dev/vdb; physical media not exposed. One run, OS cache not forced cold, no peak RAM/CPU measurement or production performance claim.

| OS | Keys | Live records verified | Churn s | Compaction s | Reopen + independent verify s | Source physical bytes | Compact physical bytes | Reduction |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Linux | 100000 | 50000 | 2.326588 | 0.915315 | 0.232316 | 96666552 | 4533016 | 95.311% |
| Windows | 100000 | 50000 | 4.289242 | 0.417934 | 0.112232 | 96666552 | 4533016 | 95.311% |

Windows host: Dell PC, Intel Core i7-12700H 14c/20t, 16GB RAM, Netac NVMe 1TB, Windows 11 Pro 10.0.26200, Rust 1.99.0. Same command/profile and exact full verification; logical sizes same as Linux. One run, warm OS cache not forced cold.

Linux logical native byte count: source 95,727,616, compact 4,485,120. Source is left untouched; disk space is not reclaimed in the source file. Separate explicit retirement policy needed. Relational functional correctness tested, no separate relational throughput claim. No macOS/Android real device run, external security review, in-place recovery, online compaction or billion-record churn claim.
