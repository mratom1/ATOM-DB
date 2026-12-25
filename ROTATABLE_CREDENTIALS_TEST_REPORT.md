# Optional ATOMENC2 credential rewrap actual verification (engine 0.4.0)

Base private main faceacc67732cabfb366d4e269ea227d671051e8,
tree a1299277b2ed1a463f6c06a51085b0e058117d50. New optional versioned
wrapped-DEK envelope, legacy ATOMENC1 and all logical native formats remain
compatible, product version unchanged. Existing RustCrypto Argon2id,
XChaCha20-Poly1305, standard randomness, no external database engine.

Linux x86_64 Rust1.90 locked offline:
- cargo check --locked --offline passed.
- Initial actual integration 3 passed, zero failed, 20.75s.
- Extended credential_rotation 4 passed, zero failed, 23.34s before final
  additional relational selected-slot test and pending destination guard.
- Actual unit test rotation::tests: one passed, zero failed, one ignored
  child helper invoked by parent, 10.86s. Separate child processes abort
  after first and after second synced credential slot. Data/superblock
  bytes unchanged, new credentials open exact committed value, old
  engine open rejects. First-slot abort new generation redundant=false,
  older independently authenticated old slot still present, explicit
  further rewrap with new credentials reaches redundant true/new gen;
  old slot no longer unwraps with old password. Second-slot crash
  redundant=true, new credential opens despite interrupted acknowledgment.
- Raw live rewrap checks exact data bytes after 4096-byte envelope, data
  generation unchanged, same identity, fresh slot salts and nonces,
  old/key-file mismatch/password rejection, live reads, external anchor
  old digest refusal/new exact checkpoint succeeds. Replayed old copied
  wrapper under old creds reads unchanged DEK data; external anchor
  rejects. Demonstrates intentional limitation: rewrap not full DEK
  rotation or historical wrapper revocation. Subsequent key removal
  rewrap and new password-only open verified.
- Legacy encrypted v1 credential rewrap refused; checked v1-to-v2 copy
  preserves indexed Myanmar duplicates, current relational writes/index
  queries after live rewrap, old source unchanged. Shared raw read snapshot
  survives credential rewrap and later writer commit (old and current
  values exact). Existing backup/restore defaults v1 as before; v2 raw
  journaled commit (Unix) works, complete backup/restore exact count.
- Simulated torn credential slot: strict open old/new refuses; explicit
  authenticated slot/gen/data generation to NEW rotatable file; wrong
  slot/generation/existing destination/same path refused; source unchanged,
  fresh identity, exact raw value.
- No physical power-cut test or Windows/Android/macOS/iOS exact runtime
  (PC resource blocked). No production online data-key rotation claim.

Final integration 5 passed, zero failed, 89.97s (concurrent host activity).
Added explicit relational torn-slot salvage, exact Myanmar index memberships
preserved and wrong recovery mode rejected; orphan pending-intent destination
guard refuses encrypted copy before output publication, sidecar untouched.

Actual CLI smoke: rotatable-create, raw put Myanmar, rotate credentials with
new password file, credential-status generation 1/redundant true, check
one record with new credential, old credential refused. No plaintext
password in command arguments.

## Actual live credential rewrap benchmark

Linux x86_64 AMD EPYC 7763 virtual machine, 9 visible vCPUs ~9.7 GiB RAM,
Rust1.90 release no-LTO/8 units, 4KiB pages, 64-byte values sorted initial
commit, TMPDIR=/tmp memory-backed tmpfs (not persistent disk/power-loss
proof), one run each, concurrent build/test activity. Rewrap incurs two
Argon2id KDF derivations and two envelope-slot syncs. Verified old password
refusal, new credential opens with optional key, exact all rows and equal
streamed BLAKE2b digest of entire ciphertext after first 4096 bytes.

| Records | Physical bytes unchanged | Rewrap s | New credential open s | Exact row scan s |
|---:|---:|---:|---:|---:|
|100000|9045392|0.490363|0.676308|0.052561|
|1000000|90288840|0.919494|0.553965|0.526382|

In both credential generation 1, redundant=true, data generation 1,
post-envelope ciphertext byte-identical, all values verified. Fixed-size
envelope write independent of dataset size; latency varies with KDF/OS/host
contention, not guaranteed constant observed time. Reproduce:
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8
cargo run --release --locked --offline --example credential_rotation_bench -- 1000000.
Full Linux release locked offline regression: 101 passed, zero failed, six intentional process-crash helpers ignored (parent tests invoke them), credential integration 5 passed in 42.62s. All prior storage/encryption/recovery/journal/snapshot/anchor/fuzz/property/index/SQL/native FFI tests passed.
