# Security and fault-injection verification reports

Historical reports below retain their actual versions and measured/tested outcomes. The stable 0.4.2 [release](https://github.com/mratom1/ATOM-DB/releases/tag/sdk-0.4.2) used exact source `616673b` and all 13 release workflows / 36 jobs passed; see [current feature matrix](CURRENT_FEATURE_MATRIX.md). The historical reports below retain their actual original version/scope; these release gates are not a universal production claim.

Consolidated from the original engineering documents. Detailed evidence, commands and historic scope remain below; current release status is in [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md) and [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md).

## Contents

- [Account Activation Test Report](#doc-account-activation-test-report)
- [Account Key Lifecycle Test Report](#doc-account-key-lifecycle-test-report)
- [Encrypted Commit Journal Test Report](#doc-encrypted-commit-journal-test-report)
- [Encrypted Compaction Test Report](#doc-encrypted-compaction-test-report)
- [Encrypted Recovery Test Report](#doc-encrypted-recovery-test-report)
- [Fuzz Property Report](#doc-fuzz-property-report)
- [Fuzz Test Report](#doc-fuzz-test-report)
- [Live Encryption Test Report](#doc-live-encryption-test-report)
- [Managed Dek Rotation Test Report](#doc-managed-dek-rotation-test-report)
- [Owner Key Test Report](#doc-owner-key-test-report)
- [Pq Certificate Policy Test Report](#doc-pq-certificate-policy-test-report)
- [Pq Test Report](#doc-pq-test-report)
- [Relational Journal Test Report](#doc-relational-journal-test-report)
- [Rollback Anchor Test Report](#doc-rollback-anchor-test-report)
- [Rotatable Credentials Test Report](#doc-rotatable-credentials-test-report)
- [Secure Relational Tls Server Test Report](#doc-secure-relational-tls-server-test-report)
- [Secure Tls Raw Server Test Report](#doc-secure-tls-raw-server-test-report)
- [Security Upgrade Test Report](#doc-security-upgrade-test-report)


---

<a id="doc-account-activation-test-report"></a>
## Account Activation Test Report

### AUTH3 live/durable account activation verification (development)

Environment: isolated Linux x86_64 cloud workspace, Rust 1.90, OpenSSL 3.5.10, actual native ATOM DB release `server-pq` builds. All tests used synthetic encrypted databases, loopback TLS and temporary account/key/certificate fixtures. They did not use external services, production data, paid infrastructure or real hardware power cuts.

#### Executed focused tests

| Command | Executed result |
|---|---|
| `cargo check --offline --locked --features server-pq` | Exit 0 for durable activation source |
| `cargo test --offline --locked --release --features server-pq --test account_reload -- --test-threads=1` | **3 passed, 0 failed, 0 ignored; 30.85s** after bounded-drain and shutdown hardening |
| `cargo test --offline --locked --release --features server-pq --test account_activation -- --test-threads=1` | **1 passed, 0 failed, 0 ignored; 8.31s** |
| `cargo test --offline --locked --release --features server-pq --lib server::account_activation::tests::activation_publication_crash_and_uncertainty -- --test-threads=1 --nocapture` | **1 passed, 0 failed, 0 ignored, 66 filtered; 26.53s**. Test explicitly invokes the otherwise ignored crash-child fixture, for four independent cases below. |

##### Live activation

- Raw loopback TLS: an admitted writer is deliberately blocked on the actual native DB lock. A 100 ms drain attempt fails without activation and leaves epoch 1. A subsequent activation cannot acknowledge while that admitted write is blocked. An already-authenticated idle session is denied during pending activation. The admitted command commits; after activation acknowledges, the old writer's later mutation is denied, and a mathematically valid ML-DSA key proof captured from the old TLS challenge cannot authenticate. Exact database values confirm only the pre-activation write occurred. Stale expected fingerprints, old configuration replay, retired keys, wrong native DB identity and legacy downgrade fail. Audit records one successful transition.
- Relational loopback TLS: an admitted actual atomic SQL batch waits on the native transaction lock. Activation waits, the batch resolves, then old writer/admin sessions are rejected. The new read-only user can query only its authorized real table; hidden table and batch mutations remain denied. Replacement with a nonexistent table ACL fails without advancing epoch.
- Actual CLI process using `--account-reload-stdin`: wrong expected fingerprint returns ERROR and existing session remains usable; valid operator request returns OK epoch 2 without restarting or replacing the listener. Old writer denied, new authorized owner reads prior data, old later key absent.

##### Durable restart and externally anchored rollback

- Actual native DB and TLS server with an authenticated activation directory. Successful live revocation persists epoch 2, exact head and retired-key delta before acknowledgement. Current process rejects prior writer use. Inspection fails while another owner holds exclusive journal lock.
- After shutdown, restart with the old verifier store fails attachment; ignoring that error leaves the bound listener poisoned, and serve fails. Restart with the exact new verifier succeeds using the independently retained epoch-1 checkpoint as verified ancestor, maintains epoch 2, refuses old credentials and previously retired key reenrollment even under a different account name, and reads the exact pre-revocation value.
- Copy of intact earlier journal can authenticate without an external anchor (the explicit rollback threat). The same older copy is rejected against the retained epoch-2 checkpoint. A divergent journal fork at the **same epoch** is rejected (exact MAC tag comparison, not numeric counter alone).
- Wrong management key, existing destination, modified authenticated bytes, truncated record and a missing earlier record all rejected. Initial verifier bytes remain unchanged.

##### Child process crash and publication-fault cases

The focused unit test spawns its own harness process with production-disabled `cfg(test)` hooks. Each child launches the actual native raw server, authenticates a real ML-DSA-65 writer over TLS, commits a pre-activation value, then invokes the same durable reload function. Parent verifies database records and activation history after each child exits.

| Injected boundary | Observed result |
|---|---|
| Process exits 91 after staged record file sync, before no-clobber publish | Reopen selects epoch 1, ignores unpublished stage; new store rejected, old exact store matches. |
| Process exits 92 after publishing new epoch, before directory sync | Visible authenticated epoch 2 verified and directory synced before accepting; old store rejected, new exact store matches, retired history present. |
| Injected definite prepublication failure | No activation, epoch 1 remains, old writer's subsequent write still commits. The new store does not match the authoritative head. |
| Injected uncertain postpublication/directory-sync failure | API returns poisoned state, status/checkpoint queries fail, previous session denied later write, fresh old-credential login rejected. On explicit reopen, visible verified epoch 2 is authoritative; prior verifier rejected. |

These fault tests demonstrate actual process-exit and injected IO-publication control flow, not real power failure or arbitrary filesystem durability certification.

See [SECURITY_DETAILS.md](SECURITY_DETAILS.md#doc-account-durable-activation) for source paths, record format and checkpoint API, trust boundaries, Unix filesystem requirements, and independent monotonic anchor limits. External anchor advancement and deployment configuration remain operator-managed. No production certification, HSM/OS key store validation, or Windows activation durability is claimed.


---

<a id="doc-account-key-lifecycle-test-report"></a>
## Account Key Lifecycle Test Report

### AUTH3 account-key lifecycle verification (development)

Environment: local isolated Linux x86_64 cloud workspace; Rust 1.90 toolchain; OpenSSL 3.5.10, native ATOM DB release build with `server-pq`. All credentials below are generated temporary QA fixtures and were discarded. No external service, deployment, paid infrastructure or production data was used.

#### Executed integration checks

1. **Raw CLI add/revoke + last-admin protection — PASS.** Created an actual encrypted native database, obtained its live identity with `identity-raw`, generated separate ML-DSA-65 DER fixtures through OpenSSL, exported their public keys, initialized AUTH3 and executed `users-key-request add`, `key-sign-request`, `users-add-key` and `users-revoke-key`. Verified exactly retained backup administrator; original administrator absent; old store SHA-256 unchanged; replacement store DB identity header exactly equal. Last administrator revocation rejected and no forbidden output appeared. Process exit 0.
2. **Standalone CLI actual loopback TLS rotation/recovery/revocation — PASS.** Used an encrypted native raw database with key 7 and exact value, a generated local QA CA + hostname certificate, existing strict hybrid TLS, distinct actual ML-DSA-65 account keys, four independent local server starts. Before rotation, owner and reader read existing value; reader mutation denied. Staged a new store without changing the original SHA-256; stopped the old process then restarted on the staged store. Old private key denied; new key retained admin write capability; unaffected reader saw new exact value. Recovered the admin with an independently generated new key and new password; old private key and old password each rejected even when paired with the other new credential. Revoked reader; stopped and restarted; revoked credential denied, recovered owner still authenticated and read exact final value. Process exit 0. This independent run used the previous hybrid/classical certificate profile, not the separate strict PQ certificate policy.
3. **Rust focused integration suite — PASS (2 passed, 0 failed, 0 ignored; 36.00 seconds).** Actual release test `actual_cli_key_rotation_recovery_revocation_and_drained_restart` passed: generated new DER keys, verified old source unchanged, no-clobber request and store writes, tampered signature rejection, wrong-key signing rejection, last-admin protection, actual authenticated old session still usable before activation and disconnected after shutdown drains workers, old-key rejection after restart, preserved unaffected reader and password verifier, password reuse refusal, operation/state proof mismatch, recovered owner authentication and revoked reader denial. Actual release test `relational_new_account_proof_restart_acl_and_new_admin` passed: proof-scoped relational CLI enrollment, stale state rejection after another enrollment, final administrator guard, retired owner denial, authorized table access, hidden-table/read-only update denial, new administrator access.

Reproduction: `cargo test --offline --locked --release --features server-pq --test account_lifecycle -- --test-threads=1`. The checked-in tests generate their own isolated certificates/key fixtures and exercise the actual native CLI, staged stores, server shutdown/draining, strict key-authentication challenge, credential rejection and relational ACL enforcement.

No production certification, live reload/instant session revocation, hardware key-store review, cross-platform permissions or historical rollback protection is claimed. See [SECURITY_DETAILS.md](SECURITY_DETAILS.md#doc-account-key-lifecycle).


---

<a id="doc-encrypted-commit-journal-test-report"></a>
## Encrypted Commit Journal Test Report

### Optional encrypted commit-intent journal verification (0.4.0)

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

#### Actual paired encrypted raw journal vs COW benchmark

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


---

<a id="doc-encrypted-compaction-test-report"></a>
## Encrypted Compaction Test Report

### ATOM DB 0.4.0 — encrypted compaction verification
Base exact main 3c6c577eba8534a30ce3ebaa037b67babecc8b02, tree 3a38ed825df159c537d6f773adfc612251477667. No version bump. Native v1/v2 and authenticated ATOMENC1 layout unchanged. Development checkpoint, not production certification.

#### Executed tests
- Linux Rust 1.90.0 x86_64, CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline -- --test-threads=1: 49 passed, 0 failed, 3 intentional child-abort helpers ignored (invoked by successful parent tests). Unit 5, backup 4, encrypted compaction 4, encrypted live 7, prepared 4, relational 6, storage 19. New compaction suite final 7.56 seconds; isolated earlier suite 4/4 in 5.85 seconds.
- Windows Rust 1.99.0 x86_64-pc-windows-msvc on real Dell PC, same release LTO=false/codegen-units=8 and test command: 49 passed, 0 failed, 3 intentional child-abort helpers ignored. Unit 4, backup 4, encrypted compaction 4, encrypted live 8, prepared 4, relational 6, storage 19. New compaction suite 2.67 seconds. All six new/changed source/test/benchmark file SHA256 hashes matched byte-for-byte with Linux frozen candidate.
- Tests cover repeated update/delete/overflow churn, exact byte comparison and source preservation, explicit independent destination credentials and new salt/identity, wrong/missing key rejection, no raw plaintext marker in output, destination same/existing rejection, empty databases, raw-mode/relational-mode separation and plaintext guard, several relational tables including empty table, table IDs/names/schema/type/nullability preservation, UTF-8 text, min/max integer values, negative zero, boolean, NULL, overflow BLOBs and all visible rows, damaged reachable authenticated overflow page refusal and no leftover staging. Parent crash tests remain passing. No attacker-replay prevention or actual power-cut test claimed.
- Actual Linux CLI smoke: protected raw source containing Myanmar record and deleted record, compact with distinct output password and key file; output checked one visible record and Myanmar value read correctly; legacy plaintext compaction refused without creating output. Relational protected source had two tables (one empty), one Myanmar row, new destination credentials, compact report and rel-check returned 2 tables and 1 row, SELECT returned Myanmar value. Exit 0 for entire smoke, expected refusal explicitly required.

#### Synthetic churn benchmark
Command: CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --release --locked --offline --example encrypted_churn -- 100000
Same independent encrypted raw engine, 100,000 initial u64 keys, 64-byte values, 4096-byte pages, five rounds of repeated updates and a final delete of the even keys, 1,000-key transactions, ordinary durable commits (sync enabled). 50,000 live keys. Random distinct passwords generated in process, disposable encrypted files. Compaction includes source structural/AEAD checks, fresh destination encryption and sorted packing, commit, reopen/check, exact key/value compare and no-clobber publish. Separately reopens and independently verifies every key/value against expected result.

Linux host: AMD EPYC 7763, 9 reported vCPUs, ~9.7GiB RAM, Linux 6.18.64 x86_64, ext4 virtual /dev/vdb; physical media not exposed. One run, OS cache not forced cold, no peak RAM/CPU measurement or production performance claim.

| OS | Keys | Live records verified | Churn s | Compaction s | Reopen + independent verify s | Source physical bytes | Compact physical bytes | Reduction |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Linux | 100000 | 50000 | 2.326588 | 0.915315 | 0.232316 | 96666552 | 4533016 | 95.311% |
| Windows | 100000 | 50000 | 4.289242 | 0.417934 | 0.112232 | 96666552 | 4533016 | 95.311% |

Windows host: Dell PC, Intel Core i7-12700H 14c/20t, 16GB RAM, Netac NVMe 1TB, Windows 11 Pro 10.0.26200, Rust 1.99.0. Same command/profile and exact full verification; logical sizes same as Linux. One run, warm OS cache not forced cold.

Linux logical native byte count: source 95,727,616, compact 4,485,120. Source is left untouched; disk space is not reclaimed in the source file. Separate explicit retirement policy needed. Relational functional correctness tested, no separate relational throughput claim. No macOS/Android real device run, external security review, in-place recovery, online compaction or billion-record churn claim.

Measurement-media clarification: Linux benchmark examples use std::env::temp_dir() via tempfile, not a pathname explicitly pinned to /workspace. The ext4 /workspace description is host context, not proof of the actual temporary benchmark media; that earlier run did not separately record the temp filesystem. The current later Linux text benchmark confirms TMPDIR=/tmp on tmpfs. These prior Linux times are synthetic local-temp-file measurements, not evidence of NVMe or persistent disk durability. Windows physical NVMe results are separately reported.


---

<a id="doc-encrypted-recovery-test-report"></a>
## Encrypted Recovery Test Report

### ATOM DB 0.4.0 — explicit encrypted recovery test report
Base published main 4ccf43923f11a478e29f524e6036628c02a8b996; tree b71b6d2c18f8122ffe3b5872a3d5ea5f551c1356. The engine version and native v1/v2 and protected ATOMENC1 file layouts are unchanged. No production readiness certification.

#### Executed tests
- Linux x86_64 Rust 1.90.0: CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --test encrypted_recovery -- --test-threads=1; 6 passed, zero failed, 16.36 seconds.
- Linux full frozen source CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline -- --test-threads=1: 55 passed, 0 failed, 3 intentional child-abort helpers ignored (parent tests invoke them successfully). Unit 5, backup 4, encrypted compaction 4, encrypted live 7, encrypted recovery 6 (15.60s), prepared 4, relational 6, storage 19.
- Windows full frozen candidate, real Dell PC x86_64-pc-windows-msvc Rust 1.99.0, same release LTO=false/codegen-units=8 and locked offline test command: 55 passed, zero failed, 3 child helpers ignored; unit 4, backup 4, compaction 4, encrypted live 8 (Windows mandatory-lock test), recovery 6 (9.29s), prepared 4, relational 6, storage 19. All six changed/new source/test file hashes matched byte-for-byte between Linux and Windows candidate; read-only exclusive recovery lock and concurrent ordinary lock conflict tests passed.
- Six explicit recovery tests: damaged latest header with selected older generation and source unchanged; damaged older header with latest selected; healthy slots still require explicit generation and report possible loss for older selection, concurrent source lock refusal; truncated committed data excludes newer candidate, authenticated empty surviving single slot recovered; a header candidate with corrupt reachable encrypted overflow page fails without output/stage; selected relational schema/table IDs/empty table and Unicode rows restored without later table/snapshot. Wrong/missing credentials, mode mismatch, explicit nonexistent generation, same/existing destination rejection, fresh salt/identity and source bytes verified. Simulated byte corruption/truncation only, not actual power-loss certification.
- Linux actual CLI smoke: created protected raw source with two committed generations, deliberately altered latest encrypted header slot after close; normal open/check refused authentication; inspect-recovery reported slot 0 unauthenticated, slot 1 authenticated candidate generation 1. Explicit generation 2 recovery failed without creating destination. Generation 1 recovery produced new protected database, reported possible later commit loss, check returned one row, Myanmar value exact, later key absent; source SHA256 identical before/after all recovery attempts. Exit 0 for entire smoke requiring expected refusal paths.

#### Remaining limitations
Inspection authenticates slot metadata + available committed range, not every reachable page. Selection and full compacted verified copy occur in a fresh locked read-only source session. No latest-generation guarantee when a bad slot is unavailable; no automatic fallback or in-place repair; no adversarial replay/rollback prevention, arbitrary corrupt-page reconstruction or power-cut certification. Real Android/macOS device tests, hostile-file fuzz testing, independent security audit, WAL/PITR and server/distributed recovery remain pending. No new performance or large-scale recovery benchmark claimed. See SECURITY_DETAILS.md.


---

<a id="doc-fuzz-property-report"></a>
## Fuzz Property Report

### Seeded mutation fuzz and model-based property regressions (0.4.0)

Base exact private main 933a624168f8558a26c761a5493df5e87ffabb27,
tree c9582af10653e5abb7eb9c3b6b53f20f038b46de. No external engine or
dependency change, no product/storage format bump. Linux x86_64 Rust 1.90.

#### Actual deterministic mutation campaigns

Command (release, locked offline):
    CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --lib seeded -- --test-threads=1 --nocapture

Final five mutation tests passed, zero failed, 37.51s. Fixed non-crypto
PRNG seeds, valid encoded corpus plus bounded arbitrary bytes and mutations
(insertion, deletion, bit flips, zeros, 0xff). These are actual in-process
mutation fuzz campaigns, not coverage-guided libFuzzer/AFL or proof of
absence of panics under arbitrary inputs. No attacker access or external
system test; synthetic disposable inputs only.

| Campaign | Seed (hex) | Mutations | Accepted format | Rejected |
|---|---|---:|---:|---:|
| Native header | addb519f72460153 | 100000 | 44056 | 55944 |
| Native page | same | 100000 | 42577 | 57423 |
| Anchor bytes + hex | 1441aabd53ff7201 | 100000 | 24554 binary format | 75446 binary |
| Actual encrypted journal AEAD | same | 20000 | 0 | 20000 |
| Typed row | 9981ba4f260cde73 | 100000 | 2739 | 97261 |
| Catalog incl numeric/text indexes | same | 100000 | 1027 | 98973 |
| Numeric posting descriptor | same | 100000 | 1243 | 98757 |
| Text hash bucket descriptor | same | 100000 | 9448 | 90552 |
| SQL token/parser/prepare | 7410abd8993cfe12 | 100000 | 4331 tokenized / 2042 parsed statements | 98761 rejection events |
| Actual SQL execution rollback scripts | 1432a1fefaa91772 | 2000 | 37 successful rollback | 1963 rejected |

Total 822,000 mutation inputs; anchor hex and SQL prepare additionally
exercise secondary parser on each input. SQL tokenization, statement
counts and rejection events are different stages (not exclusive totals).
Accepted formats are not a security certification or proof that the
bytes are authorized. Native header/page mutation explicitly recomputes
CRC on half matching-size cases, exercising deeper structural parser
rather than only rejecting checksum mismatch; checksum is not crypto.
All accepted decoded native pages/metadata re-encode and re-decode, all
accepted typed rows and index descriptors roundtrip exact bytes or
semantic catalog equivalence. SQL parser asserts progress on successful
statement. 2k actual SQL executions wrapped in BEGIN/ROLLBACK on a
disposable DB; integrity checked every attempt, original row unchanged,
no second record or published mutation. AEAD mutations use real file
cipher/nonce/tag, not a simulated authenticator. Anchor format acceptance
only parses public token; trusted external digest still required.

#### Defensive decoder changes

Native header rejects wrong physical length before indexing, generation
zero with nonzero root/pages/count (impossible initial committed state),
and checked file-length overflow. Page decoder rejects zero ID and
unsupported physical page length before indexing. Previously internal
callers normally supplied exact fixed-size blocks; added guards make
decoder robust to directly malformed inputs. Existing encoded format and
valid old DB snapshots unchanged. Fixed-size targeted regression below.

#### Actual seeded model-based properties

Command:
    CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --test property_model -- --test-threads=1 --nocapture

Two passed, zero failed, 10.97s.
- Raw 8 fixed seeds, 800 transaction attempts, 8,000 randomized put/delete/
  get operations over plain and encrypted databases, page sizes 4/8/16/32 KiB,
  bounded dirty/read buffers, random values including overflow and empty
  values, u64::MAX IDs. 591 committed / 209 rolled back, 32 actual reopens.
  Compare exact all records and integrity to independent in-memory
  BTreeMap oracle periodically, after reopens and final state.
- Indexed relational 4 fixed seeds, 400 transaction attempts, 1,600
  randomized inserts/updates/deletes, nullable numeric/text values, Myanmar
  text, emoji, distinct composed/decomposed UTF-8, unique numeric and
  nonunique numeric/text indexes. 296 commits / 104 rollbacks, 16 reopens,
  up to 20 deliberate unique-index conflict rollback checks. Compare
  exact table rows and numeric posting/text equality membership to
  independent BTreeMap reference periodically, after reopens and final.
  All checked integrity and index invariants passed.

These are deterministic generated-model properties, not an exhaustive
formal proof or proptest shrinking framework. Reproduce with fixed seeds
in tests. Test-only PRNG not used for crypto or production randomness.
Safe fixed case limits and bounded sample input values; not a prolonged
memory exhaustion, billion-row, full filesystem fault, independent
security review or coverage-guided campaign. No new Windows/Android
runtime run this checkpoint (PC unavailable); earlier checkpoints only.

Full Linux release locked offline regression: 95 passed, zero failed, five intentional crash-child helpers ignored (their parent tests invoke them). Unit suite 21 passed including impossible generation-zero, short decoder lengths and file offset overflow guards; property integration two passed in 11.70s. All preexisting storage, crypto, snapshot, journal, ABI, SQL and index tests passed.


---

<a id="doc-fuzz-test-report"></a>
## Fuzz Test Report

### Coverage-guided fuzzing and hostile-file traversal hardening

Scope: ATOM DB 0.4.0, Linux x86_64, Rust 1.90.0 stable. No new external dependencies or existing DB engine. No source version bump. This is a bounded engineering checkpoint, not a production security certification.

#### Actual LLVM feedback-guided campaign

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

#### Hostile valid-CRC tree hardening

A static audit identified a real traversal-amplification weakness: duplicate child IDs in a valid-CRC inner page and shared empty-subtree DAGs could pass local checks and cause repeated traversal. Empty leaves remain legal after real deletes. Repairs in src/lib.rs:

- Reject repeated child IDs within a decoded inner node, including the leftmost child. Scratch is bounded by one page's pointer count.
- Recursive walk and verify_tree carry a decrementing per-tree budget equal to the committed page count; iterative RecordCursor carries the equivalent snapshot page budget. Exhaustion returns Corrupt. Existing depth limit remains.
- Preserve actual empty leaves left by delete-all and old on-disk page formats; no data rewriting, no identifier/version changes.

Public regression file tests/hostile_files.rs covers forged valid CRC headers, corrupt page shape, record-stream lies with valid CRC and rollback, local duplicate-child and cross-parent empty-DAG fixtures, and legitimate delete-all/reopen/scan/cursor.

Limits: the per-tree traversal budget prevents exponential amplification, but is not a complete global uniqueness proof across all different parent nodes where unreachable historical pages leave enough budget. Nonempty shared subtrees violate disjoint fence checks during full verification. Optional future hardening: enforce monotonic returned key order on direct walk (cursor already checks), and bounded/disk-backed global page ownership validation. A sparse huge file can still have a large committed-page budget; production admission size, deadlines and broader resource controls remain necessary. Coverage is limited to named public API targets; encrypted hostile opens (Argon2id cost), actual TLS sessions, and all private decoder paths are not part of this campaign. Existing seeded malformed-decoder, authenticated tamper and TLS tests are independent evidence, not included in campaign counts.

#### Actual focused hostile-file results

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

#### Managed/durable checkpoint regression

Executed `cd fuzz && ./run.sh 50000 9f3ce1a7842bd650` against current source; exit 0. 50,000 balanced inputs, 27,612 instrumented guards, 2,448 distinct reached guards, retained corpus 130 / 1,456,657 bytes, modes [7142, 7142, 7142, 7142, 7142, 7148, 7142], 54.721s, zero crashes; fresh offline build 3m09s. Same existing seven targets, not direct comprehensive fuzzing of new managed manifest or durable account journal (targeted hostile/crash tests cover those). See QA transcript.

#### PITR, point MVCC, distributed continuation regression

Executed `cd fuzz && CARGO_BUILD_JOBS=2 ./run.sh 50000 69c0a31e4f77412b` against current source (fresh native instrumented build, 2m07s); exit 0. 50,000 inputs balanced across existing seven targets, 28,007 instrumented guards, 2,443 distinct reached guards, 130 retained seeds / 1,644,296 bytes, modes [7142, 7142, 7142, 7142, 7142, 7148, 7142], 72.491s, zero crashes. This runs the same existing hostile-file/raw/relational/record-stream/SQL/remote-event coverage targets, not exhaustive new archive/marker/router fuzz coverage. Targeted new authenticated marker/redo tamper and process crash tests, distributed wrong-pin/identity/transport tests and point model regression supplement this campaign. No security certification.


---

<a id="doc-live-encryption-test-report"></a>
## Live Encryption Test Report

### ATOM DB 0.4.0 — live encrypted backing verified test report
Base source tree 6197bec10e41d7afeb8a8096e958f7a6bc2b2f7b (user's private main 1c565bd checkpoint). Native v1/v2 file formats preserved. Opt-in ATOMENC1 added; not production certification.

#### Executed regression
- Linux x86_64, Rust 1.90.0: `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline -- --test-threads=1`, final source including Windows fixture updates, exit 0, 45 passed, 0 failed, 3 intentional child-abort helpers ignored (parent tests invoke them successfully). Unit 5, backup 4, encrypted-live 7, prepared 4, relational 6, storage 19; encrypted suite 22.68s. An earlier 7/7 isolated run also passed before additional fail-closed downgrade guard.
- Windows x86_64-pc-windows-msvc, real Dell PC, Rust 1.99.0: `cargo test --release --locked --offline -- --test-threads=1` with release LTO=false and codegen-units=8, 45 passed, 0 failed, 3 intentional child-abort helpers ignored. Unit 4 (Linux-only Android flock shim test not compiled), backup 4, encrypted-live 8 (additional Windows mandatory lock direct-write rejection), prepared 4, relational 6, storage 19; encrypted suite 7.02s. The 11 new/modified source and test file SHA256 hashes were matched byte-for-byte against this frozen checkout. One benign unused OpenOptions test import warning. Windows test patch retains mandatory file-lock semantics rather than weakening engine locks.
- Encrypted tests exercise raw CRUD and overflow values, relational SQL at page sizes 8/16/32/64KiB (raw 4KiB), correct password/key and wrong/missing credential rejection, plaintext-open rejection, frame/header/nonce/tag/torn-header tampering, committed truncation, same-file header-slot swapping and independent-file data-page swapping, rollback and fresh nonce on reused page ID, process abort before commit, plaintext→encrypted migration, encrypted→new encrypted offline rekey, encrypted backup/restore and encrypted-origin plaintext-restore refusal. The direct Windows corruption fixtures close DB handles before deliberate writes, except tests that verify external locking rejection. No claims for adversarial same-position frame replay or whole-file rollback.
- Actual Linux CLI smoke with disposable credential files: create protected raw .atomdb (password + key file), put/get Myanmar UTF-8, stats (one record, 12,288 logical bytes, 16,504 physical bytes), encrypted backup, refuse plaintext restoration with no destination file, direct encrypted restore, check/get same UTF-8 value, create and migrate plaintext DB without removing it, read both source and encrypted destination, encrypted relational SQL CREATE/INSERT/SELECT Myanmar text and rel-check one table/one row. All expected checks passed.

#### Paired synthetic performance
Reproduce (Rust 1.90 Linux): `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo run --release --locked --offline --example encrypted_bench -- 100000`; repeat with 1000000 or 10000000. Same independent engine, 64-byte values, ordered sequential u64 keys, one sorted bulk transaction, actual syncs enabled, 4096-byte pages, one writer, 10,000 deterministic random reads after reopen, full sequential verification of every record. Encrypted create/open timings include Argon2id; measured insert excludes creation. Host AMD EPYC 7763, 9 reported vCPUs, ~9.7GiB RAM, Linux 6.18.64 x86_64, /workspace ext4 virtual block device /dev/vdb. Physical storage media not exposed; OS cache not explicitly cold/flushed, single run per mode/size, mixed shared cloud activity, no production or peer database performance claim. Peak RAM/CPU utilization not measured separately.

| Records | Mode | Create s | Bulk insert s | Insert/s | Open s | Logical bytes | Physical bytes | P50 us | P95 us | P99 us | Max us | Full verify s |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
|100000|plain|0.000068|0.029618|3376346.87|0.000034|8953856|8953856|2.144|12.273|27.391|640.874|0.037033|
|100000|encrypted|0.417960|0.062074|1610977.17|0.449886|8953856|9045392|2.374|21.771|29.065|964.904|0.060807|
|1000000|plain|0.000047|0.367099|2724064.22|0.000084|89411584|89411584|8.045|16.371|131.677|2784.177|0.253275|
|1000000|encrypted|0.295808|0.747109|1338492.21|0.607309|89411584|90288840|15.960|88.477|289.104|7310.431|0.721652|
|10000000|plain|0.000046|8.392292|1191569.58|0.000099|893960192|893960192|10.329|102.633|395.657|10316.004|3.685054|
|10000000|encrypted|0.706611|14.854144|673212.81|0.418887|893960192|902694368|17.012|141.475|371.308|8383.553|6.709782|

Every record in each Linux workload (100k, 1M, 10M per mode) was independently read and byte-verified after insertion. No 100M/1B encrypted run performed here; 100M paired datasets would exceed available cloud workspace.

Windows paired benchmark performed on real Dell PC, Intel Core i7-12700H (14 cores/20 threads), 16GB RAM, Netac NVMe 1TB, Windows 11 Pro 10.0.26200, Rust 1.99.0. Same synthetic single sorted durable bulk transaction (4KiB pages, 64B value), warm OS cache not forced cold, one measured run per workload/mode. Exact full record verification passed.
| Records | Mode | Bulk insert s | P95 us | P99 us | Physical bytes | Create s | Open s |
|---:|---|---:|---:|---:|---:|---:|---:|
|100000|plain|0.047696|8.2|18.4|8953856|0.001311|0.006612|
|100000|encrypted|0.042062|14.5|27.9|9045392|0.103052|0.124843|
|1000000|plain|0.285630|15.0|36.2|89411584|0.001103|0.010814|
|1000000|encrypted|0.357162|21.8|42.9|90288840|0.108289|0.114818|
|10000000|plain|2.142393|23.7|46.5|893960192|0.001111|0.019761|
|10000000|encrypted|3.244914|32.1|56.0|902694368|0.113961|0.137614|
|100000000|plain|26.862727|279.1|495.1|8939425792|0.001282|0.013340|
|100000000|encrypted|29.929540|270.3|467.9|9026728968|0.106480|0.129638|

Windows 10M exact full-value verification: plaintext 1.804299s; encrypted 2.953859s. Insert throughput 4.667M/s plaintext versus 3.081M/s encrypted. Encrypted physical bytes ~0.98% larger. Both exact 10M records verified.

Windows 100M exact full-value verification: plaintext 20.472934s; encrypted 31.602914s. Insert throughput 3,722,630.22/s plaintext vs 3,341,180.63/s encrypted; same 64B values, one sorted durable bulk commit, 4KiB pages, 10,000 random reads, same hardware, OS cache not explicitly flushed, one run per mode. Lookup P50/max 46.3/1812.2us plaintext and 56.5/3570.1us encrypted. File storage overhead 87,303,176 bytes (~0.977%); every one of 100,000,000 values verified in each mode. All disposable DBs were removed by the benchmark's temporary directory lifetime. No measured billion-record result. Reproduce with `cargo run --release --locked --offline --example encrypted_bench -- 100000000` (set `CARGO_PROFILE_RELEASE_LTO=false` and `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8` to match).

Actual Windows CLI smoke (standalone built from exact tested source): create encrypted database using password and optional key-file fixture, put/get/check, backup, encrypted restore, get same value. All commands succeeded; plaintext marker absent from both DB files and archive.

These are synthetic results, not general speed guarantees; measured encryption overhead differs by hardware and workload. macOS and actual Android device live encryption, independent cryptographic review, full fault injection/real power-cut tests and anchored anti-replay remain open.

Measurement-media clarification: Linux benchmark examples use std::env::temp_dir() via tempfile, not a pathname explicitly pinned to /workspace. The ext4 /workspace description is host context, not proof of the actual temporary benchmark media; that earlier run did not separately record the temp filesystem. The current later Linux text benchmark confirms TMPDIR=/tmp on tmpfs. These prior Linux times are synthetic local-temp-file measurements, not evidence of NVMe or persistent disk durability. Windows physical NVMe results are separately reported.


---

<a id="doc-managed-dek-rotation-test-report"></a>
## Managed Dek Rotation Test Report

### Actual managed DEK rotation and recovery verification

Linux x86_64, Rust 1.90 release, server-pq/AWS-LC. Existing native storage format and version 0.4.0 unchanged. Managed relational epoch directory and wrapped file credentials opt-in, Unix directory durability required.

Executed focused native unit command:
`CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 CARGO_BUILD_JOBS=2 cargo test --offline --locked --release --features server-pq --lib managed_rotation::tests -- --test-threads=1 --nocapture`

**6 passed, 0 failed, 2 ignored** (intentional child-abort entry points exercised by parent); 62.80s. Verified independent fresh data key material (old/new unwrapped DEKs compared in test only), same database identity, exact old disk bytes preserved, old snapshot readable on newly encrypted physical pages, stale optimistic commit conflict, old journal ciphertext fails under fresh key, prior exact anchor stale, new anchor verified, FK/index integrity and Unicode, legacy ATOMENC1 import, external checkpoint replay rejection, manifest tamper and no-overwrite checks. Real child abort stages before manifest rename, after rename, after directory sync, before journal intent, after intent, after header publication; successful explicitly inspected intended journal recovery into fresh-DEK epoch, exact intended rows/schema, original DB/WAL byte-for-byte preserved, wrong generation/old credentials denied. Real concurrent writer 50 inserts across serialized fresh-key cutover, exact 52 total rows after reopen.

Executed `cargo build --offline --locked --release --features server-pq --lib --bins` and `python3 tools/qa/managed_dek_e2e.py`, actual server using genuine generated ML-DSA-65 X.509 chain and AUTH3 owner proof. **PASS:** same already authenticated TCP client remains usable after trusted local operator fresh-DEK rotation, exact Unicode CRUD before/after, stale retry epoch rejected, old epoch file hash unchanged; on actual server restart, new storage credential opens managed current, old credential rejected; original file remains recoverable using historical credentials. Remote account key and DB identity unchanged.

Executed `python3 tools/qa/managed_local_sdk_e2e.py` **PASS**: C ABI through real Python ctypes, managed encrypted database, 64-bit maximum ID, exact Unicode, new key with external DB key file, epoch CAS, old credential denial, reopened minimum checkpoint and exact result integrity. Unix-only managed API reports explicit unsupported on Windows. No user DB test.

#### Actual large-scale managed rotation

`cargo build --offline --locked --release --features server-pq --example managed_rotation_bench`, actual disposable directory on ext4 in shared cloud VM, Intel Xeon Platinum 8573C, 10,206,444KiB visible RAM, other builds/tests running. Synthetic relational rows id+64-byte BLOB, journaled commit, no indexes in this workload. One new epoch, fresh DEK, two passes over committed logical page bytes plus native semantic check, exact reopened row scan; previous epoch file retained. Measurements include full quiesced operation, not zero downtime.

| Records | Native committed pages | Source/new bytes each | Insert s | Full quiesced rekey s | Reopen s | Exact post-reopen verification s | Peak child RSS KiB |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 100,000 | 2,513 | 10,406,136 | 0.173325 | 2.263158 | 0.831418 | 0.220998 | 67,208 |
| 1,000,000 | 25,102 | 103,834,240 | 2.430830 | 7.586679 | 1.149680 | 3.136518 | 67,424 |
| 10,000,000 | 250,988 | 1,038,098,736 | 21.266035 | 42.181541 | 0.813505 | 20.349343 | 67,424 |

Each count exactly verified; peak child RSS is aggregate maximum so far across the sequential subprocesses, not OS file cache. 10M operation 87.277s wall including init, import, rotation, reopen and verification. 100M fresh DEK rewrite would require retaining at least two 10+ GB epoch files, beyond free cloud space; not executed. 1B not claimed. Reproduce with TMPDIR on a dedicated volume; test results not comparative throughput guarantees. Quiesced time is an explicit production latency limitation; use maintenance window/backpressure for large rotation. No hardware power-loss proof, no secure erasure or adversarial rollback guarantee unless caller independently retains checkpoint and exact anchor. Old retained epoch files remain sensitive historical material.

#### Combined deployed-service boundary regression

Executed `python3 tools/qa/durable_auth_managed_e2e.py`, `python3 tools/qa/managed_local_sdk_e2e.py`, and `python3 tools/qa/managed_dek_e2e.py` against the final release executable/shared library. All exit 0. Strict PQ certificate and account key authentication, two actual DEK cutovers, durable AUTH3 live revocation, old configuration startup rejection after restart, and current checkpoint acceptance verified. Four already authenticated developer clients concurrently committed 200 prepared transactional inserts and exact per-row readback across the second DEK cutover. After restart, all 202 expected rows matched exactly, including Myanmar text; no stale owner key login. Default server auth inflight/rate limits remained unchanged; the fixture establishes sessions sequentially within the five-attempt window before concurrent requests. Python wheel freshly installed offline without library override also passed exact encrypted create/query/rekey/reopen. This does not imply nonblocking rekey at scale.


---

<a id="doc-owner-key-test-report"></a>
## Owner Key Test Report

### Owner-key authentication test report (development)
Rust 1.90, release, Linux x86_64, server-pq, AWS-LC ML-DSA-65. Scoped tests: 25 passed, zero failed (15 relational TLS, 9 raw TLS, 1 detached signature). Newly tested real raw and relational server fixtures enforce password + private-key proof, deny password-only mutation, wrong key/password/database pin, duplicate enrollment, incomplete key store, mismatched DB store, legacy-store strict-server fallback, captured proof replay on a fresh TLS connection, reader writes and private-table reads. Authorized admin write/check and legitimate reader reads pass. No private key stored in verifier store.

An independent CLI fixture generated ML-DSA-65 PKCS#8 DER using OpenSSL 3.5.10, exported its raw public key, created encrypted DB, pinned native identity, created strict AUTH3 users file, started actual hybrid TLS server, used CLI key-login with put/get/check and verified password-only client rejected. This was a local isolated test, no user data or public deployment. Classical feature cargo check passed; classical server does not enable AUTH3. Full owner/admin separation, online revocation/role change, mandatory post-quantum certificate policy, trusted device key storage and cross-platform runtime tests remain pending.

Full Linux release server-pq regression: 221 passed, zero failed, six intentional crash-child helpers ignored.


---

<a id="doc-pq-certificate-policy-test-report"></a>
## Pq Certificate Policy Test Report

### Strict PQ certificate policy — executed validation

2026-12-26, Linux x86_64 development checkpoint; ATOM DB 0.4.0 unchanged.
OpenSSL 3.5.10 (1 Dec 2026) exposes ML-DSA-65. Rustls 0.23.49 with
AWS-LC and native independent storage. No public listener, external
paid infrastructure or production/security-certification claim.

#### Source

- `src/pq_tls_policy.rs`: strict ML-DSA-65 provider, bounded certificate
  profile checks, standard WebPKI chain/name/validity/handshake verification.
- `src/server.rs`: strict server and client entry points; TLS 1.3,
  hybrid-group and cipher checks retained.
- `src/bin/atomdb-server.rs`: explicit strict certificate CLI selectors.
- `src/ffi.rs`, `include/atomdb.h`: separate strict C ABI open symbol.
- `sdk/python/atomdb.py`: explicit `require_pq_cert=True`, no fallback.
- `tests/pq_certificate_policy.rs`: actual generated PQ and mixed/classical
  certificate chains and loopback network tests.
- `tools/qa/pq_certificate_sdk_e2e.py`: standalone developer smoke through
  the native shared library and actual CLI.
- `SECURITY_DETAILS.md`: reproduction, examples and limitations.

#### Actual commands and results

With the existing Rust 1.90 toolchain, cached dependencies and
`CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8`:

- `cargo check --offline --locked --features server-pq --lib --bins --tests` —
  PASS, 24.13s (before final test additions).
- `cargo check --offline --locked --features server --lib --bins` —
  PASS, 34.48s.
- `cargo check --offline --locked --no-default-features --lib --bins` —
  PASS, 3.81s.
- `python3 -m py_compile tools/qa/pq_certificate_sdk_e2e.py` — PASS.
- `nm -D target/release/deps/libatomdb.so | grep atomdb_remote_open_pq_cert` —
  actual exported native symbol present.
- `python3 tools/qa/pq_certificate_sdk_e2e.py --library target/release/deps/libatomdb.so` —
  PASS using release binaries. Output:

```
PASS: ML-DSA-65 TLS certificates, hybrid TLS, bound owner key login, Python C ABI CRUD, wrong/mixed roots and wrong hostname rejected, strict CLI query
verified_tables=1 verified_rows=1
```

The initial standalone run passed the Python native protocol/CRUD checks but
had an overly strict CLI rendering assertion for literal Burmese inside
Rust Debug formatting. Corrected that assertion to check the ASCII marker
and final CLI completion; the Python query still verifies the full Burmese
string exactly. The complete rerun above passed.

The standalone smoke:
1. Creates an encrypted, journaled relational DB and table.
2. Generates separate ML-DSA-65 CA/server/account keys with OpenSSL.
3. Provisions a DB-pinned account verifier store.
4. Starts the actual command-line relational server on loopback with
   `--strict-pq-certs --require-owner-keys --rel-journal`.
5. Connects with the Python SDK and actual C ABI, executes a typed INSERT and
   exact Unicode SELECT. A classical root, mixed trust bundle, and wrong
   hostname are rejected (no fallback).
6. Uses the strict CLI prefix together with the account-key prefix to read
   the same record.
7. Stops the QA server and reopens the local engine for full integrity
   validation (one verified table and one verified record).

Tested local developer artifacts from this standalone run:
- `target/release/deps/libatomdb.so` (5.7 MiB),
  SHA-256 `7a3300f57ad97c7ebd42968f3e777d8b3a16dc4e223726355423da1f4dd5e644`.
- `target/release/atomdb-server` (6.2 MiB),
  SHA-256 `d2ab3718f97f183425cfc637896ce1d611deb912f688455067c93411caa98afe`.

These are actual development binaries used for the SDK test, not a released
cross-platform package. Concurrent repository development can supersede
them; rebuild from the final exact source and rerun the smoke before packaging.

#### Actual focused release integration test

`cargo test --offline --locked --release --features server-pq --test pq_certificate_policy -- --test-threads=1`

```
running 2 tests
test real_strict_mldsa65_three_certificate_chain_pq_account_auth_and_crud ... ok
test strict_policy_rejects_classical_mixed_extra_wrong_anchor_and_key_without_fallback ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 23.04s
```

Actual OpenSSL-generated CA/intermediate/leaf ML-DSA-65 chains, encrypted
raw and relational engine servers and real AUTH3 private-key proof were used.
The positive integration test exercises strict native client raw CRUD,
database-pinned relational login, exact Burmese SQL data and the strict
C ABI open/query/close functions. Wrong owner key and wrong hostname fail.
The negative test rejects RSA-only, RSA-signed PQ, PQ-signed RSA, mixed
intermediate, extraneous classical certificate, ML-DSA-44, mismatched
private key, wrong independent PQ CA, mixed roots and the legacy RSA
endpoint. Corrupted ML-DSA certificate signature is rejected by WebPKI even
with valid algorithm tags and matching public key. Legacy hybrid TLS
with classical/mixed PKI remains operational via the explicit old profile,
while strict clients cannot downgrade to it.

Focused compiled integration-test artifact:
- `9b1d49cf496090c47c67511abc41bc5cfdb7b08e9b39bd967abb0dcd657ea942  target/release/deps/pq_certificate_policy-6a3be66dcd24fb47`.


---

<a id="doc-pq-test-report"></a>
## Pq Test Report

### Post-quantum transport and detached signatures verification

Development validation on Linux x86_64 with Rust 1.90, Rustls 0.23.49 and AWS-LC-RS 1.20.0, release, no external network listener. Full Linux release regression with server-pq: 219 passed, zero failed, six intentional crash-child helpers ignored. Classical server profile separately passed cargo check. All scoped native tests passed: 14 relational TLS (actual authenticated connection, typed SQL, ACL, concurrency), 8 raw TLS (including CLI, certificate/hostname denial, auth limits, wire capture, actual hybrid negotiation and classical-only downgrade denial), and 1 ML-DSA-65 detached signature test. The latter streams a 1 MiB+7-byte fixture, verifies pinned owner key/database identity/sequence, rejects wrong key, changed data, truncated data, changed manifest and insufficient freshness. No proprietary cryptographic primitive. TLS test certificate fixtures are classical; no post-quantum certificate-policy guarantee. Native Windows/Android/Apple builds of the optional PQ feature are not yet verified.

Commands:
```
cargo test --offline --locked --release --features server-pq --test pq_identity --test tls_server --test relational_tls_server -- --test-threads=1
cargo test --offline --locked --release --features server-pq -- --test-threads=1
```


---

<a id="doc-relational-journal-test-report"></a>
## Relational Journal Test Report

### Authenticated relational commit-intent journal verification
Linux x86_64, Rust 1.90, release, encrypted database. Existing raw journal and new relational journal focused tests: 7 passed, 2 deliberately ignored subprocess helpers. Actual child process abortion before intent, after intent, after header publication. Ordinary open denied pending intent; inspect verified exact generations, rows/tables; explicit new destination restored exact Unicode row updates, unique index behavior and counts, wrong requested generation refused, wrong raw mode refused, tampered intent refused, replay protection previously tested for raw journal. Source and intent bytes unchanged. Before intent crash preserved prior state. Normal commits/failed mutation rollback and hard-linked file refusal verified. C ABI integration 11/11 (including journal flag, relational SQL/close/reopen); relational TLS integration 15/15; actual CLI smoke strict ML-DSA key-login relational server with --rel-journal performed SQL commit, read, clean sidecar and reopen persistence. Python migration 5/5 regression. Classical server cargo check passed.

#### Reproducible benchmark
`python tools/benchmarks/journal_bench.py --library target/release/libatomdb.so --rows 100000 1000000` after building native library. 1000 rows per committed batch, synthetic two-column unsigned ID / signed integer, one unique integer index, each exact row checked, native integrity check, reopen last row. Same plaintext workload and encryption, both final physical sizes match. Shared Linux environment/temp filesystem with concurrent compilation/regression; not controlled SSD/power-loss durability comparison.

| Rows | Journal | Insert s | Index s | Verify s | File bytes | Peak RSS KiB |
|---:|---|---:|---:|---:|---:|---:|
|100000|off|1.119389|0.562725|0.395650|13231024|83672|
|100000|on|1.042452|0.585408|0.321526|13231024|83728|
|1000000|off|9.980132|10.572603|3.872540|132575304|93848|
|1000000|on|10.649780|9.917228|3.317280|132575304|93920|

All rows validated exactly in each run. Peak RSS is per Python benchmark process cumulative maximum. This is scoped authenticated commit-intent WAL functionality, not general logical WAL/PITR or full multi-writer MVCC. Windows/Android/macOS journal runtime not validated in this release.

Full Linux release server-pq regression: 224 passed, zero failed, seven intentional crash-child helpers ignored.


---

<a id="doc-rollback-anchor-test-report"></a>
## Rollback Anchor Test Report

### Exact externally trusted rollback anchor verification (0.4.0)

Base exact private main d3a488c740e74258d7690b3cbb329ba1d3f1a97e,
tree aed6e4913025c58116dec8fe291b04537431660f. No storage format or product
version bump; existing RustCrypto BLAKE2b dependency. No external engine.

Actual Linux x86_64 Rust 1.90.0 release locked offline:
- cargo check --locked --offline passed.
- CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8
  cargo test --release --locked --offline --test rollback_anchor --
  --test-threads=1: 5 passed, zero failed, one intentionally ignored child
  abort helper executed by parent test; 13.99s.
- Whole-file rollback: captured prior and current trusted anchors, restored
  genuine old ciphertext snapshot; ordinary authenticated DB open accepted
  old data, current trusted anchor refused it. Stale checkpoint on newer DB,
  wrong password, different random identity refused; authentic current
  token and file reopened exact values. Explicitly replaying both old
  file and old token demonstrates external trust necessity.
- True same-location authenticated frame replay: an aborted dirty-write
  produced valid ciphertext, subsequent transaction reused physical page
  location with new nonce. Replaced current frame with valid earlier aborted
  ciphertext. Ordinary encrypted full structural check accepted and read
  changed value; exact trusted anchor rejected digest mismatch. Genuine
  restored frame accepted exact value. No simulated hash-only fixture.
- Serialization exact roundtrip, missing/malformed/tampered checkpoint,
  bounded token file, truncated file/altered authenticated header fail
  closed, plain DB rejected. Appended uncommitted tail excluded from hash
  and unchanged by verify.
- Actual child process abort prior to commit preserves earlier anchor and
  leaves uncommitted value absent; abort after durable commit but before
  external token update rejects stale checkpoint and ordinary recovery
  verifies newly committed exact value. Demonstrates availability caveat.
- Relational indexed Myanmar duplicate data: checked source unchanged
  after encrypted backup/restore and non-destructive encrypted compaction/
  rekey; both destinations fresh identities, reject old token, accept their
  new exact anchors and verify same table/row counts.
- Windows/Android exact new checkpoint not executed; PC disk exhausted.
  Prior platform evidence applies only earlier code; Apple not verified.

Actual CLI smoke: create encrypted raw DB, Myanmar value, capture anchor hex,
verify generation 1, commit newer record, stale token rejected, missing token
file rejected; encrypted relational create/SQL and anchor capture/verify
generation 1 passed. No untrusted token automatically generated by verify.

#### Actual encrypted raw checkpoint benchmark

Linux x86_64 AMD EPYC 7763 virtual host 9 reported vCPUs ~9.7 GiB memory,
Rust 1.90, release no-LTO/8 units. Temp files TMPDIR=/tmp memory-backed
tmpfs (not physical disk or persistent power-loss evidence), 4 KiB logical
pages, 64-byte values, one sorted bulk durable commit; OS cache not forced
cold. Capture and anchored open both include full structural check plus
exact ciphertext digest; open includes KDF. Independent full exact read
verified every expected record. Single runs, no universal performance claim.

| Records | Committed ciphertext bytes | Bulk insert s | Capture/check/hash s | Anchored open/hash/check s | Exact value scan s |
|---:|---:|---:|---:|---:|---:|
|100000|9045392|0.060650|0.090816|0.368049|0.050097|
|1000000|90288840|0.683439|0.908344|1.179029|0.531037|

Reproduce: CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8
cargo run --release --locked --offline --example rollback_anchor_bench -- 1000000.
No 100M/1B anchor test; O(committed bytes), 1MiB digest buffer, semantic
integrity check costs as described. Full Linux release locked offline regression: 77 passed, zero failed, four intentional crash helper ignores (executed by parent tests), anchor integration 5 passed in 16.48s in full suite; all preexisting raw/relational storage, crypto, recovery, index, prepared and native FFI tests passed.


---

<a id="doc-rotatable-credentials-test-report"></a>
## Rotatable Credentials Test Report

### Optional ATOMENC2 credential rewrap actual verification (engine 0.4.0)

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

#### Actual live credential rewrap benchmark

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


---

<a id="doc-secure-relational-tls-server-test-report"></a>
## Secure Relational Tls Server Test Report

### Relational TLS verification (0.4.0)

Isolated Linux x86_64 Rust 1.90.0, locked offline dependency resolution, release LTO disabled/codegen-units 8. Local synthetic encrypted data and one-day ephemeral OpenSSL CA/server certificates, never production secrets. No listener exposed publicly. Exact raw TLS parent tree 4f55014c97e176bd5be1981141441db1f6821a59.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline --features server -- --test-threads=1
cargo check --locked --offline --no-default-features
cargo tree --locked --offline --no-default-features
```

Focused actual relational TLS integration initially 3/3 (12.88s). Final source additionally adds bounded verifier output, independent client result limits, typed frame mutation tests and CLI. Actual integration assertions cover typed Burmese text, signed/unsigned integers including maximum u64, blobs, real TLS distinct ALPN and wrong hostname, parsed ACL denial for unauthorized/missing table, case normalization, rejection of unsupported quoted syntax, typed parameter injection as literal text, legacy empty ACL, read-only write denial, writer DML, admin all table scope but no remote DDL, row/byte/frame limits, cancel, precommit rollback after result budget, concurrent serialized DML and exact row count.

Seeded wire fuzz: 100,000 request and 100,000 event mutations, valid decoded requests exact re-encode, invalid rejected without panic. This is deterministic mutation testing, not coverage-guided fuzzing.

Separate actual executable smoke: create encrypted relational DB, locally create table with Myanmar fixture and index; new private verifier store via users-create-rel, serve-rel ephemeral loopback, client-sql reads exact typed Burmese value from text-file (CLI Debug prints combining mark as Unicode escape; assertion decoded that escape), readonly DELETE fails status 4. Verified exact row and final completion. Fixture resources cleaned afterward.

Default embedded cargo check passed (3.53s); default dependency tree contains neither Rustls nor ring. This milestone has no new Windows, Android or Apple runtime evidence; earlier verified platform work is unchanged but is not proof of these new networking features.

No throughput benchmark was performed for this checkpoint; no server scalability, full query cancellation, distributed SQL or production-readiness claim.

#### Final exact source full regression

114 passed, 0 failed, 6 intentional crash-child helpers ignored. Final relational TLS group 3/3 in 16.86s; previous raw TLS group 7/7 in 29.81s; core unit group 25 passed, 2 intentional child helpers ignored in 51.56s. All previous security, storage, relational, index, FFI, rotation, recovery, rollback anchor, snapshot and property tests passed in the same full release run. Release compilation 72 seconds.


---

<a id="doc-secure-tls-raw-server-test-report"></a>
## Secure Tls Raw Server Test Report

### Actual secure TLS raw server verification (0.4.0)

Base private main a714c0a695d301e418b7f05a59dfd124b9575730,
tree ce12bd5629de51283acc35139410972dc6741ff9. Optional server feature
(default off), existing embedded engine storage formats unchanged.
Pinned stable Rustls 0.23.49 (registry available stable patch), PEM 2.2.0,
locked ring 0.17.14, webpki 0.103.17, Rustls classical provider;
no post-quantum/production claim. Linux x86_64 Rust1.90 locked offline.
Actual test certificates generated by OpenSSL 3.5.10, ephemeral synthetic
CA and server leaf SAN localhost/IP, wrong independent CA. No public
deployment or real user credentials.

- cargo check --locked --offline --features server passed. Initial
  classical provider deprecation warning due no PQ support; localized
  allow with documentation that classical ring intentionally selected.
- cargo check --locked --offline --no-default-features passed;
  cargo tree -e normal --no-default-features no rustls/ring.
- Final secure integration before CLI additional test: six passed, zero
  failed in 17.14s. Earlier same network campaigns passed twice 18.53s
  and 17.65s.
- Actual TLS13 loopback client verified presented leaf against trusted
  CA and target hostname. Wrong CA and wrong hostname rejected. Strict
  ALPN. Anonymous command denied; wrong password and unknown username
  generic denial after bounded Argon2id verify. Reader GET allowed,
  PUT/DELETE/CHECK denied; writer GET/PUT/DELETE full u64 ID and exact
  data, CHECK denied; admin integrity count allowed. Malformed command
  shape, pre/post-auth oversized frame rejected. GET of existing value
  above configured response bound rejected without reading overflow blob.
  Non-TLS plaintext attempt not accepted.
- Actual TCP proxy captured encrypted network bytes in both directions;
  neither exact fixture password nor exact fixture record payload
  appeared, actual exact PUT/GET succeeded. Audit file no password/value
  or wrong-password payload; auth denial, role denial, mutation intent/
  outcome and malformed frame metadata observed.
- Actual max-one concurrent connection rejection, release/reconnect
  after disconnect; per-IP third attempt denied under max-two policy;
  four simultaneous TLS authenticated clients with max-one Argon2
  inflight show both success and BUSY. No plaintext auth store; strict
  PHC parameter tampering (unbounded memory, wrong algorithm) and
  Unix permissions refused.
- Absolute frame deadline: deliberately send only three length bytes
  at gaps shorter than idle timeout; server closes before fourth
  byte/idle deadline, releases slot, next verified client succeeds.
- Focused internal 2 tests passed: bounded rate-map capacity/expiration
  and resource option invalid combinations; bounded audit segment,
  existing file untouched/new-file-only, overflow stop at cap.
- Windows/Android/macOS/iOS server runtime untested; PC unavailable.
  No internet listening, no external DB, no production TLS or security
  certification.

Final actual TLS integration 7 passed zero failed, 23.30s standalone,
including real command-line process: new verifier store, child server
bind 127.0.0.1:0, authenticated verified TLS CLI client-put/get/check,
stop own server, encrypted DB reopen exact payload. No public bind.
Final exact full release locked offline with --features server:
110 passed zero failed, six intentional crash-child helpers ignored
(parent tests invoke them); TLS integration seven passed in 21.32s.
All preexisting embedded storage/crypto/rotation/journal/snapshot/
anchor/fuzz/property/index/SQL/ABI tests passed. Prior full suite also
passed, exact final full rerun after CLI change confirmed. No server
feature enabled by default.


---

<a id="doc-security-upgrade-test-report"></a>
## Security Upgrade Test Report

### ATOM DB 0.4.0 — tested security and query checkpoint
Base commit 0b5d7ba19c062f273fc6f640c54f52aa698abd5e. Existing v1/v2 format readers retained. No production/release certification.
Test environment: x86_64 Linux cloud, Rust 1.90.0 (1159e78c4), disposable local synthetic data. No paid infrastructure. No tests on the user’s live data.

##### Executed tests
- `cargo test --release --test backup -- --test-threads=1`: first version of backup slice, 4 passed, zero failed; test runtime 11.31 seconds (initial dependencies built).
- `cargo test --release --offline -- --test-threads=1`: revised slice with explicitly zeroized KDF working memory, 34 passed, zero failed; 2 ignored intentional child-abort entrypoints invoked by passing recovery parent tests. Unit 5, backup 4 (10.11 s), relational 6, storage 19.
- Actual CLI executable smoke: raw CREATE/UTF-8 PUT/backup/verify/restore/check, `cmp` exact bytes 12,288; relational CREATE/SQL UTF-8 INSERT/rel-backup/verify/restore/rel-check, `cmp` exact bytes 20,480, one table/one row. Both passed using first verified implementation.
- Separate typed prepared-SQL patch tested by root on Rust 1.90, four integration tests passed. Combined verification is tracked below.

##### Remaining gates
Windows, Android, macOS and hostile-filesystem tests not run here; no fuzzing, real power cut or production security review. No additional large-scale throughput benchmark executed. Live page/database encryption, WAL security, server/network and authorization unchanged and not production-ready. See SECURITY.md for actual controls and limitations.

##### Combined final source verification
`CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 cargo test --release --locked --offline -- --test-threads=1`: exit 0, 38 passed, 0 failed, 2 ignored intentional crash helpers (parent recovery tests passed). Unit 5 (0.03 s), backup 4 (4.63 s), prepared 4 (0.04 s), relational 6 (0.12 s), storage 19 (0.33 s). Build reported 4m38s including waits/compile. Prepared tests verify typed re-use and CRUD, malicious input remains data, literal question marks, invalid arity/type/identifier/multiple statement rejection before writes. This command compiled and tested the integrated sources of both slices, not the earlier isolated changes. No performance claim from test timings.

## မြန်မာလို အနှစ်ချုပ်

မှားသော credential၊ tampered/truncated file၊ authentication၊ authorization၊ PQ certificate၊ key lifecycle နှင့် recovery အပိုင်းများကို စမ်းထားသည်။ Test အောင်ခြင်းသည် independent security certification သို့မဟုတ် လုံးဝ hack မရခြင်း အာမခံချက် မဟုတ်ပါ။

### 2026-12-29 actual detached PQ DEK recovery and runtime/disk hardening

Rust 1.90.0 Linux x86_64 with the pinned AWS-LC ML-KEM-768 implementation:
- `cargo test --release --locked --features pq-identity --test pq_dek_envelope --test credential_rotation --test rollback_anchor -- --test-threads=1`:
  13 passed, 0 failed, 1 deliberate abort helper (invoked by parent).
  Actual raw and relational encrypted owner opens, keypair backup/reload,
  wrong recipient, truncated/mutated envelope fields, exact reopened values,
  u64::MAX, native indexes, new commits, stale anchor, cross-DB, old
  credential generation, ATOMENC1 refusal and no header mutation on rejection.
- `cargo test --release --locked --features pq-identity --lib pq_dek_envelope::tests -- --test-threads=1`:
  1 passed, 0 failed. Same native identity/generation but independently
  generated fresh DEK rejects old owner envelope.
- `cargo test --release --locked --features server-pq --lib managed_rotation::tests -- --test-threads=1`:
  7 passed, 0 failed, 2 intentional helper ignores (actual child invocations).
  Inadequate reserved disk requirement refused without a candidate or
  manifest change, old file byte-identical, old records accessible, normal
  rekey succeeded, existing crash cutover/recovery retained.
- `cargo test --release --locked --features server-pq --test process_hardening --test pq_dek_envelope -- --test-threads=1`:
  4 passed, 0 failed, 1 intentional child helper. Three repeat PQ tests
  (not counted as additional distinct tests) and actual Linux kernel core
  limit/dumpability plus deterministic strict memlock refusal.
- `cargo check --locked --no-default-features` exit 0.
- Actual built `ATOMDB_PROCESS_HARDENING=core atomdb-server --help` exit 0
  with core protections active and memory_locked=false. Strict launch on
  this 8 MiB RLIMIT_MEMLOCK host exits 1 before serving, as intended.
  This is not a successful full-memory-lock validation.

Raw log receipts (executor checkout path redacted only):
[owner integration](qa_reports/pq-owner-envelope-integration-linux.txt),
[fresh DEK](qa_reports/pq-owner-envelope-fresh-dek-linux.txt),
[managed disk gate](qa_reports/managed-dek-disk-budget-linux.txt),
[server-PQ hardening](qa_reports/pq-owner-hardening-server-pq-linux.txt),
[portable](qa_reports/pq-owner-hardening-portable-linux.txt),
[actual startup](qa_reports/process-hardening-cli-linux.txt).

Security policy remains opt-in; no mandatory PQ-only database format,
no HSM/certification, 1B general rekey or runtime proof on all platforms.
