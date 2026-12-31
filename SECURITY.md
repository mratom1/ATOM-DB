# Security status — 2026-12-26

**Current release gate:** stable 0.4.2 exact tested source 616673b; all 13 exact release workflows / 36 jobs passed. Scoped SDK checks do not certify every security threat model or production deployment. The historical 0.4.0 Linux engine checkpoint recorded 352 passed / 0 failed, and later scoped checkpoints remain in the test ledger. Product version changes do not claim production certification or change encryption/storage format or ABI. See [current feature matrix](CURRENT_FEATURE_MATRIX.md) and [current limitations](KNOWN_LIMITATIONS.md) for authoritative outstanding work. Individual sections describe specific mechanisms and historical development scopes; historical omissions must not be read as claiming later features are absent. [Historical version](https://github.com/mratom1/ATOM-DB/blob/f7684880a3338e2f722701f5e9cd2e68c74d254c/SECURITY.md) preserves the previous text.

Development-only independent embedded engine with optional authenticated Rust TLS server and encrypted local storage. This document distinguishes verified security mechanisms from unfinished production controls. Do not use this version for sensitive production data; no independent security certification. CRC32C is NOT cryptographic authentication; a malicious file can forge checksums. File permissions are OS-controlled. Exclusive advisory lock protects cooperating processes, not hostile writers. Use isolated unprivileged processes for testing untrusted files.

Implemented bounds: validated page size, CRC, slot count, pointer direction, checked u64 offsets, max tree depth 64, bounded 16 MiB value allocation, strict ordering and integrity checks. Reject existing destination files, reject malformed/truncated committed headers, block writes on degraded header. No unsafe Rust in storage code. No destructive repair.

Remaining: independent threat-model and cryptographic review, general logical WAL/PITR, nonblocking online DEK replacement, external trust anchoring, hostile-file campaign expansion, broader corruption and cross-platform hardware fault recovery, live authorization administration and production operational controls. Existing authenticated COW intent journaling, explicit selected-generation recovery, optional rollback anchors, TLS authentication/rate limits and table RBAC are described below. No homegrown cryptographic primitive.

## Authenticated offline backup slice (development)
Legacy native raw v1 and relational v2 databases remain plaintext unless explicitly migrated to the new opt-in authenticated backing format. The original encrypted full snapshot archive remains supported; live page encryption is documented separately in SECURITY_DETAILS.md. The backup archive itself is not a WAL or online key manager. The separate live encryption, intent journal and TLS authorization mechanisms are described below. It is not certified and must not be described as production security.

- RustCrypto XChaCha20-Poly1305 authenticated encryption, independent random 16-byte KDF salt and 16-byte nonce prefix per backup, monotonic 64-bit frame nonce suffix; format, credential mode, committed byte length, frame index, frame length and final-marker flag authenticated as associated data.
- Argon2id v1.3, 64 MiB, 3 passes, parallelism 1; a required 1–1024-byte password and optional independent 32-byte key file (passed as Argon2 secret), 32-byte derived key. The caller owns input password/key lifetimes. Derived key, explicitly allocated Argon2 working memory, and chunk buffers use zeroizing wrappers. No claim that every compiler/OS/KDF intermediate or swap is erased.
- Backup uses the open database's exclusive advisory lock, checks the reachable trees (and relational table structures), copies only committed bytes, re-authenticates the finished archive before publishing and never produces a plaintext backup file. Older committed pages can contain deleted/updated data: they are included, encrypted, and become plaintext on restore. A backup is not secure erasure.
- Restore authenticates every chunk and final tag before creating any plaintext staging file, then authenticates again during restoration. Staged output is an explicitly requested plaintext database in the destination directory, using tempfile defaults (0600 on Unix; destination security inherits OS/ACL settings on Windows). Structure and healthy headers checked before no-clobber atomic publication. Normal errors clean up the stage; sudden loss of process/power can leave a plaintext stage. Protect the restore directory and disk; destination may exist after an error if directory sync reports failure after publication. Windows directory metadata durability not asserted. No in-place or overwrite restore.
- Wrong password, wrong/missing external key, authenticated header/ciphertext/final tag change, truncation, trailing bytes and unsupported header modes fail closed. Fresh random salt/prefix ensure independent archives; secure RNG failure is fatal. No passwords as command-line values; CLI accepts exact password file bytes (including newline if present), optional binary key file. Keep credentials separately protected; do not reuse examples or put credentials in source control.
- Archive limits: fixed 1 MiB chunks, 64 MiB Argon2 memory, checked total byte arithmetic; no arbitrary header-controlled KDF parameters. The underlying DB validation has its existing bounded logical cache and 16 MiB individual value maximum, not a full RSS guarantee. Untrusted archives can consume bounded KDF memory and time proportional to physical file size; restore requires sufficient disk. Do not restore untrusted files into privileged environments. No independent review, cryptographic side-channel review, real power-loss simulation or cross-platform security certification yet.

## Opt-in live encryption (development)
The ATOMENC1 backing encrypts individual 4–64 KiB pages and independent header slots with standard XChaCha20-Poly1305 and Argon2id password/optional key-file protection. Create/open/migrate/backup/restore APIs work offline. Plaintext compaction and record export are refused on protected sources. Explicit encrypted copy-compaction into a freshly authenticated destination is implemented; see SECURITY_DETAILS.md. Encrypted-origin backup archives require restore directly to an encrypted database. See SECURITY_DETAILS.md for exact layout and threat model, including lack of adversarial rollback prevention, strict ordinary-open failure on torn authenticated superblocks and separate explicit selected-generation recovery, plaintext process memory, and no automatic password-attempt destruction. No production security claim.

Explicit surviving authenticated header recovery is separate from normal open: inspect each slot, select exact generation, read-only source lock, full selected reachable-value verification and fresh encrypted output. No automatic fallback or in-place repair; possible later commit loss reported. See SECURITY_DETAILS.md.

Native ABI is not a sandbox: invalid foreign pointers, data races, caller process memory and arbitrary native code are outside its trust boundary. Callback data is plaintext in-process, per caller authorization. See NATIVE_ABI.md.

## Externally trusted rollback anchor
Optional exact committed encrypted checkpoint verification implemented: BLAKE2b-512 streaming ciphertext digest plus identity/generation/physical boundary; detects whole-file and same-location ciphertext replay if external anchor remains trusted. Not automatic external trust storage, not atomic cross-system advancement. See SECURITY_DETAILS.md and its test report.

Authenticated write-ahead raw COW intent journal uses XChaCha20-Poly1305 with distinct AAD and fresh random nonce, prior/next generation identity and exact appended ciphertext digest. Unix durable ordering and explicit new-file recovery tested; trusted directory required; deletion/whole-file rollback requires external trust policy. See SECURITY_DETAILS.md.

Seeded mutation fuzz and generated model-property regression now implemented and executed; see TEST_REPORT_SECURITY.md. Coverage-guided LLVM edge instrumentation and bounded corpus campaign are implemented in fuzz/; libFuzzer/AFL and exhaustive testing, sanitizer and independent review remain outstanding.

Optional ATOMENC2 online credential/KEK rewrap with independent random DEK, two authenticated generation-bound slots and strict latest credential policy. Existing encrypted pages/identity/data key unchanged; previously copied wrapper can expose unchanged DEK, so historical revocation requires actual data-key copy/re-encryption and external trusted anchor. Explicit non-destructive credential-slot salvage. See SECURITY_DETAILS.md.

Optional raw TLS1.3 server and verified CA/hostname Rust client implemented. Argon2id strict parameter verifier file, read-only/writer/admin raw roles, bounded concurrent auth/connection resources, audit metadata no credentials/payload. Classical ring provider, no PQ claim. See SECURITY_DETAILS.md.

### Relational TLS checkpoint

Optional default-off `server` feature: authenticated TLS 1.3 relational single-statement prepared access, parsed AST persistent table-ID ACL, separate ALPN from raw mode, bounded typed streaming, read-only/writer/admin enforcement and local cancellation. See [relational TLS protocol and limitations](SECURITY_DETAILS.md#doc-secure-relational-tls-server). This is not connection pooling, distributed SQL, full role/privilege administration, or arbitrary-query cancellation; see scope and actual test report.

### Bounded embedded ORDER BY / DISTINCT with encrypted spill

Real typed single-table ordinary projection ORDER BY (one projected column ASC/DESC) and tuple DISTINCT, bounded 4 MiB runs, authenticated ephemeral encrypted temporary spill, bounded 8-way multi-pass merge and 4 GiB temporary budget. See [SQL_DETAILS.md](SQL_DETAILS.md#doc-sql-external-sort) for semantics, threat limits, partial result rules and unsupported syntax. New sort AST remains remote-denied.

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-foreign-keys) for the ATCAT011 immediate unsigned foreign keys, bidirectional dependency metadata, RESTRICT semantics, and remote ACL requirements. Composite/self/cascade/deferred foreign keys remain pending; supported separate schema rename, ADD COLUMN and DROP TABLE RESTRICT are linked below.

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-schema-rename) for transactional metadata-only table and column rename, reserved historical table names, backward compatibility and explicit ACL re-provisioning on restart. See [actual tests and benchmark](TEST_REPORT_ENGINE.md#doc-schema-rename-test-report).

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-schema-drop) for explicit transactional DROP TABLE RESTRICT, durable identity/name history, logical counts, ACL safety, compaction and limitations. [Actual tests and benchmark](TEST_REPORT_ENGINE.md#doc-schema-drop-test-report).

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-uuid-type) for exact fixed 128-bit UUID storage, strict typed bindings, unique/nonunique equality index, ABI v2 opt-in and compatibility. [Executed tests and benchmark](TEST_REPORT_ENGINE.md#doc-uuid-type-test-report).

See [SQL_DETAILS.md](SQL_DETAILS.md#doc-decimal-type) for 38-digit exact decimal, hash equality, precise SUM and terminating AVG, capability-negotiated C ABI and documented limits. [Actual tests and benchmark](TEST_REPORT_ENGINE.md#doc-decimal-type-test-report).

## Post-quantum development profiles

See SECURITY_DETAILS.md. Opt-in server-pq enforces TLS1.3 X25519MLKEM768 and AES-256-GCM, without classical downgrade. ML-DSA-65 detached immutable snapshot verification is available via pq-identity. The original hybrid profile authenticates its TLS certificate using ordinary PKI, not mandatory post-quantum certificate signatures. The separate database-pinned ML-DSA account proof described below is implemented independently. Neither implies complete key lifecycle or production certification. Existing XChaCha20-Poly1305 file format is unchanged.

## Database-pinned application account keys

Opt-in AUTH3 stores enforce Argon2id password and independently enrolled ML-DSA-65 public key proof tied to the database identity, account, fresh server nonce and TLS exporter. Strict server option rejects legacy verifier files. Raw and relational TLS tests verify no password-only bypass, cross-session proof replay, mismatched identity, wrong key, read-only and table ACL. See SECURITY_DETAILS.md. Account rotation/recovery/revocation/addition have a staged offline operator lifecycle with new-key proof; the separate trusted local live reload and durable activation mechanism described below can activate a validated store without a full restart. See SECURITY_DETAILS.md. Mandatory strict ML-DSA-65 TLS certificate chain and handshake profile is an explicit opt-in; see SECURITY_DETAILS.md. Trusted local live AUTH3 reload, with drained in-flight commands and durable authenticated optional activation journal, is implemented. Remote administration UI, OS secure key stores, certificate revocation/renewal and production operational control remain incomplete.

## Relational authenticated commit intent

Opt-in encrypted relational COW intent journal binds mode, previous/intended generations and ciphertext extent digest. Every journaled mutating transaction syncs data and authenticated intent before publishing superblock; pending intent blocks normal open. Explicit relational recovery checks all tables/indexes and copies to new protected file, does not rewrite source. CLI/Unix C ABI flag and relational server opt-in verified in TEST_REPORT_SECURITY.md. Full logical WAL, MVCC, portable directory sync and hardware power-loss proof remain pending.

## Remote atomic batch and optimistic transactions

Explicit command 17 authorizes every statement and referenced persistent table ID before execution, then executes in one native transaction with cumulative budgets. Existing command 16 remains restricted. See SQL_DETAILS.md. Snapshots support conservative whole-database optimistic generation checks before applying writes; old versions are retained, not reclaimed. No transaction spans requests, and a transport failure at commit can leave the outcome uncertain.

Hostile-file traversal guards cap recursive visits at committed page count and reject same-inner-page duplicate child references. This specifically prevents unbounded shared-subtree amplification on small malicious databases, not proof of global unique physical ownership.

## Managed fresh data-encryption key and durable live account activation

See SECURITY_DETAILS.md. Optional Unix authenticated CURRENT manifest + journaled native epoch files enable actual fresh-DEK re-encryption, identity-preserving live shared handle cutover, explicitly inspected intended journal recovery into new epoch, and independently retained minimum checkpoint. Strict PQ TLS server and Python/C ABI managed clients use the real feature. Source and retired keys remain historically decryptable; no silent erasure, no nonblocking guarantee. Quiesced copy blocks database I/O and may exceed client deadlines. Independently saved external exact rollback anchor is still required for within-epoch ciphertext rollback. Windows embedded SDK runtime verified separately; managed directory sync is Unix-only.

See SECURITY_DETAILS.md and SECURITY_DETAILS.md: trusted-local live account replacement CAS and authorization drain barrier; optional authenticated immutable durable activation journal verifies current store and retired keys after restart and supports externally retained ancestor checkpoint. No network operator control, old sessions denied after activation. Management keys must be independently protected, not the database or TLS key. Persist externally trusted checkpoints after successful changes. Independent certification, OS HSM/secure storage, certificate revocation and automated operational controls remain unverified.

## Physical generation archive and sharded client checkpoint
Source-authenticated PITR association sidecar protects modern ordinary open paths against accidentally continuing without the archive. Its base checkpoint is authenticated under the source native DEK; separately encrypted physical redo archive has exact authenticated generation chain and independent trusted minimum checkpoint. A malicious/legacy writer that can ignore or delete the sidecar, copy/rename file without marker, or manipulate hard-link aliases is outside this guard; no hostile filesystem proof without externally advanced anchors. Explicit recovery to a new verified encrypted identity only, never source overwrite. See DISTRIBUTED_DETAILS.md. Static distributed client now checks independently pinned BLAKE2b-512 exact server leaf DER **before** any AUTH3 password and verifies strict PQ CA/name and source DB identity; this binds endpoint trust, not malicious-server attestation. No quorum consensus or account key reuse across unrelated endpoints implied; signed-target automatic archive following is separately described below. See DISTRIBUTED_DETAILS.md.

## Signed static topology continuation

Native raw RF=1 signed static ownership is now implemented in `src/topology.rs`,
`src/server.rs`, and `src/distributed.rs`; see [DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-signed-static-topology)
for its exact trust model, actual CLI and Rust integration, evidence and
remaining gates. Unix ownership only; not replication, quorum consensus,
failover, dynamic rebalancing, distributed SQL or transactions.

## Authenticated recorded-time physical PITR

New v2 archives authenticate a bounded Unix millisecond observation in every
segment header, enforce a nondecreasing timeline and allow exact native
generation restore selected by recorded time under one archive lock. Old v1
archives remain generation-only and writable without conversion. See
[DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-recorded-time-pitr) for API, CLI and limitations.
This is still physical COW redo, not a complete logical WAL or independently
trusted timing service.

## Exact bounded primary-key range MVCC

Native Rust `begin_ranges/read_range` validates original inclusive raw and
relational primary-key intervals, including empty gaps, exact row bytes,
read-your-writes, and stable table descriptors before staged publication.
See [DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-mvcc-range-transactions). General SQL
predicate MVCC, old-version GC and distributed transactions remain open.

## Authenticated incremental replica archive shipping

Native Unix primary archives now export bounded encrypted bundles to an
independent enrolled read-only replica archive, authenticated against exact
trusted predecessor/target checkpoints. Live trusted-local server export,
independent restore and crash-prefix resumption supported; see
[DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-replica-archive-shipping). Explicit strict-PQ network pull now available for one locally configured full AUTH3 admin and independently pinned leaf/target, bounded ciphertext spool and 128 KiB chunks, revocation checked per chunk. A Unix signed-target watcher now admits independently ML-DSA-65-signed exact checkpoints under a dedicated policy, requires distinct login and authority keys, verifies observed intermediate pins before making segments authoritative, and retries only bounded transient I/O. Automatic separate authority discovery verifies native encrypted archive suffixes against its local authenticated floor before signing; primary proposals alone never authorize a target. Independent key custody, trusted floor retention/advancement, and cross-host manifest delivery remain operator-controlled. No consensus, leader election or promotion. No full distributed production claim.

### Separate durable election control

Fixed 3–15 odd-node membership is independently pinned and ML-DSA-65
signed; each node has a distinct pinned key and independently retained
exact authenticated state floor. Per-node private locked immutable HMAC
state records durably bind term and a single exact request digest/vote
before releasing domain-separated signed grants. Certificates require a
strict majority of distinct membership keys including the candidate self
vote; see [durable election control](DISTRIBUTED_DETAILS.md#durable-fixed-membership-election-control-unix-opt-in-pq-identity). This
is crash-fault election evidence only, not Byzantine tolerance, a lease,
replicated log, native data commitment, fencing or writable promotion.
The operator must retain the latest exact floor separately before vote
release; an attacker who can clone a node key or rollback both its store
and trust floor is outside this guarantee. No automatic trust service or
hardware monotonic protection is implemented.

A separate election-only strict-PQ listener uses a dedicated ALPN and
independently pinned exact local node endpoint map (membership, node,
CA/name, TLS leaf); exact signed requests are verified before native
term/vote mutation. A private no-clobber floor sink, separate from state,
must be durably synced before releasing any vote or term-advancing denial.
Missing/forked floor output fails closed until explicit recovery. This
local output sink is not an external monotonic counter. Retain exact
latest floors independently; it does not protect against rollback of
both state and trust material. One bounded frame per connection, strict
absolute phase deadlines, bounded concurrency and constant-memory global
connection admission; hostile traffic may exhaust service availability.
Network election campaigns are operator-triggered and emit historical
certificates only, not writable authority or replicated data commitment.

### Replicated-log payload and commitment

The opt-in V2 log journal persists the accepted entry ciphertext and exact
metadata in the same immutable authenticated state record. XChaCha20-
Poly1305 with locally derived domain-separated key, fresh 192-bit nonce,
state-bound AAD and outer HMAC protects signed payload and signed commit
proof; a fresh secret 32-byte salt prevents publicly visible position
digests from directly checking low-entropy payload guesses. No plaintext
entry/salt/payload digest is retained in the node journal, although lengths
and state metadata are observable. A distinct-member majority of signed
durable append acknowledgements including elected leader is required
before advancing the native log commit index; only the exact locally
accepted entry and current term can advance commitment. The operator-triggered network log protocol uses a separate strict-PQ ALPN,
independently pinned leaf before payload, bounded exact APPEND/COMMIT frames,
and signed peer-specific ACK/commit receipts. Native journal and the separate
external floor are durable before a success receipt is emitted. Dedicated mode-3 native raw application is now scoped to a separately signed raw-batch membership; ordinary raw/relational write opens are fenced, and the apply marker and mutations are committed atomically. Online raw apply is now available after durable log and floor, with separate explicit native health/applied status. No leader lease or general SQL write protocol is provided yet. Trusted
nodes must not clone/rollback keys and state.

Historical committed transfer authenticates the original exact entry and
majority proof before one immutable encrypted journal publication.
A conflicting accepted suffix is logically replaced only with a strictly
higher-term majority-proven exact successor to the identical local
committed prefix; every removed logical entry must be older and
uncommitted. Same/newer-term conflicts fail closed; physical original
journal records and external floors remain intact. Older committed
history cannot grant a stale leader write authority. Pinned strict-PQ
transport and signed commit receipts retain the same floor rules.

## မြန်မာလို အနှစ်ချုပ်

Authenticated encryption၊ password နှင့် optional key file၊ encrypted backup/journal၊ TLS၊ role permission နှင့် audit တို့ကို သုံးထားသည်။ Plaintext password/production key ကို app source ထဲ မထားပါနှင့်။ Strict post-quantum mode သည် pinned certificate နှင့် hybrid cryptography ကို သုံးသော်လည်း မည်သည့်တိုက်ခိုက်မှုမဆို ရာနှုန်းပြည့်ခံနိုင်သည်ဟု မဆိုပါ။ External trusted floor ကို rollback ကာကွယ်ရန် သီးခြားထားပါ။ Self-hosted/embedded user data ကို ATOM DB ပိုင်ရှင်၏ server ဆီ မဖြစ်မနေ မပို့ပါ။


### Encrypted group-count temporary data

The adaptive single-column COUNT(*) grouping path reuses the authenticated ephemeral encrypted sorter; partial group keys/counts are never staged plaintext on disk. It uses the existing random per-query key, sequence/run-bound authenticated frames, bounded disk allocation and scoped temporary directory cleanup. A query error, malformed spill or cancellation fails explicitly; streamed outputs are provisional until successful query completion. No database storage format or credential policy changes.

မြန်မာ။ GROUP BY COUNT(*) spill တွင် မူရင်း key နှင့် partial count ကို plaintext ဖိုင် မရေးပါ။ ယခင် authenticated temporary sorter၊ query တစ်ခုစီအတွက် random key၊ frame integrity စစ်ဆေးမှုနှင့် bounded disk usage ကို ဆက်သုံးသည်။ Error သို့မဟုတ် cancellation ဖြစ်လျှင် အောင်မြင်သည်ဟု မဆိုပါ။ Database storage format နှင့် credential policy မပြောင်းပါ။

### Direct relational local point ABI

The additive point function uses the existing native local handle lock, checked schema/row decoder and accepted type mask. It refuses remote/raw/closed handles and invalid table names, returns no row on missing/invalid/type failure, and does not write, skip encryption authentication, or relax remote SQL ACLs. Callback reentry remains BUSY; native callback pointers are borrowed only during delivery. No database format, key lifecycle, crypto algorithm or trust policy changes.

မြန်မာ။ Direct row lookup သည် local handle lock၊ schema/row check နှင့် type mask ကို မပြောင်းဘဲ အသုံးပြုသည်။ Remote/raw/closed handle တွင် ငြင်းပယ်ပြီး encryption/ACL ကို မကျော်လွှားပါ။ Callback ပြန်ခေါ်နေစဉ် handle တစ်ခုတည်း ထပ်သုံးလျှင် BUSY ဖြစ်သည်။

### License and verified platform scope

Apache-2.0 is a software copyright license, not a security certificate. It does not weaken encryption, offline database ownership or the fail-closed file locks. The [current feature matrix](CURRENT_FEATURE_MATRIX.md) records exact OS/runtime scope and the [limitations](KNOWN_LIMITATIONS.md) remain applicable. No security certification, full-device QA or production release is implied by the license.

မြန်မာ။ Apache 2.0 သည် software အသုံးပြု/ဖြန့်ချိခွင့်ဖြစ်ပြီး security certification မဟုတ်ပါ။ Encrypt/lock/access control များကို မလျှော့ထားပါ။

### Remote administration metadata (server-side ACL)

Remote table discovery filters by persistent authorized table ID *before* pagination and output; scoped users never receive unauthorized names, identifiers or counts. DESCRIBE, index and check metadata require authorization for the actual parsed table. Global database file/resource status is admin-only. Remote DDL and foreign-key metadata remain denied rather than leaking dependencies or changing schema identity. All operations retain TLS, account/key proof, role authorization and resource budgets. Verified using two strict ML-DSA-65 TLS test fixtures; no customer database touched.

မြန်မာ။ Remote explorer မှာ user permission မရှိသည့် table နာမည်၊ ID၊ record count တို့ကို မဖော်ပြဘဲ permission စစ်ပြီးမှ page ထုတ်သည်။ Global status ကို admin သာ ကြည့်နိုင်သည်။ TLS၊ account key proof နှင့် ACL များ ဆက်လက်အသုံးပြုသည်။

Authenticated relational sessions now use a separate bounded interactive idle wait (default 300 seconds; `serve-rel --session-idle-ms 8000` configures 8 seconds, allowed 1–300 seconds). TLS handshake, authentication, the rest of a received frame, and I/O keep their original short absolute deadlines. Idle waits poll for shutdown at the original I/O timeout; active read snapshots retain their earlier deadline. Raw server behavior and the public Options struct are unchanged. Clients must not blindly retry potentially committed writes after a lost connection.

မြန်မာ။ Remote Studio မှာ SQL ရေးနေချိန်/record ပြင်နေချိန် connection ၅ စက္ကန့်နဲ့ ပိတ်မသွားစေရန် authenticated relational session idle ကို သီးခြား ထိန်းထားသည်။ မူလ TLS/authentication နှင့် frame I/O deadline၊ shutdown စစ်ဆေးမှုများ မလျော့ထားပါ။

## Detached post-quantum owner DEK recovery and deployment hardening

The optional Rust `pq-identity` feature now provides a detached 1,264-byte
`ATPQDEK1` owner recovery envelope for the **actual random 32-byte ATOMENC2
DEK**, not a new storage engine or password hash. It uses pinned AWS-LC
ML-KEM-768, HKDF-SHA-256 with a domain-separated authenticated header, and
XChaCha20-Poly1305. The envelope binds mode, page size, native identity,
credential generation, verified recipient public-key fingerprint, salt,
nonce and KEM ciphertext. Both authenticated credential slots must match
the current redundant generation; the exact external rollback anchor is
mandatory on open. No password fallback occurs in this owner-recovery API.

The recipient is a **full database owner**, not a read-only AUTH3 account.
The recipient's private KEM key must remain under independent owner custody,
not in a shared verifier service. Owner recovery is opt-in and does not
disable legacy password access to existing ATOMENC2 files. Revocation of
a previously disclosed DEK requires actual new-DEK re-encryption; simply
rewrapping credentials does not make old copied bytes or keys secret.
The detached ATOMENC2 recovery scope is ordinary raw/relational local Rust APIs. For separate mandatory ATOMENC3 and its C/Python/Node bindings, see the subsequent section. PITR/journaled recovery, managed/distributed ownership and independent certification remain separate gates.

```rust
use atomdb::{Db, pq_dek_envelope::OwnerKemKey};
let owner = OwnerKemKey::generate()?;
let mut db = Db::create_encrypted_rotatable("new.atomdb", 4096,
    b"owner-test-passphrase", None)?;
db.put(1, b"example value")?;
// Pin the owner's public key independently before issuing a recovery envelope.
let envelope = db.seal_pq_owner_dek(owner.public_key())?;
let anchor = db.capture_rollback_anchor()?; // independently retain exact bytes
drop(db);
let mut reopened = Db::open_pq_owner_anchored("new.atomdb", &envelope,
    &owner, &anchor)?;
assert_eq!(reopened.get(1)?.unwrap(), b"example value");
# Ok::<(), atomdb::Error>(())
```

After a legitimate commit, update the independently retained anchor under
operator control. Never automatically regenerate an anchor when open fails.
Use a hardware/OS key store where available; no such integration is asserted
here. The explicit backup API returns zeroizing private bytes; use only
owner-controlled protected backup storage, never logs or a plaintext network
transfer. The cryptographic algorithms are standard; ATOM DB is not
FIPS-certified.

### Linux runtime policy

Set before starting the actual server:

- `ATOMDB_PROCESS_HARDENING=core`: sets soft and hard core-dump size to zero
  and Linux process dumpability to zero, verifies both kernel settings.
- `ATOMDB_PROCESS_HARDENING=strict`: also requires an adequate memlock limit
  (default minimum 128 MiB; configure `ATOMDB_MIN_MEMLOCK_BYTES` for the
  complete working set) and attempts `mlockall(MCL_CURRENT|MCL_FUTURE)`.
  An insufficient budget or OS refusal exits the server before credentials
  load. Strict mode cannot be treated as operationally valid until the real
  environment has sufficient locked-memory allocation headroom.
- Unrecognized or unsupported-platform explicit policies fail closed. If no
  policy is requested compatibility is unchanged. Rust embedders may call
  `process_hardening::apply` before secrets or worker threads exist.

Run as a dedicated unprivileged user, restrict database/key permissions,
separate TLS/owner/management/DEK keys and trusted rollback anchors, configure
systemd `LimitCORE=0` and sufficient `LimitMEMLOCK` for strict service mode,
and test the actual launch. Use encrypted swap or disable swap according to
the host's operational requirements; do not put secrets in command-line
arguments, debugging output or crash reports. Protect backups independently.
KMS/HSM/TEE secure custody, hardware attestation, process memory after host
administrator compromise and hibernation/physical attacks are not solved by
this policy. Do not declare memory locked when strict launch was denied.

Managed DEK rekey now preflights free disk space for the complete additional
committed encrypted epoch plus a default 64 MiB reserve, retaining the old
epoch; inspect the actual budget with `rotation_disk_budget` or explicitly
select reserve via `rotate_data_key_with_reserve`. Insufficient capacity
fails before creation/publication of a candidate. The availability check
is not a disk reservation or quota guarantee; later I/O failure must still
fail closed. Existing fresh-DEK verification and atomic CURRENT switch
remain intact.

မြန်မာ။ ML-KEM owner envelope သည် ATOMENC2 ၏ data encryption key (DEK)
ကို တကယ် encrypt လုပ်၍ ပိုင်ရှင် authorized private key ဖြင့်သာ ပြန်ဖွင့်သည်။
မူလ password အဟောင်းများကို အလိုအလျောက်ပယ်သည့် PQ-only format မဟုတ်ပါ။
AUTH3 read-only user ကို ဤ key မပေးရပါ။ ခိုးယူခံထားသည့် key/backup
အဟောင်းကို revoke လုပ်ရန် actual fresh-DEK re-encryption လိုအပ်သည်။
Linux core dump protection ကို kernel မှအတည်ပြုပြီး strict mode သည်
memory lock မရလျှင် server မဖွင့်ပါ။ Rekey မစမီ old/new disk headroom
ကို စစ်သည်။ Host administrator၊ KMS/HSM/TEE နှင့် production
security certification များသည် သီးခြား scope ဖြစ်သည်။

### Mandatory local owner-only ATOMENC3 (separate from ATOMENC2)
New files explicitly created through the `pq-identity` feature use a
4,096-byte dual-slot ATOMENC3 envelope. Each slot contains an independent
ML-KEM-768 encapsulation to the pinned owner recipient, domain-separated
HKDF + XChaCha20-Poly1305 DEK envelope and an AEAD seal of the complete slot.
Hot-path page frames retain authenticated symmetric encryption. Mode,
identity, page size, recipient and credential generation are bound.
Opening requires the matching owner private credential and an independently
retained exact current anchor; legacy/password-only APIs reject ATOMENC3.
A new owner can be wrapped in both generation-bound slots without rewriting
data; this is credential rewrap, not fresh DEK rekey. Torn or inconsistent
slots fail closed, not silent rollback. Operator must independently advance
the anchor after a durable write/rotation, otherwise stale-anchor open fails.
No automatic crash-safe external anchor store is provided. Exact anchor capture/verification streams the committed ciphertext prefix and is O(file bytes), not a constant-time per-transaction Merkle anchor. Large-scale routine anchor advancement remains a performance and operational gate.

Rust `OwnerDecapsulator` permits an external key custody implementation,
but actual hardware KMS/HSM/TEE interoperability is not verified. C ABI
capability value 3 includes mandatory PQ access; default non-feature builds
return zero and reject create/open/rotate. Linux tests exercised actual
Rust and C-backed Python/Node create, corruption rejection, no password
downgrade, wrong/stale owner anchor and credential rotation. Current scope:
ordinary local raw/relational databases only; managed/journal/PITR/distributed
and nonblocking PQ-only DEK replacement are not established. A compromised
running engine with the plaintext DEK remains in scope of operational
protection, and no independent certification is claimed.

မြန်မာ။ ATOMENC3 ကို ရည်ရွယ်ပြီး ဖန်တီးမှ owner ML-KEM-768 key မရှိဘဲ
ဖွင့်မရပါ။ Password fallback မရှိပါ။ Page တစ်ခုချင်းကို asymmetric
encryption မသုံးဘဲ symmetric AEAD ဖြင့် ကာကွယ်သည်။ Owner key ပြောင်းခြင်း
သည် DEK အစစ်အသစ် ပြောင်းခြင်းမဟုတ်ပါ။ Trusted anchor ကို DB ပြင်ဆင်ပြီးတိုင်း
သီးခြား လုံခြုံစွာ သိမ်းထားရမည်။ HSM/TEE အစစ်ဖြင့် စမ်းပြီးဟု မဆိုလိုပါ။

#### Verified fresh-DEK owner copy
`compact::pq_only_raw` / `pq_only_relational` and C ABI
`atomdb_pq_fresh_copy` create a **new** ATOMENC3 file with a new randomly
generated DEK and identity and a recipient owner KEM envelope. They
verify the reopened staging file using the recipient's private credential
and exact anchor, compare all source/destination records and relational
indexes, and publish without replacing an existing pathname. Legacy
encrypted ATOMENC1/2 may be migrated through this explicit operation.
No source file mutation or plaintext staging occurs. Unix checks source
physical size plus 64 MiB free space before staging; this is not a future
disk reservation, and Windows does not yet have the same preflight.
Password-wrapped compaction and password archives of an ATOMENC3 source
are refused; use a fresh owner copy instead. The old source/DEK remains,
so external retention and revocation of old copies still matter. This
does not provide online managed epoch cutover, secure erasure, 1B rekey
proof or external monotonic anchor custody.

မြန်မာ။ Owner key ပြန်ချုပ်ခြင်းသာမဟုတ်ဘဲ DEK အသစ်နှင့် identity အသစ်သုံး၍
မူရင်းဖိုင်မပျက်ဘဲ ATOMENC3 မိတ္တူအသစ်ကို စစ်ဆေးထုတ်နိုင်သည်။ မူရင်း
ATOMENC1/2 database ကိုလည်း ဒီနည်းဖြင့် PQ-only format သို့ ရွှေ့နိုင်သည်။
Existing destination ကို overwrite မလုပ်ပါ။ အရင် key/copy ကို အလိုအလျောက်
ဖျက်ခြင်း သို့မဟုတ် 1B live managed rekey အောင်ပြီးဟု မဆိုလိုပါ။

#### Compact encrypted index-pair runs
Large index pair sets now spill sorted packed 16-byte (key, row-id) pairs
in bounded authenticated blocks, with an explicit pair-frame kind distinct
from generic SQL row frames. The existing per-spill random ephemeral key,
unique run identity, sequence-bound AAD, terminal tag, disk budget,
no-plaintext-spill policy, file permission restrictions and scoped cleanup
remain. The pair reader validates block length, order and authentication;
an old generic row decoder cannot accept the distinct pair frame. Leveled
fan-in bounds open files and active merge runs. Actual tamper, type
confusion and multi-pass exact merge tests passed. Default spill disk
budget still 4 GiB; this is not a 1B index build proof.
