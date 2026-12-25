# Optional encrypted commit-intent journal verification (0.4.0)

Base exact private main 3cd9b236fa85b89352b116bef0a45105c01012aa,
tree 5394ab8e1ee324dca61f50ade56104f5ae35c0f7. No storage or product
version bump; existing RustCrypto XChaCha20-Poly1305 and BLAKE2b crates,
no external storage engine. Linux x86_64 Rust 1.90 actual QA.

- cargo check --locked --offline passed.
- Final focused CARGO_PROFILE_RELEASE_LTO=false
  CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked
  --offline --lib journal::tests -- --test-threads=1:
  five passed, zero failed, one intentional child abort helper ignored
  (explicitly executed by parents), 22.26s. Initial 4 passed before
  final filesystem sync and replay test.
- Actual child process abort before journal intent publication, after
  intent fsync+parent fsync before superblock publication, and after
  superblock sync before journal cleanup. Before intent: ordinary encrypted
  open returns exact prior record, uncommitted missing. After intent/
  after header: pending journal blocks ordinary encrypted open, identifies
  exact intended generation/state, wrong selected generation refused,
  explicit recover to NEW encrypted file with exact changed record and
  large overflow value. Source and sidecar byte-for-byte unchanged;
  existing destination and same-path refused.
- Journal and DB bytes do not contain known fixture plaintext marker.
  Tampered tag/body, wrong credential, truncated/extra journal bytes,
  foreign identity and truncated/tampered appended encrypted data refused
  without output. Simulated torn target superblock while previous
  authenticated slot survives and journal exact: explicit NEW recovery
  succeeds, source bytes unchanged.
- Authenticated older same-location append frame from aborted write
  physically replayed into pending committed append. Intent digest mismatch
  detected before publishing any recovery output. This uses actual
  encrypted frames, not mock cryptographic implementation.
- Valid old journal restored over newer current generation refused
  both ordinary open and explicit intent recovery. Ordinary journaled
  successful commit cleans sidecar; no-op/rollback do not publish intent.
- Hardlink guard rejects journaled writer, key-file encrypted journal
  commit verified with 8KiB page size; wrong key mode refused. Legacy
  COW read of successful journaled DB passes.
- Ordinary header inspection reports pending journal. Explicit selected
  older authenticated header recovery to NEW file preserves that old
  record and reports possible later-intent loss; never alters source.
- Unix parent-directory fsync required. Non-Unix journal writing refused
  before create/open; Windows/Android exact new source not runtime tested,
  PC C: disk exhausted. No Apple claim. Actual power-cut/persistent
  filesystem verification remains pending.

Actual CLI smoke executed journal-create, journal-put Myanmar and second
record, journal-delete, ordinary encrypted check one record; sidecar absent
after successful commits, exit 0.

## Actual paired encrypted raw journal vs COW benchmark

Linux x86_64 AMD EPYC 7763 virtual host, 9 visible vCPUs ~9.7GiB RAM,
Rust1.90 release no-LTO/8 units, 4KiB pages, 64-byte values, TMPDIR=/tmp
memory-backed tmpfs. Same encrypted engine, 100 durable transactions in
both modes (same value/key insertion, all sync calls enabled; no physical
power-loss durability proof). Reopen both and compare every key and value
exactly. Sidecar absent after success. One warmed/mixed cache run each.

| Rows | Batch | Commits | COW insert s | Journal insert s | Exact compared rows | Compare s | Physical bytes each |
|---:|---:|---:|---:|---:|---:|---:|---:|
|100000|1000|100|0.642815|0.824506|100000|0.257818|19339896|
|1000000|10000|100|6.928371|10.171551|1000000|2.117347|182579544|

Measured opt-in journal overhead ~28.3% and ~46.8% in these two distinct
batch workloads. No permanent sidecar/file growth versus same ordinary COW
commit workload; physical bytes identical. Not universal performance
guarantee. Reproduce: CARGO_PROFILE_RELEASE_LTO=false
CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --release --locked
--offline --example journal_bench -- 1000000 10000. Full Linux release locked offline regression: 87 passed, zero failed, five intentional crash-child helpers ignored (parent tests invoke them); all preexisting storage, encrypted backup/recovery, snapshot, external anchor, index, FFI and SQL tests passed.
