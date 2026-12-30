# Security, encryption and recovery details

Consolidated from the original engineering documents. Detailed evidence, commands and historic scope remain below; current release status is in [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md) and [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md).

## Contents

- [Account Durable Activation](#doc-account-durable-activation)
- [Account Key Lifecycle](#doc-account-key-lifecycle)
- [Account Live Reload](#doc-account-live-reload)
- [Backup Format](#doc-backup-format)
- [Encrypted Commit Journal](#doc-encrypted-commit-journal)
- [Encrypted Compaction](#doc-encrypted-compaction)
- [Encrypted Recovery](#doc-encrypted-recovery)
- [Live Encryption Format](#doc-live-encryption-format)
- [Managed Dek Rotation](#doc-managed-dek-rotation)
- [Owner Key Auth](#doc-owner-key-auth)
- [Post Quantum Security](#doc-post-quantum-security)
- [Pq Certificate Policy](#doc-pq-certificate-policy)
- [Relational Journal](#doc-relational-journal)
- [Rollback Anchor](#doc-rollback-anchor)
- [Rotatable Credentials](#doc-rotatable-credentials)
- [Secure Relational Tls Server](#doc-secure-relational-tls-server)
- [Secure Tls Raw Server](#doc-secure-tls-raw-server)
- [Security Upgrade Checklist](#doc-security-upgrade-checklist)


---

<a id="doc-account-durable-activation"></a>
## Account Durable Activation

### Authenticated durable AUTH3 activation journal (development, Unix/server-pq)

Optional durable account control builds on the real [live activation barrier](SECURITY_DETAILS.md#doc-account-live-reload). It preserves the independent database engine and existing AUTH3 verifier-file format. Legacy setup is unchanged unless the trusted operator explicitly enables the journal. Within that setup, a successful activation does not silently return to an earlier verifier store on restart; previously retired login keys remain rejected.

#### Rust API and deployment

The operator creates a **separate private directory and separate random 32-byte management key**. Do not reuse a database password, external DB key, database DEK or managed DEK control key, owner login private key, or TLS key. The API rejects zero keys; where storage keys are opaque, their independence must be ensured by the operator.

```rust
use atomdb::server::{
    create_account_activation_journal, inspect_account_activation_journal,
    AccountActivationCheckpoint, Server,
};

fn initialize(state_dir: &std::path::Path, users_file: &std::path::Path,
    account_state_key: &[u8;32]) -> atomdb::Result<AccountActivationCheckpoint> {
    create_account_activation_journal(state_dir, users_file, account_state_key)
}

// Build the normal strict AUTH3 raw/relational Server with the exact
// currently-authoritative verifier store before enabling durable activation.
fn attach(server: &mut Server, state_dir: &std::path::Path, key: &[u8;32],
    independently_trusted_minimum: Option<AccountActivationCheckpoint>)
    -> atomdb::Result<AccountActivationCheckpoint> {
    server.enable_durable_account_activation(state_dir, key, independently_trusted_minimum)
}
```

1. Initialize from a validated strict AUTH3 file containing at least one administrator. A new private directory is required; never overwrite an old directory or verifier store. Persist the returned initial checkpoint in **independently trusted, monotonic** storage.
2. Before `serve()`, enable the journal on the bound server using the exact authoritative AUTH3 file and separately retrieved trusted checkpoint. Startup refuses if that file does not match the current authenticated head. An attachment failure poisons the bound listener: ignoring the error cannot activate a fallback ephemeral configuration.
3. Obtain the trusted account reload handle, stage the new verifier using the existing lifecycle commands and perform normal `reload_from_file(expected_fingerprint, staged_file)` activation after authorization. For example:

```rust
let control = server.account_reload_handle()?;
// Once serving or before admission, after the operator approves the staged change:
let status = control.reload_from_file(expected_fingerprint, staged_file)?;
let checkpoint = control.durable_checkpoint()?
    .ok_or(atomdb::Error::Invalid("durable activation required"))?;
assert_eq!(status.epoch, checkpoint.epoch);
assert_eq!(status.fingerprint, checkpoint.fingerprint);
// Save checkpoint.to_bytes() in independent trusted monotonic storage.
// Securely update deployment startup policy to the exact staged file.
```

4. Never delete or alter committed journal epoch records. Keep the exact staged verifier file (private, backed up securely); the journal records authenticated fingerprints and retirement history, **not** plaintext passwords or copies of the verifier file. If the active verifier file is lost, the server fails closed rather than guessing or reviving an earlier one.
5. After interruption or uncertain activation, fully stop the old listener, then use `inspect_account_activation_journal(state_dir, key, minimum)` to authenticate the authoritative journal head and select the exact matching staged verifier file. Inspection refuses while a server owns the exclusive journal lock. If a visible head survived a prior abrupt crash after publication, inspection/open syncs the directory before accepting it. Never choose an earlier verifier store merely because a newer file is missing.

#### Record and checkpoint format

The private directory contains one zero-length exclusively locked `ACCOUNT.LOCK` and append-only epoch records named `epoch-00000000000000000001.auth3`, etc. Each independently authenticated bounded binary record contains:

- magic `ATACJR01`, random 128-bit journal identity, pinned 128-bit native database identity;
- big-endian 64-bit epoch and canonical SHA-256 AUTH3 configuration fingerprint;
- predecessor HMAC-SHA256 tag (zero for initial epoch);
- a length-bounded, sorted delta of SHA-256 fingerprints of newly retired account login public keys;
- full HMAC-SHA256 tag over the preceding bytes, under the independent management key.

The record size is bounded by the maximum account count. At most 65,537 committed records (initial + 65,536 changes) and 65,536 distinct retired key fingerprints are permitted. Each scan requires contiguous epochs, matching identities/tag chain, no prior configuration replay, no retired-key duplicates and valid record authentication. Current account keys are checked against durable retired-key history on attachment. Unexpected/malformed files, gaps, truncation, bad MAC, unknown history, old/reassigned keys and incorrect external checkpoints are errors, not fallback signals. Unpublished private staging orphans with reserved prefix `.atom-auth-stage-` are ignored (bounded at 1,024), never authoritative. They are retained for operator diagnosis; no destructive cleanup occurs.

An `AccountActivationCheckpoint` contains journal identity, DB identity, epoch, configuration fingerprint and exact record authentication tag; fixed 112-byte representation via `to_bytes()` / `from_bytes(&bytes)`. Parsing is not authentication. Passing a checkpoint from independently retained storage to open/inspect requires the exact record at that epoch to occur in the authenticated chain. A verified descendant is accepted; a truncated suffix that no longer contains the checkpoint, or a different fork at the same epoch, is rejected. A separately created journal (even with the same DB/initial store/key) has a different random journal identity. The checkpoint is therefore stronger than checking just a non-decreasing epoch number.

#### Crash and live admission ordering

The live barrier blocks new commands and waits for old raw/SQL commands to drain before any activation is attempted. It verifies the candidate and audits the impending activation. For durable mode:

1. Encode a new authenticated record referencing the exact currently active record and retirement delta.
2. Create a private temporary record in the same directory, write bounded bytes and sync the file.
3. Publish the unique next-epoch filename with no-clobber atomic persistence and sync the directory. Previously committed files are untouched.
4. **Only after successful durable directory sync**, publish the new in-memory AUTH3 configuration and epoch while the same exclusive admission barrier is held.
5. Acknowledge success. New sessions authenticate under only the new configuration; old epoch commands and old proof challenges are denied. The operator records the returned exact checkpoint independently.

Validation errors, drain timeouts, or definite failures before publication leave current authority unchanged. Any error attempting final no-clobber publication or its directory sync is treated as uncertain: poison all account admission, return `Error::Poisoned`, reject old and new sessions and subsequent reloads, and require explicit stop/reopen against the authenticated on-disk head. No automatic retry or fallback. Crash before publication leaves only the old committed epoch authoritative; a crash after publication can leave a valid new epoch, and a missing/corrupt authoritative record fails closed. A process crash is not a physical power-loss or filesystem reliability certification.

#### Remaining trust

No external trusted-anchor service or general adversarial rollback immunity is claimed. Retain and update the checkpoint through an independent monotonic policy after each successful activation. A local attacker able to replay the complete journal and verifier files can remove a valid suffix if the externally retained checkpoint has not advanced beyond it. Without an independent checkpoint, an earlier intact chain remains cryptographically valid. Possessing the management key or trusted operator capability is a privileged trust boundary. A copied checkpoint on the same attacker-controlled filesystem is not independent. The operator must require journal attachment across service restarts; deliberately launching the backward-compatible ephemeral API bypasses that deployment policy. Existing AUTH3 key ownership proof is distinct from this activation MAC and native database encryption.

Unix directory durability and file locking are required. This implementation is not certified for Windows, arbitrary network filesystems, hardware power faults, hostile local root/operator access, HSM integration, external monotonic counter services or audited production deployment.

Source: `src/account_activation.rs` (record, checkpoint, bounded parser, non-clobber publication and locks); `src/account_reload.rs` (durable-before-memory epoch, fail-closed poisoning, history attach); `src/server.rs` (admission and startup enforcement). Verification: `tests/account_activation.rs` (actual TLS restart and rollback/fork/corruption tests); `server::account_activation::tests::activation_publication_crash_and_uncertainty` (actual child process crash/failure injection).

#### Explicit trusted operator CLI (Unix server-pq)

Generate an independent random private 32-byte management key (do not reuse managed database, external DB or TLS private keys):
```sh
atomdb managed-key-generate auth-activation.key
atomdb-server account-activation-init NEW_AUTH_JOURNAL_DIR CURRENT_AUTH3_STORE auth-activation.key NEW_INITIAL_CHECKPOINT
atomdb-server account-activation-inspect AUTH_JOURNAL_DIR auth-activation.key NEW_CHECKPOINT_COPY TRUSTED_MINIMUM_CHECKPOINT
```
Inspection requires the server stopped to obtain the activation lock. Never automatically select an older verifier file. The initial/new checkpoint files contain public authenticated-record metadata, not the management secret, and must be saved independently to prevent journal rollback.

Start `serve` or `serve-rel` with `--require-owner-keys --account-activation-dir AUTH_JOURNAL_DIR --account-activation-key-file auth-activation.key --account-activation-minimum-file TRUSTED_CHECKPOINT` plus the authoritative current AUTH3 store. To enable trusted local reload use `--account-reload-stdin`. During operation, use actual tab separators:
```text
status
reload<TAB>EXPECTED_FINGERPRINT<TAB>NEW_STAGED_USER_STORE
checkpoint<TAB>NEW_CHECKPOINT_FILE
```
On successful activation, persist the fresh checkpoint in independently trusted monotonic storage and update the externally protected deployment reference to the new verifier file. Startup refuses a stale store, even if that store has valid older keys; no network administration is exposed. An unknown or uncertain publication error never implies the old configuration is safe to resume. Stop/reopen after inspecting the authenticated head and matching staged verifier file. Managed fresh-DEK and durable AUTH3 control can share one trusted stdin stream under the strict PQ managed server; see SECURITY_DETAILS.md.


---

<a id="doc-account-key-lifecycle"></a>
## Account Key Lifecycle

### ATOM DB AUTH3 account-key lifecycle (development, offline operator)

Build with `cargo build --release --locked --features server-pq`. These are actual local administrator provisioning tools for database-pinned AUTH3 stores. They do not replace the native engine or encrypted database file; the 128-bit database identity pin is preserved, and the account's permissions and table names are preserved across key rotation/recovery. A classical AUTH1/AUTH2 file cannot use these operations.

#### Commands

```text
atomdb-server users-key-request SOURCE_USERS add|rotate|recover USER NEW_PUBLIC NEW_REQUEST
atomdb-server key-sign-request PRIVATE_DER REQUEST NEW_PROOF
atomdb-server users-rotate-key SOURCE_USERS NEW_USERS USER NEW_PUBLIC REQUEST PROOF
atomdb-server users-recover-key SOURCE_USERS NEW_USERS USER NEW_PASSWORD_FILE NEW_PUBLIC REQUEST PROOF
atomdb-server users-add-key SOURCE_USERS NEW_USERS USER ROLE PASSWORD_FILE NEW_PUBLIC REQUEST PROOF
atomdb-server users-add-rel-key SOURCE_USERS NEW_USERS USER ROLE TABLES_CSV PASSWORD_FILE NEW_PUBLIC REQUEST PROOF
atomdb-server users-revoke-key SOURCE_USERS NEW_USERS USER
atomdb-server users-key-help
```

##### Rotation (owner's private file stays on the owner device)

New private key generated on the owner device in protected storage:

```sh
umask 077
openssl genpkey -algorithm ML-DSA-65 -outform DER -out owner-next.der
atomdb-server key-public owner-next.der owner-next.public
```

The operator obtains only the public key and uses the current authoritative AUTH3 file:

```sh
atomdb-server users-key-request users.current rotate owner owner-next.public owner-next.request
```

The new private-key owner checks the actual intended database/account/operation with the operator through an authenticated out-of-band channel and signs the request locally (does not send DER):

```sh
atomdb-server key-sign-request owner-next.der owner-next.request owner-next.proof
```

The operator receives only the proof and stages the replacement:

```sh
atomdb-server users-rotate-key users.current users.next owner owner-next.public owner-next.request owner-next.proof
```

This preserves the Argon2id verifier. No password is needed for rotation, and no plaintext password is read from the old verifier store. A replacement key must be distinct from **every** currently enrolled key, including the account's own old key.

##### Recovery (lost key or compromised password)

A trusted local operator may recover the account without the lost old password or private key: create a *new* key and proof with operation `recover`, and specify a new protected password file:

```sh
atomdb-server users-key-request users.current recover owner owner-fresh.public recover.request
# On new key owner's device:
atomdb-server key-sign-request owner-fresh.der recover.request recover.proof
# Operator, using the new password file:
atomdb-server users-recover-key users.current users.recovered owner owner-fresh-password owner-fresh.public recover.request recover.proof
```

Recovery replaces both credentials and refuses the same password or an already enrolled key. The new password must be 12–1024 bytes; Argon2id with a freshly randomized salt is used. The original password is never stored plaintext. Distribute the new password through an independently secured channel and keep password files protected. This is **operator-mediated recovery**, not passwordless end-user self-service; loss of all trusted operator access cannot be recovered automatically.

##### Add/revoke

Add uses the same proof process with operation `add`. A relational readonly/writer must have a nonempty comma-separated ACL; an admin uses `-`. Raw users must use the raw command, not the relational command.

```sh
atomdb-server users-key-request users.current add reader reader.public reader.request
# Reader's device:
atomdb-server key-sign-request reader.der reader.request reader.proof
# Operator:
atomdb-server users-add-rel-key users.current users.with-reader reader readonly public_items reader-password reader.public reader.request reader.proof
atomdb-server users-revoke-key users.with-reader users.revoked reader
```

Deletion of a final account or the last administrator fails. Enroll and validate a second administrator before revoking an owner when possible. Key replacement requires real new-key possession, reducing accidental sole-admin lockout. Never re-enroll a known compromised/revoked key; the development format has no global historical key blacklist.

#### Activation, revocation and rollback

These commands stage a **new** AUTH3 store atomically without clobbering any path. Existing verifier files remain unchanged. Use the explicit trusted local [live activation and revocation barrier](SECURITY_DETAILS.md#doc-account-live-reload) or schedule downtime and completely stop/drain the old server before starting with the exact staged file and `--require-owner-keys`. Staging alone does not affect the running instance. Live activation blocks new commands, drains admitted work, validates the new strict configuration and increments the epoch, invalidating every old session. Test a successful new login and verify old credentials fail. Keep the previous file under restricted operator control for investigation, not as fallback; update the independently trusted restart configuration to the newly activated file. The live barrier rejects previously activated state and retired keys within a process. With the optional [durable AUTH3 activation journal](SECURITY_DETAILS.md#doc-account-durable-activation), restarts also require the exact authenticated activation head and retain retired-key history; an externally trusted exact checkpoint detects older or divergent chains. No external checkpoint service is supplied. Deliberately restarting in ephemeral mode remains outside the journal policy.

The request is bounded (`ATOMKEY1`): operation, DB identity, digest of canonical source AUTH3 configuration, SHA-256 of the replacement public key, bounded account name and fresh random 32-byte nonce. ML-DSA-65 signs a separate domain. Verification checks the exact current configuration, account, action, public key and signature before mutation. A request becomes stale after any account credential/role/ACL changes. The signature is proof of new-key possession only—not a login signature, a bearer credential, or authority to update the store. Requests/proofs do not contain private keys or password strings; use an authenticated channel for them and independently verify the current source configuration. The trusted local operator controls role assignment and recovery approval. Initial `users-create-key` provisioning remains compatible and separately trusted.

#### Implementation and limits

- `src/account_lifecycle.rs`: canonical state fingerprint, challenge generation, strict mode validation, new-key proof and all lifecycle transitions.
- `src/pq_identity.rs`: domain-separated request signing and verification.
- `src/bin/atomdb-server.rs`: bounded-file CLI with non-clobber output; no private key sent to server.
- `src/server.rs`: existing Argon2id/TLS/AUTH3/role/relational ACL server, explicit shutdown drains workers before return.
- `tests/account_lifecycle.rs`: staged files, TLS restart, rejected old credentials and active-session shutdown, ACL tests and proof rejection.

Remaining: authenticated remote administrator APIs, independently anchored monotonic configuration versions, proactive immediate transport disconnection (old sessions are now denied at their next request via live activation), remote self-service recovery and signed approval policy, production HSM/OS secure keystore integration, external monotonic anchor service, Windows ACL checks, independent audit and production certification. Account key changes are not data encryption DEK rotation, which is a separate mechanism.


---

<a id="doc-account-live-reload"></a>
## Account Live Reload

### AUTH3 live account activation and revocation barrier (development)

Live account-key rotation/recovery/enrollment/revocation is now available as an **explicit trusted local operator action**, using the existing independent ATOM DB native raw and relational server. Unix operators can additionally opt into the [authenticated durable activation journal](SECURITY_DETAILS.md#doc-account-durable-activation) to persist exact epochs and retired-key history across verified restart. It is not an Internet-facing administrative command or automatic file watcher. See [SECURITY_DETAILS.md](SECURITY_DETAILS.md#doc-account-key-lifecycle) for staging a replacement AUTH3 store with new-key ownership proof.

#### Local operator CLI

1. Build `cargo build --release --locked --features server-pq`.
2. Generate a new verifier store using `users-rotate-key`, `users-recover-key`, `users-add-key` / `users-add-rel-key`, or `users-revoke-key`. The old store is not overwritten.
3. Start the server with the explicit trusted stdin control flag and strict AUTH3 requirement:

```sh
atomdb-server serve-rel my.atomdb database-password-file users.current   tls-cert.pem tls-key.pem audit.log 127.0.0.1:7040   --require-owner-keys --strict-pq-certs --account-reload-stdin
```

`--strict-pq-certs` requires the documented ML-DSA-65 PKI (it is not a fallback to a classical certificate). If using the separate legacy-compatible hybrid transport policy, omit only the strict certificate flag. Raw servers use `serve` instead of `serve-rel`.

The local operator process stream prints `AUTH3-CONTROL READY epoch=1 fingerprint=<64 hex digits>`. It accepts exactly the following newline-terminated commands. The reload fields are literal TABs, not spaces:

```text
status
reload<TAB>EXPECTED_ACTIVE_FINGERPRINT<TAB>PATH_TO_NEW_AUTH3_STORE
```

The expected fingerprint is printed by `status` or computed from the exact authoritative old store using:

```sh
atomdb-server users-config-fingerprint users.current
```

A local process supervisor with the child's stdin pipe can write:

```python
# proc is the operator-owned subprocess.Popen(..., stdin=PIPE, stdout=PIPE, text=True)
proc.stdin.write(f"reload\t{expected_fingerprint}\t/path/to/users.revoked\n")
proc.stdin.flush()
# Observe AUTH3-CONTROL OK epoch=2 fingerprint=... or ERROR.
```

Only an observed `AUTH3-CONTROL OK` acknowledges activation. A failed or interrupted command is not evidence of revocation. Re-query `status` if necessary. After success independently update the trusted deployment/startup configuration to point to the new authoritative store; old store files are intentionally not removed. Do not expose the trusted stdin stream or its process-supervisor controller to remote clients. The console reader bounds commands to 8192 bytes, does not interpret shell commands, and stops on an oversized or unterminated line. EOF leaves current authentication state unchanged.

#### Rust integration

```rust
use atomdb::server::{Server,Users};
use std::sync::{Arc,atomic::AtomicBool};

// A bound server has already verified the native DB identity and initial
// AUTH3 configuration. Obtain the trusted operator handle before serve().
fn run(server: Server, initial: &std::path::Path, staged: &std::path::Path)
    -> atomdb::Result<()> {
    let controller = server.account_reload_handle()?;
    let old = Users::load(initial)?.configuration_fingerprint()?;
    let stop = Arc::new(AtomicBool::new(false));
    let serving = stop.clone();
    let thread = std::thread::spawn(move || server.serve(serving));

    // Transfer control only to the trusted local administrator application.
    // In an actual daemon this is invoked when a staged change is approved.
    let activation = controller.reload_from_file(old, staged);
    if let Ok(active) = &activation {
        assert!(active.epoch > 1);
        // Update the independently protected startup policy here.
    }
    stop.store(true, std::sync::atomic::Ordering::Release);
    // Always drain the server, even after an activation error.
    thread.join().expect("server thread panicked")?;
    activation?;
    Ok(())
}
```

`AccountReloadHandle` does not own a strong database/listener reference. It can be used on a bound server before accepting clients, or concurrently with `serve`; once shutdown begins an activation is rejected or drains before `serve` returns. `status()` returns the active epoch/fingerprint and may wait behind the short publication lock. `is_pending()` and `inflight()` are advisory diagnostics, not authorization decisions.

#### Security and transaction ordering

- Only an AUTH3 store with the original database identity pin, at least one administrator, distinct enrolled keys, and valid mode/table ACL may activate. The expected canonical SHA-256 configuration fingerprint is checked under the publication lock (compare-and-swap); a stale or unchanged candidate fails. Candidate loading is bounded and uses the same protected regular-file/permission checks as startup.
- Each TLS connection authenticates against one immutable AUTH3 configuration snapshot and records its epoch. The final password/key proof acknowledgement is gated by that epoch, so a valid proof signed before an intervening reload cannot authenticate afterward.
- Each admitted raw or relational SQL command holds a shared authorization guard from validation through database operation, commit (or rollback), audit and final response. No guard is held while waiting on a new client frame. Activation sets a pending barrier, rejects new admissions, waits for previously admitted guards to drain, resolves any relational ACL against actual table IDs, validates and audits the activation, then publishes the replacement and incremented epoch together. A raw mutation or atomic SQL batch admitted **before** activation may be durably committed; no old-epoch request is admitted **after** activation is acknowledged. Bytes emitted before publication may arrive at clients later.
- The default drain timeout is 60 seconds; the Rust API `reload_from_file_with_timeout(..., Duration)` permits 1 ms–1 hour. If admitted guards cannot drain by that deadline there is no activation/epoch advance and the API returns an error; the already admitted operations may subsequently finish. Candidate file/KDF processing, relational metadata resolution and storage/audit IO are separate from the drain timer. Local application locks and unhealthy storage can delay those phases; this is not a hard real-time total timeout.
- All old sessions are conservatively invalidated, including unchanged users. Their next command gets authentication-required/closed (or an already idle connection expires at the configured network deadline). Clients must reconnect and reauthenticate. In-progress pre-authentication challenges can only finish against the exact current epoch. No per-user hot-swap or session-resume bypass.
- In-process history rejects previously activated fingerprints, reassigned public keys owned by a different current account and any previously retired public key, even if it is included in an otherwise different replacement file. Histories are bounded at 65,536 distinct prior configurations and 65,536 retired key fingerprints; exhaustion fails closed.
- Audit intent is required before publication; audit-write failure returns an error and leaves the active state unchanged. The audit records epoch and fingerprint only, not key/password material. If a process dies during activation or its stdout notification is lost, the operator must verify authoritative startup state before starting another listener.

#### Remaining production limitations

Without the optional durable journal, the epoch/history resets on restart and starting a new process intentionally with a historical AUTH3 store would revive its old credentials. The Unix/server-pq [durable activation journal](SECURITY_DETAILS.md#doc-account-durable-activation) now persists authenticated monotonic epochs and retired-key history and accepts an exact externally trusted ancestor checkpoint. No external trusted-anchor service or automatic deployment-manifest update is included; protect and advance the independent checkpoint and startup policy. No network administration, live role-management UI, hardware-backed key store, Windows ACL review, denial-of-service certification, or independent production security certification. Candidate role/credential changes remain trusted local-operator actions; the staged-file ownership proof mechanism is described separately and does not by itself authorize activation. There is no silent fallback to a classical/password-only store.

#### Source

- `src/account_reload.rs`: trusted capability, strict validation, CAS, bounded drain, state/key history, activation audit.
- `src/server.rs`: AUTH3 immutable generations, authentication and per-command admission guard, old session rejection, shutdown barrier.
- `src/account_lifecycle.rs`: canonical configuration fingerprint reused by key enrollment proofs and activation.
- `src/bin/atomdb-server.rs`: `users-config-fingerprint` and explicit local stdin controller.
- `tests/account_reload.rs`: real raw, relational and CLI loopback TLS tests.


---

<a id="doc-backup-format"></a>
## Backup Format

### ATOM DB authenticated full snapshot archive v1
Separate from native .atomdb. Suggested suffix .atomenc (distinct from user Chunk Locker .atom). Binary bytes, all integers little-endian.
Header: magic ATOMBKP1 (8), database mode (1 raw, 2 relational; 1 byte), optional-key flag (0 or 1; 1 byte), encrypted-origin flag (0 legacy or plaintext-source, 1 protected-source; 1 byte), reserved zero (1 byte), random Argon2 salt (16), random XChaCha nonce prefix (16), committed byte length (u64). Total 52 bytes.
Ciphertext frames: exactly min(remaining, 1 MiB) bytes plus detached 16-byte Poly1305 tag. Always followed by final empty frame with 16-byte authentication tag. Frame count derives from authenticated length; no padding/trailing bytes.
Nonce = 16-byte prefix || u64 frame index. AAD = full 52-byte header || u64 index || u32 frame plaintext length || final flag byte (0 data, 1 final). Argon2id v1.3 fixed parameters m=65,536 KiB, t=3, p=1, 32-byte output, optional exactly-32-byte secret. Raw password bytes; no implicit truncation or normalization.
The archive length must equal 52 + committed_bytes + 16*(ceil(committed_bytes/1MiB)+1), checked for overflow. Restore must validate the entire archive, then validate restored database structure before publishing. Header/mode accepted only for formats stated here. Archive version is not database engine release version.

CLI:
- atomdb backup SOURCE.atomdb NEW.atomenc PRIVATE_PASSWORD_FILE [PRIVATE_BINARY_KEY_FILE]
- atomdb rel-backup SOURCE.atomdb NEW.atomenc PRIVATE_PASSWORD_FILE [PRIVATE_BINARY_KEY_FILE]
- atomdb verify-backup ARCHIVE PRIVATE_PASSWORD_FILE [PRIVATE_BINARY_KEY_FILE]
- atomdb restore NEW.atomdb ARCHIVE PRIVATE_PASSWORD_FILE [PRIVATE_BINARY_KEY_FILE]

Use a password file readable only by your OS user, and a separately generated random 32-byte key file if desired; never pass actual passwords in command arguments. Password file bytes are literal (including trailing newline). Keep both safe or recovery is impossible. New files only: existing names are rejected. Verify authenticates the envelope without restoring; restore additionally checks database structure. Ordinary restore explicitly creates a plaintext .atomdb only for origin flag 0. Protected-source archives (flag 1) reject plaintext restore and require direct encrypted restore; the encrypted restore API also supports older flag-0 archives. See SECURITY_DETAILS.md. See SECURITY.md for staging, historical page, and crash/durability caveats.


---

<a id="doc-encrypted-commit-journal"></a>
## Encrypted Commit Journal

### Optional encrypted COW commit-intent journal (raw, Unix first)

ATOM DB 0.4.0 remains independent page-based COW engine. Native v1/v2 and
ATOMENC1 unchanged. This is a genuine authenticated write-ahead redo
**commit intent for publishing a COW superblock**, not a full record-level
WAL, point-in-time transaction history, multi-node log or checkpoint
service. Ordinary COW durability already works without a separate
journal. The opt-in path records the intended new committed metadata
before superblock publication, enabling explicit recovery even if the
publication is interrupted. Raw encrypted database only; relational
journaled transactions, Windows journal writing, SDK bindings and
automatic in-place replay are not implemented.

#### Write ordering and guarantees

JournalDb::create/open uses the existing exclusive OS lock and rejects
hard-linked DB files (Unix). Canonical DB path plus ".wal" is the sidecar.
Directory must be independently trusted and support fsync; no alias,
untrusted directory, simultaneous external rename or hardlink changes
allowed. The engine uses the same encrypted data file and COW pages.

1. Transaction closure stages pages; on error/drop, no intent or superblock
   publication. Successful closure flushes staged new encrypted pages.
2. Existing sync_data makes appended page bytes and required file size
   metadata durable, before commit intent. No log required for legacy COW.
3. Compute standard BLAKE2b-512 digest over exact newly appended ciphertext
   frames, bounded 1 MiB buffer; authenticate prior and proposed native
   metadata, database identity, page size, same mode, next generation.
4. Encrypt the fixed-size intent using existing XChaCha20-Poly1305 file
   cipher, distinct journal AAD domain and fresh random 192-bit nonce.
   Write only ciphertext to exclusive temp file in same directory, sync_all,
   re-read exact bytes and authenticate, persist_noclobber sidecar, fsync
   parent directory. No in-place or overwritten pending journal. New raw
   database directory entry also synced before JournalDb::create returns.
5. Publish alternating encrypted superblock with new random nonce, sync_all.
6. Only after successful sync_all, remove this transaction's sidecar and
   fsync parent again; then report commit success. If any persistence step
   fails after transaction entered commit, poison owner, close/reopen or
   explicit recovery. No success acknowledgment with failed sync.

Crash before durable intent: old committed snapshot remains; uncommitted
tail not published, may leave encrypted temporary file. Crash after
intent before valid new header: explicit journal recovery can use
authenticated intended metadata and verified appended bytes. Crash after
header sync before sidecar cleanup: pending intent still present, existing
latest header is recognized as already committed. In either pending case
ordinary encrypted open fails closed (including native FFI callers), and
explicit journal inspection/recovery is required. An interrupted caller
may not have received success but durable intent can represent a valid
intended transaction; operator explicitly selects intended generation.

Raw and relational legacy **ordinary** encrypted create/open check canonical
sidecar path and reject any pending file. No sidecar is created for normal
commits. No persistent on-disk flag mandates journal per transaction;
JournalDb API selects it for each write. On non-Unix opt-in writer refuses
before creating or opening database because parent directory fsync semantics
have not been verified. Legacy ordinary engine path remains available.
Existing read-only header inspection reports pending_journal; explicit
selected-header recovery remains non-destructive and warns possible loss of
a newer intended commit, even if pending journal itself is damaged.

#### Journal format

Fixed 8,328 bytes, no application record plaintext:
- 32-byte public AAD header: "ATOMJNL1" magic, 16-byte authenticated file
  identity, u32 mode, u32 page size.
- 24-byte fresh random nonce.
- 8,256-byte encrypted body: exact native previous and next logical
  4,096-byte headers, then 64-byte BLAKE2b-512 appended ciphertext digest.
- 16-byte authentication tag.

Digest domain "ATOM DB journal appended ciphertext v1" plus zero byte,
AAD header, previous and next logical encoded metadata, exact physical
frame byte range between previous and intended committed page boundaries.
The file cipher uses same standard AEAD key with distinct AAD and independent
random XChaCha nonce per journal. No custom cryptographic primitive; no
password/key material stored in sidecar. The authenticated envelope and
header mode/identity constrain to source. Intent cannot authenticate
different database identity or stale newer-generation source. Replaced
valid old ciphertext frame in newly appended range is detected.

Threat model offline mutation of DB and log while no trusted cooperating
process holds lock. This is not a sandbox against hostile native process,
untrusted parent directory or key compromise; no guaranteed freshness if
attacker restores whole previous DB or deletes sidecar and rolls back data.
Digest covers newly appended frames, not all previously committed frames.
Use independently trusted external exact rollback anchor where freshness
is required. An anchor from before a journaled commit may be stale or
invalid following header publication; no automated cross-system advancement
or combined atomic external anchor protocol provided.

#### Explicit non-destructive recovery

Inspect source (read-only exclusive lock) and sidecar, verify format,
authentication, identity, predecessor and intended generation transition,
available page boundary, exact newly appended ciphertext digest. At least
one authenticated exact previous superblock required, and highest valid
superblock must equal predecessor or intended metadata. Reject stale/
foreign/malformed/tampered/length-mismatch journal, unexpected generation,
or missing predecessor. Full intended reachable raw integrity check required.

Recovery takes **explicit** intended generation and NEW destination path
with fresh password and optional key. Opens source read-only, validates
journal, compacts logical intended snapshot to fresh encrypted staging,
reopens and byte-compares every raw record, publishes only non-overwriting
destination. Does not repair, delete, truncate or rewrite source or sidecar.
Original source remains blocked while pending. The operator can adopt
verified NEW file using independent migration workflow; no automatic
original-path replacement or clearing uncertain pending journal.
If journal cannot validate, existing explicit selected-header recovery to
NEW file can salvage authenticated older header, with warning possible
loss of later intended commit.

#### Rust / CLI

    use atomdb::journal::JournalDb;
    let mut db = JournalDb::create(path, 4096, password, key)?;
    db.write(|tx| { tx.put(1, b"one")?; Ok(()) })?;

CLI with password file prefix and optional key file:
    atomdb --encrypted PASSWORD_FILE journal-create FILE.atomdb [PAGE_SIZE]
    atomdb --encrypted PASSWORD_FILE journal-put FILE.atomdb KEY UTF8_VALUE
    atomdb --encrypted PASSWORD_FILE journal-delete FILE.atomdb KEY
    atomdb --encrypted PASSWORD_FILE journal-inspect FILE.atomdb
    atomdb --encrypted PASSWORD_FILE journal-recover FILE.atomdb NEW.atomdb GENERATION DEST_PASSWORD_FILE [DEST_KEY_FILE]

No plaintext staging, no destructive auto replay. See
TEST_REPORT_SECURITY.md for actual process-crash, tamper,
torn-header, valid frame replay and performance evidence. Actual physical
power-cut durability and platform filesystem guarantees not established;
test host uses process abort and real sync calls on tmpfs.


---

<a id="doc-encrypted-compaction"></a>
## Encrypted Compaction

### Verified offline encrypted copy-compaction (development)
Engine stays 0.4.0; native v1/v2 and ATOMENC1 storage layout unchanged.

Compaction rebuilds only the current reachable raw key/value tree or every current relational table tree, then creates a packed catalog preserving table IDs, normalized names, column names/order/types/nullability, rows and raw encoded value bytes. It does not preserve old generations, aborted writes or historical pages in the output. It never modifies or deletes the source, including historical ciphertext; this is not secure deletion. Each destination receives its own random salt/file identity and independent XChaCha20-Poly1305 frame nonces, even when the explicit output password/key equals the source credentials.

#### Use
Rust: open the protected source with Db::open_encrypted or RelDb::open_encrypted; call compact::encrypted_raw or compact::encrypted_relational with a fresh output pathname, explicit destination password, optional independent 32-byte key file. Existing plaintext compaction API remains fail-closed when handed encrypted source. No plaintext export/declassification.
CLI:

    atomdb --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] compact-encrypted SOURCE.atomdb NEW.atomdb OUTPUT_PASSWORD_FILE [OUTPUT_KEY_FILE]
    atomdb --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] rel-compact-encrypted SOURCE.atomdb NEW.atomdb OUTPUT_PASSWORD_FILE [OUTPUT_KEY_FILE]

Passwords and keys are literal credential file bytes, not command arguments; bracketed items optional. Existing destination including same source path, hardlink, symlink or directory is rejected. Do not overwrite source or reuse output pathname. No automatic deletion. Fresh output credentials can rotate offline (old source remains under old credentials). Compaction is not online or in-place. Storage mode/page size unchanged.

#### Verification and memory
1. Acquire the existing exclusive source lock; require a protected, healthy committed database. Explicit recovery of a selected surviving authenticated generation is separate; see SECURITY_DETAILS.md.
2. Check reachable tree structure, checksums and per-page AEAD. Relational source check verifies every catalog/table and decodes each row.
3. Exclusively create a temporary file in the destination directory; initialize a fresh authenticated envelope before writing any database content; only encrypted bytes written. Use existing sorted bulk packer with an ordered snapshot cursor (bounded by tree depth/page structure plus individual record limit). Relational compaction packs each table independently, tracks bounded table IDs/root mappings, then packs the catalog and commits. Relational existing integrity check retains up to its documented maximum table count of 65,536 catalog descriptors; no assertion of strict process RSS. Rows are streamed, not all loaded.
4. Close and reopen the encrypted staged destination using output credentials; authenticate all reachable pages and compare every raw key/value byte against source (including overflow values). Relational checks compare all table IDs, names, schemas and row counts, then compare every raw encoded row byte across paired cursors. Empty tables and typed NULL values preserved.
5. Publish only verified ciphertext using existing tempfile no-clobber publication and Unix directory metadata sync. A concurrent destination creator is not overwritten. Normal failures remove only our own temp file. Power loss may leave an encrypted temp file; directory sync error after publication may leave destination existing. No claim of Windows directory-entry power-loss durability. Source lock held throughout.
The report contains source generation, visible records (not catalog records), table count (zero raw), source/destination logical file bytes and physical file bytes. The output starts a new generation history; compare source generation only as provenance. Healthy empty databases also supported; output may be same size as or larger than input if no stale pages, and this is valid.

#### Threat model
No plaintext on disk from this operation; process memory, page cache, swap, deliberate result output and privileged runtime access remain outside encryption-at-rest guarantee. Source reachable authentication errors abort with no output. Unreachable stale corruption is not a reason to copy or preserve unused pages; compaction does not repair or certify historical snapshots. No rollback attacker guarantee, no in-place key rotation, no automatic key destruction. See SECURITY_DETAILS.md and SECURITY.md. Source encrypted files remain under old credentials and are untouched; retirement is a separate authorized action.


---

<a id="doc-encrypted-recovery"></a>
## Encrypted Recovery

### Explicit authenticated surviving-snapshot recovery (development)
The engine remains 0.4.0; native raw v1, relational v2 and the ATOMENC1 physical format are unchanged.

Never silently downgrade or roll back an encrypted database. The ordinary encrypted open path is still strict: a failed authenticated envelope or either truncated/damaged superblock is an error. Explicit recovery is separate and can only recover a generation whose header independently authenticates and whose selected reachable data fully validates. It may discard later changes from the new output; it never changes the source. The operator must explicitly choose a generation; no automatic fallback even if only one candidate remains.

#### Inspect and choose
Use the original password and optional external key file to authenticate the existing encrypted envelope. The source is opened with an OS-level read-only handle and the same exclusive database lock; if an exclusive lock cannot be obtained, stop rather than weaken locking. The inspection independently authenticates each slot using its file identity/mode/page size/slot ID/logical offset-bound AEAD, checks native header CRC and metadata, slot/generation parity, expected mode and page size, and physical availability of the committed data-page range. Inspection reports only metadata, never record values, and never chooses a generation.

    atomdb --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] inspect-recovery SOURCE.atomdb
    atomdb --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] rel-inspect-recovery SOURCE.atomdb

Statuses:
- Candidate: authenticated header, correct native metadata/slot/mode/page size and available committed byte range. This is NOT a declaration that every reachable page is authentic; the selected generation must pass full recovery validation.
- UnreadableOrUnauthenticated: missing/truncated/damaged/authentication-failed header slot, or an I/O error.
- InvalidNativeMetadata: AEAD authenticated but native header invalid.
- WrongSlot: generation and slot mismatch, or a nonempty generation-zero header.
- ModeOrPageSizeMismatch: authenticated header inconsistent with authenticated envelope.
- TruncatedCommittedData: advertised committed native pages not physically present or arithmetic invalid.

Generation zero is valid for an empty store; both identical original generation-zero headers are equivalent. When one complete empty header survives and the physical file ends within the other header slot, explicit empty recovery is allowed. Otherwise completed pages are required according to selected header. A candidate is not assumed newest when another slot is unavailable. The inspection/selection is reopened under its own lock at recovery; data is validated again. Wrong password/missing key/mismatched mode or invalid envelope aborts inspection and recovery, with no plaintext fallback.

#### Recover selected generation

    atomdb --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] recover-encrypted SOURCE.atomdb NEW.atomdb GENERATION OUTPUT_PASSWORD_FILE [OUTPUT_KEY_FILE]
    atomdb --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] rel-recover-encrypted SOURCE.atomdb NEW.atomdb GENERATION OUTPUT_PASSWORD_FILE [OUTPUT_KEY_FILE]

Bracketed arguments are optional; omit brackets. Credential files contain exact bytes and should be secured. The generation is explicit and must be a currently authenticated eligible candidate. The output pathname must not exist; same source, symlink/hardlink/other existing destination rejected. Password and optional key file for the output are supplied explicitly. The source remains read-only at OS and storage wrapper layers; source transactions are disabled. The selected snapshot passes the engine's full reachable integrity check before a fresh encrypted compacted copy is built, and the staged result is reopened, checked, and compared byte-for-byte to selected source. Every visible relational table ID, name, schema and raw row value is preserved; deleted/obsolete/aborted records and later snapshots are not carried into the new file. No plaintext staging or normalization/repair in place.

Rust APIs: recovery::inspect, recovery::raw, recovery::relational, DatabaseMode, HeaderInspection/RecoveryInspection/RecoveryReport. The report records selected generation, both slot statuses, physical source bytes, visible copied tables/records and physical/logical output sizes. possible_later_commit_loss is true if any slot was invalid/unavailable or a newer candidate than selected exists. Even false does not guarantee adversarial rollback protection. The fresh output has its own generation history, salt, file identity and nonce stream. No source repair, no automatic source deletion, no destructive attempt counters.

#### Safety and limits
If the selected snapshot's reachable tree, row data or AEAD fails, recovery aborts without publishing output. An authenticated but corrupt selected generation is not silently substituted with another candidate. To try a different candidate requires another explicit call and new destination. On normal error only private encrypted staging files created by the operation are cleaned. Power loss can leave encrypted staging or the published output; source remains untouched. Directory sync may fail after publication; check destination before retry. Recovery of overwritten/unauthenticated/deleted data, lost keys or arbitrary physical corruption is not guaranteed. All historical ciphertext remains in source.

No external monotonic anchor / cryptographic committed tree root / per-frame replay protection; an adversary can replay a whole previously valid file or an older same-position authenticated frame. Recovery does not prove an unavailable slot was newer, or that the chosen header is the most recent ever committed. Actual power loss, storage/controller torn sectors, hostile filesystem fuzzing, Android/macOS device validation, online recovery/repair, WAL/PITR and independent security review remain pending.


---

<a id="doc-live-encryption-format"></a>
## Live Encryption Format

### ATOM DB opt-in authenticated random-access database format (development)
Engine release remains unreleased 0.4.0. Native raw format v1 and relational v2 bytes remain independently readable/writable through the old plaintext APIs. The new outer backing format uses the same .atomdb extension and distinct magic ATOMENC1. It is inspired by Chunk Locker's per-chunk authenticated encryption and optional external key concept, **not** binary-compatible with the user's .atom container. Unlike sequential .atom archives, a point lookup reads only its needed 4–64 KiB database pages. No password-attempt counter or automatic destruction.

#### Envelope
Fixed 4096-byte prefix. All integer fields little-endian. Byte 0..8 magic ATOMENC1; byte 8 native mode (1 raw, 2 relational); byte 9 key-file required flag; bytes 10–11 reserved zero; bytes 12–15 native page size (4096, 8192, 16384, 32768 or 65536). Bytes 16–31 random Argon2id salt; 32–47 random file identity; 48–71 random 24-byte envelope nonce. Bytes 72..4080 zero/reserved, last 16 bytes detached Poly1305 tag over empty plaintext, with all preceding envelope bytes as associated data. Argon2id v1.3 m=65,536 KiB, t=3, p=1, 32-byte key, exact password bytes (1–1024), optional exact 32-byte external key file passed as Argon2 secret. No attacker-chosen KDF parameters or custom cryptographic primitives.

#### Frame layout
Each frame = independently generated random 24-byte nonce || ciphertext (same length as logical block) || 16-byte tag. XChaCha20-Poly1305. All nonce generation failures stop the write. Fresh random nonces on every write including reused IDs after abort and alternate superblock writes; nonce collision probability is not zero but negligible for appropriate RNG and file lifetimes. No counter rollback/reuse issue.

- Physical offset 4096: authenticated logical 4096-byte superblock slot 0, physical length 4136.
- Physical offset 8232: authenticated logical 4096-byte superblock slot 1, physical length 4136.
- Physical offset 12368: data page 1; page `i` physical offset = 12368 + (i-1)*(page_size+40), checked u64 arithmetic. Logical offset = 8192 + (i-1)*page_size, unchanged native format.
- Frame AAD exactly 46 bytes: magic (8), file identity (16), mode (1), block kind (1; 1 superblock, 2 page), page size u32 (4), slot ID (0/1) or page ID (1+) u64 (8), logical offset u64 (8).
- Offset/length calculations checked; no whole-database scanning for open or point lookup. A read of one page requires its independent authentication. Existing logical tree checks and CRC retain accidental corruption detection but AEAD is the authentication mechanism.
- Stats.file_bytes and Stats.committed_bytes remain logical native bytes; Stats.physical_file_bytes is physical bytes on disk, including encrypted envelope/frame overhead and any uncommitted tail; Stats.encrypted indicates backing. Incomplete uncommitted physical data tail ignored by logical length floor; committed truncation rejected.
- Existing COW commit ordering remains: encrypt/write private pages, sync data, encrypt/write alternate header, sync all, acknowledge. If an encrypted superblock is torn or fails authentication, normal open refuses entire file instead of silently accepting an older snapshot. Explicit recovery of a caller-selected surviving authenticated generation to a new encrypted target is now supported; see SECURITY_DETAILS.md. Abrupt process abort before publication of a new superblock preserves old committed tree in the tested case.

#### API/CLI
Rust: Db::create_encrypted / Db::open_encrypted and corresponding relational methods, same CRUD/SQL and transaction APIs; encryption::copy_raw / copy_relational (verified offline copy to new encrypted file, also works with already encrypted source for offline rekey), backup::raw / relational support encrypted open handle, backup::restore_encrypted directly publishes encrypted snapshot. Source preserved; destination must not exist. No plaintext intermediate database generated during these copy/restore operations. Full snapshot copies include earlier committed pages, not secure deletion or compaction. Explicit raw and relational encrypted copy-compaction rebuilds only visible records into a freshly encrypted file; see SECURITY_DETAILS.md.

CLI examples (password/key files contain exact bytes, protect permissions; never include passwords as arguments):
```
atomdb --encrypted DB_PASSWORD_FILE [--key-file DB_KEY_FILE] create private.atomdb 4096
atomdb --encrypted DB_PASSWORD_FILE [--key-file DB_KEY_FILE] put private.atomdb 1 VALUE
atomdb --encrypted DB_PASSWORD_FILE [--key-file DB_KEY_FILE] get private.atomdb 1
atomdb --encrypted DB_PASSWORD_FILE [--key-file DB_KEY_FILE] rel-create relational.atomdb 8192
atomdb --encrypted DB_PASSWORD_FILE [--key-file DB_KEY_FILE] sql relational.atomdb "SELECT * FROM notes;"
atomdb --encrypted DB_PASSWORD_FILE [--key-file DB_KEY_FILE] encrypt-copy plain.atomdb new.atomdb
atomdb --encrypted DB_PASSWORD_FILE [--key-file DB_KEY_FILE] rel-encrypt-copy plain-rel.atomdb new-rel.atomdb
atomdb --encrypted DB_PASSWORD_FILE [--key-file DB_KEY_FILE] backup private.atomdb archive.atomenc ARCHIVE_PASSWORD_FILE [ARCHIVE_KEY_FILE]
atomdb --encrypted DB_PASSWORD_FILE [--key-file DB_KEY_FILE] restore restored.atomdb archive.atomenc ARCHIVE_PASSWORD_FILE [ARCHIVE_KEY_FILE]
```
Bracketed arguments optional, do not type brackets. Existing .atomenc backup format remains readable; byte 10 now records authenticated encrypted-origin flag (0 old plaintext-source archives, 1 protected source). Older release rejects new flag safely. A protected-origin archive refuses plaintext restore even with valid password; requires direct encrypted restoration. Plaintext compact and record-stream export refuse encrypted source; explicit encrypted compaction with separate output credentials is supported; explicit declassification export not implemented. Plaintext old open rejects new protected envelope.

#### Threat model and explicit limitations
- Protecting data at rest against unauthorized read/write and accidental corruption when DB/credentials are closed; encrypted pages, overflow, indexes, table catalog, COW staged disk pages and superblocks. Metadata (mode, page size, presence of key file, approximate file size and write patterns) is visible. Password guesses offline are possible; strong password/independent key necessary. No destructive attempt counter.
- Authentication rejects modifications, frame swaps between identities/types/slots/page IDs, damaged/truncated committed files and wrong password/key. It cannot prevent replay of a **previous valid same-position frame** or a whole previously authenticated file without trusted external state or a cryptographically committed tree root (not implemented). Adversarial rollback/replay resistance is not claimed. A valid frame from an aborted reused page ID could be replayed; COW normal crash semantics remain distinct from active tampering.
- Process memory, caches, SQL query results, clipboard, CLI output and script files are plaintext by design; OS swap/core dumps/privileged process inspection outside scope. The cipher/KDF buffers and encrypted snapshot writer's staging are zeroized using established library; not a guarantee of complete process memory erasure. Encrypted CLI intentionally prints requested values (hex/text); no internal secret logging. Keep passwords/key files secured and never store production secrets in source.
- Advisory/exclusive file lock prevents cooperating access; Windows mandatory lock prevents second raw file handle writes, Linux advisory does not. An attacker with OS/kernel/root access, credentials or runtime code execution is outside threat model. No automatic repair or downgrade. New-file directory entry durability, real power-cut/torn-sector behavior, cross-platform comprehensive tests, hostile-file fuzzing and independent cryptographic review remain pending.
- Archived snapshots and migration retain historical committed pages (encrypted). Online key rotation, anchored rollback protection, WAL/MVCC, server TLS/RBAC/audit/rate limiting, complete resource limits and distributed infrastructure remain pending. Offline copy-rekey uses independent random salt/file identity, old file remains encrypted under old credentials; retiring old copies is a separate explicit operation.


---

<a id="doc-managed-dek-rotation"></a>
## Managed Dek Rotation

### Managed relational data-key rotation (0.4.0 development)

This is actual **DEK replacement**, not ATOMENC2 credential/KEK rewrap. An opt-in managed directory contains a private process lock, authenticated durable CURRENT manifest and native journaled encrypted .atomdb epoch files. A fresh independently random DEK re-encrypts all committed logical native pages (including historical copy-on-write pages), preserving database identity, table/catalog/page IDs and row versions. Authenticated manifest stores identity, random file ID, epoch, minimum data generation and minimum credential generation. Independent random management key is distinct from DB password/key. File/path bounds, private Unix permissions, no symlinks or hard links for active files, exact authenticated envelope and directory locking. No new underlying engine or crypto primitive.

1. Open source with exclusive journal-aware DB lock, verify current semantic integrity and authenticated pages; reject pending journal until explicit recovery.
2. Quiesce shared readers/writers under the owner mutex. Copy to a random new private epoch file, re-encrypt with fresh DEK and new wrapping credentials, preserve identity and increment data/credential generations. Reopen candidate, authenticate and compare every committed logical byte except the explicitly advanced superblock, check actual relational data/index integrity. No plaintext file or unbounded data collection.
3. Sync candidate and directory, atomically rename+sync authenticated CURRENT. Only then swap the live in-process handle. Existing snapshots remain readable because page IDs and old committed versions were copied; stale optimistic writes conflict due generation advancement. Existing authorized server sessions can continue without reconnecting because database identity is preserved. All operations wait during the copy; this is **quiesced live handle cutover, not nonblocking online rotation**.
4. Previous epoch file/ciphertext is retained untouched for explicit operator retention/retirement; no automatic destructive action. Old credentials cannot open the current managed epoch. Historical files/copies remain decryptable by their historical credentials; key destruction/secure erasure on SSD/HSM and remote copies not asserted. Do not serve retired paths. A trusted directory and external current epoch/identity are operational requirements.

On any CURRENT publication error, poison old live handle (rename may already have occurred); reopen and inspect authenticated manifest rather than retry blindly. If process aborts before manifest rename, managed reopen uses old epoch; after rename, process crash recovery opens new epoch (physical power loss not simulated). Both old and new generation files have explicit unique paths; no fallback to previous epoch when wrong password. Caller must retain checkpoint externally to reject malicious replay of old valid manifest, and exact external ciphertext anchor for within-epoch rollback. No claim that colocated management key or manifest alone defeats adversarial whole-directory rollback. File-level journal remains authenticated COW intent journal, not general logical WAL/PITR.

#### Existing data / offline CLI (Unix)

All password/secret files are private single-link regular files, chmod 600. Use new paths.
```sh
atomdb managed-key-generate NEW_MANAGEMENT_KEY_FILE
atomdb --encrypted old-password-file managed-rel-create NEW_MANAGED_DIR MANAGEMENT_KEY_FILE 4096
atomdb --encrypted old-password-file managed-rel-sql NEW_MANAGED_DIR MANAGEMENT_KEY_FILE "CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO t VALUES(1,'မြန်မာ');"
atomdb --encrypted old-password-file managed-rel-status NEW_MANAGED_DIR MANAGEMENT_KEY_FILE
atomdb --encrypted old-password-file managed-rel-rekey NEW_MANAGED_DIR MANAGEMENT_KEY_FILE new-password-file
atomdb --encrypted new-password-file managed-rel-check NEW_MANAGED_DIR MANAGEMENT_KEY_FILE
# adopt existing encrypted relational database (source preserved):
atomdb --encrypted old-password-file managed-rel-import EXISTING.atomdb MANAGEMENT_KEY_FILE NEW_MANAGED_DIR new-password-file
```

Pending journal inspection/recovery (stopped service only):
```sh
atomdb --encrypted current-password-file managed-rel-inspect DIR MANAGEMENT_KEY_FILE
# Use exact identity, epoch and authenticated intended generation from inspection:
atomdb --encrypted current-password-file managed-rel-recover DIR MANAGEMENT_KEY_FILE IDENTITY_HEX EPOCH INTENDED_GENERATION new-password-file
```
The authenticated pending intended generation is verified in a read-only locked source. Recovery reconstructs only the intended and intended+1 authenticated native superblock, copies every committed page to fresh DEK, verifies exact target, preserves old .atomdb and WAL bytes, and atomically activates a new managed epoch with same identity. Crash before journal intent preserves prior committed state and needs no pending recovery; crash after intent or header can recover intended. Explicit recovery refuses wrong generation, identity or epoch. Never silently discard data or repair in-place.

#### Live strict PQ relational server (Unix, server-pq)

The same configured backend identity and AUTH3 account proof remain valid after data-key rotation. Provision AUTH3 users against identity printed by managed status; strict ML-DSA certificate chain separately.
```sh
atomdb-server serve-rel MANAGED_DIR db-password-file users-file tls-cert.pem tls-key.pem audit.log 127.0.0.1:7040 --managed-key-file management.key --require-owner-keys --strict-pq-certs --data-key-rotation-stdin --account-reload-stdin
```
Local trusted stdin only, not remote SQL or role. Tabs below are actual separators:
```text
rekey-status
rekey<TAB>EXPECTED_EPOCH<TAB>NEW_PASSWORD_FILE[<TAB>NEW_DB_KEY_FILE]
status
reload<TAB>EXPECTED_AUTH3_FINGERPRINT<TAB>NEW_AUTH3_STORE
```
A stale epoch refuses repeated rotation. Operator response DEK-CONTROL OK only after durable manifest and live swap. Active server's existing TCP session can proceed after rotation; client deadlines may expire on long copy, so application must treat uncertain mutations carefully. Management password/DEK files stay local; no remote process control. On restart use new **data** credential (account passwords remain separate). Keep management key and current epoch independently protected. Do not reuse existing passwords as management key.

#### Developer API

Rust: `ManagedRelDb::create/open/open_with_checkpoint/import_existing/rotate_data_key/inspect_pending/recover_pending`; `shared()` retains current native journaled handle across rotation. C: `atomdb_managed_capability` returns 1 on supported Unix builds; `atomdb_managed_open`, `atomdb_managed_checkpoint`, `atomdb_managed_rotate`; existing relational SQL/check/backup and close work on the managed handle. Minimum checkpoint 24 bytes (identity 16 + epoch LE u64). Python:
```python
import os
from atomdb import connect_managed
# Store independently in protected key custody; do not regenerate on open.
manager_key = os.urandom(32)
with connect_managed("new-dir", password=old_pw, management_key=manager_key, create=True) as db:
    db.execute("CREATE TABLE items(id UNSIGNED PRIMARY KEY, label TEXT)")
    db.execute("INSERT INTO items VALUES(1,'မြန်မာ')")
    current = db.checkpoint()
    new_epoch = db.rotate_data_key(int.from_bytes(current[16:], "little"), new_pw)
    trusted_checkpoint = db.checkpoint()
    print(db.query("SELECT * FROM items"))
# On restart pass new_pw, manager_key, and minimum_checkpoint=trusted_checkpoint.
```
Unix only; Windows native SDK compile/runtime supports previously implemented embedded features, not managed directory cutover. Journaled data recovery and live AQ control are development features with actual tests, not independent certification. Apple/Android actual runtime and physical power-loss proof remain outstanding.

Sources: src/managed_rotation.rs, src/rotatable_envelope.rs, src/encrypted_file.rs, src/journal.rs, src/relational.rs, src/snapshot.rs, src/{main,ffi}.rs, src/bin/atomdb-server.rs, include/atomdb.h, sdk/python/atomdb.py. Test functions unit managed_rotation::tests, tools/qa/managed_dek_e2e.py, tools/qa/managed_local_sdk_e2e.py, examples/managed_rotation_bench.rs. Exact results in TEST_REPORT_SECURITY.md.

Externally trusted minimum checkpoint export (24-byte identity + epoch, non-secret but store outside the replayable directory):
```sh
atomdb --encrypted new-password-file managed-rel-checkpoint DIR MANAGEMENT_KEY_FILE NEW_CHECKPOINT_FILE
atomdb --encrypted new-password-file managed-rel-verify-checkpoint DIR MANAGEMENT_KEY_FILE TRUSTED_MINIMUM_FILE
```
For a managed server, add `--managed-minimum-checkpoint-file TRUSTED_MINIMUM_FILE` at startup. Trusted operator stdin `rekey-checkpoint<TAB>NEW_CHECKPOINT_FILE` creates a no-clobber checkpoint after a successful cutover. This is an epoch lower bound and identity check, not an authenticated ancestor chain across higher epochs; use independent exact rollback anchor to detect same-epoch ciphertext divergence. For independent durable AUTH3 account-state history add the distinct account activation management key and journal options in SECURITY_DETAILS.md. The same trusted stdin stream can export account checkpoint via `checkpoint<TAB>NEW_FILE`. No operator control is exposed through remote SQL.


---

<a id="doc-owner-key-auth"></a>
## Owner Key Auth

### Database-pinned post-quantum account authentication (development)

Build with `cargo build --release --locked --features server-pq`. A strict ATOMDB-AUTH3 verifier file binds permissions to the encrypted database's 128-bit native identity. Each account has a distinct enrolled ML-DSA-65 public key and an Argon2id password verifier; the private key stays on the owner's or reader's device. The operator's trusted enrollment broadcasts neither private keys nor passwords. Every account in an AUTH3 file is key-bound; mixed or duplicate public keys are rejected. A legacy store cannot be used with `--require-owner-keys`, or with an AUTH3-only server configuration. Classical build rejects AUTH3. The actual datastore identity must match before binding the listener.

Protocol: authenticated TLS 1.3 with X25519MLKEM768 + AES-256-GCM is mandatory. Password alone is only step one. Server sends a fresh OS-random 256-bit nonce plus database identity, and waits for exactly one bounded ML-DSA-65 proof under the existing absolute network deadline. The signed message uses a separate login domain, database identity, nonce, TLS exported keying material (label and negotiated protocol), and account name. The client must pin the expected database identity independently before signing. The proof is useless on a different challenge, database, account or TLS connection. A malformed/wrong/missing proof closes the session, and no SQL/raw operations can execute first. Password-only client gets KEY_PROOF_REQUIRED, not OK; wrong-password and invalid-proofs do not grant access. Existing server RBAC and relational table-ID ACLs apply after successful proof. Read-only principal cannot mutate; scoped relational principals cannot access an unrelated table. Audit records outcome but no password/private key/signature.

#### Local provisioning example

Use trusted offline administrator/device and a protected key store. OpenSSL 3.5+ can generate ML-DSA-65 PKCS#8 DER; this example intentionally creates a private **local file**, not a server key. Use a protected directory with restrictive OS permissions and encrypted storage, and prefer an OS key store for production. Each person generates their own key separately. Do not transmit DER to the server.

```sh
umask 077
openssl genpkey -algorithm ML-DSA-65 -outform DER -out owner.der
atomdb-server key-public owner.der owner.public
atomdb-server identity-rel my.atomdb db-password-file
# Copy the database identity from trusted local output, and pin it on each client.
# The following uses DB_ID as a shell variable containing the 32 hex digits.
atomdb-server users-create-rel-key new-users "$DB_ID" owner admin - owner-password-file owner.public
atomdb-server serve-rel my.atomdb db-password-file new-users tls-cert.pem tls-key.pem new-audit.log 127.0.0.1:7040 --require-owner-keys
atomdb-server --key-login "$DB_ID" owner.der client-sql 127.0.0.1:7040 localhost ca.pem owner owner-password-file query.sql
```

For raw stores use identity-raw, users-create-key (omit ACL list), serve, and client-get/put/delete/check. For additional users append groups with their own password file and public key; relational reader role must specify allowed table names. Use the Rust `Client::authenticate_with_key` or `RelClient::authenticate_with_key` with the expected database ID and `OwnerSigningKey` on the client. `key-public` and new verifier store creation refuse overwrite. The CLI private DER importer bounds size, checks regular file and restrictive Unix permissions, uses a zeroizing input buffer. Windows ACL/OS key-store integration still needs platform-specific validation.

#### Security limits and continuation

Current admin is the owner-capable principal for DB operations; distinct live owner/admin delegation and signed user/ACL CRUD have not yet been implemented. Enrollment files are trusted local operator-controlled files, not signed ownership registries; OS ACL and secure host remain mandatory. Keep `--require-owner-keys` in deployment configuration to reject legacy password-only stores. No silent migration of old verifier files. Staged rotation/revocation/recovery now use the new-key proof lifecycle described in SECURITY_DETAILS.md and require full stop/restart; existing sessions cannot be revoked live yet. Database identity changes during copy/rekey require intentional re-enrollment against the new identity. The legacy hybrid TLS profile uses ordinary PKI. An explicit strict ML-DSA-65 certificate and handshake policy is now available; see SECURITY_DETAILS.md. Opt in at both server and client to reject classical chains/signatures without downgrade. Key compromise, endpoint malware, malicious server operator, SQL/runtime bugs and plaintext in process memory are separate threats. A public signed snapshot is distinct from live database read permission. No production security certification claimed.


---

<a id="doc-post-quantum-security"></a>
## Post Quantum Security

### Post-quantum security architecture (development, 0.4.0)

#### Implemented and enabled explicitly

- Build `cargo build --release --locked --features server-pq --bin atomdb-server` on a supported platform. Both raw and relational Rustls endpoints and matching clients negotiate TLS1.3 **X25519MLKEM768 only**, with AES-256-GCM/SHA384 only. AWS-LC implements the primitives. Classical-only peers cannot negotiate; no automatic fallback; both sides additionally inspect the negotiated group and cipher before application authentication, and disable resumption/tickets in this profile.
- Standard `server` feature remains classical for compatibility; it does not silently represent itself as post-quantum. Explicit build profile displayed at startup. No change to embedded format.
- The legacy hybrid TLS profile permits verified classical CA/hostname certificates; such certificates are not a mandatory post-quantum authentication policy. The separate opt-in strict ML-DSA-65 X.509 and CertificateVerify selection is documented in [SECURITY_DETAILS.md](SECURITY_DETAILS.md#doc-pq-certificate-policy). It preserves mandatory hybrid KEM/cipher selection and verifies trusted CA, hostname and chain signatures without classical downgrade. Strict application-level password + ML-DSA challenge authentication is independently implemented in SECURITY_DETAILS.md. Operational certificate revocation, renewal, key custody and independent review remain unfinished; no claim of quantum-proof identity or FIPS-validated product.
- Opt-in `pq-identity` feature (also included in server-pq): AWS-LC ML-DSA-65 detached signatures of immutable exports, verified using **independently pinned** 1952-byte public key. Manifest magic ATOMSIG1, expected 32-byte DB identity, u64 sequence, u64 content length, SHA-512 content digest, 3309-byte signature. Domain-separated signing of the fixed manifest, streaming content hash (64 KiB buffer); no bespoke primitive. Reject wrong key, DB identity, too-old sequence, changed manifest/data, truncation. Externally trusted sequence required for replay protection. This is a low-level Rust API, not yet Studio publishing, an ownership registry, or a file format replacement. Owner keys generated in memory or imported from externally protected PKCS#8, no plaintext private-key file writer.
- Existing live file and backup encryption uses 256-bit XChaCha20-Poly1305 and Argon2id, optional independent 32-byte key file. Strong random keys remain essential even with quantum threat. Password entropy, endpoint security, AEAD nonce/integrity and key custody matter. AES-256-GCM is the strict network suite, not the existing at-rest primitive.

#### Owner, user, public access model (partially implemented)

AUTH3 strict enrolled key authentication now enforces database identity pinning, TLS exporter binding, one random nonce per session, and existing admin/writer/read-only ACL after both password and proof pass. Live enrollment, role delegation and KEM recipient wrapping remain future work.

1. Owner generates signing and KEM keys on trusted device. Never transfer signing private key to the server. Establish owner identity separately from DB encryption password. Register independently verified public keys; one DB identity, explicit policies; no global master bypass.
2. Owner grants per-user public-key identity, role, scope and expiry (owner, delegated admin, editor, read-only). Verify fresh challenge bound to DB/user/session/TLS channel; prevent replay, enforce revocation and authorization in engine/server for every operation. Key possession proves cryptographic control, not legal ownership.
3. Encrypt data with a random symmetric DEK; wrap per-recipient using standardized ML-KEM-1024 + audited KDF/AEAD envelope where sharing is requested. KEM public key lets senders encapsulate, never read protected data. Read-only enforcement is separate access authorization, not a property of public key encryption.
4. Public release is explicit immutable snapshot: signed with owner ML-DSA key, readable without secret only for data owner chooses to publish. Reader must trust owner public key out of band, verify before exposing; modifying a local copy does not forge owner's signature. Private shared content requires per-recipient decryption. No plaintext public/owner mixing.
5. Key rotation, revocation and encrypted offline recovery, independently trusted rollback anchors, bounded authentication challenges/rate limits, auditable ACLs, UX for key backup and forgotten password. Offline copies cannot be revoked retroactively once a reader has decrypted them; UI cannot enforce DRM against a recipient who controls their own device.
6. Mobile/desktop embedded SDK stays offline independent of server and distributed mode. No mandatory accounts/online calls for local DB use. Native device key stores require platform-specific verification. Do not break existing .atomdb files. Chunk Locker .atom remains separate.

#### Standards and sources

- NIST FIPS 203/204/205: https://csrc.nist.gov/Projects/Post-Quantum-Cryptography
- Rustls provider defaults: https://docs.rs/rustls/latest/rustls/manual/_05_defaults/index.html
- Rustls AWS-LC hybrid group: https://docs.rs/rustls/latest/rustls/crypto/aws_lc_rs/kx_group/static.X25519MLKEM768.html


---

<a id="doc-pq-certificate-policy"></a>
## Pq Certificate Policy

### Strict post-quantum X.509/TLS policy (development, ATOM DB 0.4.0)

This opt-in server-pq policy is stricter than the earlier hybrid key-exchange
profile. It keeps TLS 1.3, X25519MLKEM768 and AES-256-GCM-SHA384 mandatory,
and limits certificate-chain signatures, all presented subject keys, trusted
CA keys, and TLS CertificateVerify to **ML-DSA-65**. No classical signature,
ML-DSA-44/87, mixed chain, or fallback is accepted in this profile.

It is independent of database encryption and AUTH3. Combine it with
`--require-owner-keys` and a database-pinned verifier store for ML-DSA-65
application-account proof. The TLS certificate authenticates a service
endpoint; an account signing key identifies an account, and the table ACL
controls authorized operations. Do not reuse CA/server/account private keys.

#### Entry points

- Build: `cargo build --release --locked --features server-pq`
- Server startup: `atomdb-server serve-rel DB PASSWORD_FILE USERS_FILE SERVER_CHAIN_PEM SERVER_KEY_PEM AUDIT_FILE 127.0.0.1:7040 --strict-pq-certs --require-owner-keys --rel-journal`
  (raw `serve` uses the corresponding raw protocol; relational journal only
  works on supported platforms).
- Client CLI: `atomdb-server --strict-pq-certs --key-login DB_ID OWNER_KEY_DER client-sql 127.0.0.1:7040 localhost TRUSTED_CA_PEM USER USER_PASSWORD_FILE SQL_FILE`.
  Put the strict client prefix first, then the optional key-login prefix.
- Rust: `server::tls_config_strict_pq` and `tls_config_relational_strict_pq`;
  `Client::connect_with_pq_cert` and `RelClient::connect_with_pq_cert`.
- C ABI: `atomdb_remote_open_pq_cert` with unchanged remote-open arguments.
  The legacy symbol `atomdb_remote_open` intentionally retains the
  earlier hybrid/classical-PKI profile; selecting strict mode does not invoke it.
- Python: explicit `require_pq_cert=True`.

```python
from atomdb import connect_remote, Unsigned
from pathlib import Path
with connect_remote(
    "127.0.0.1:7040", "localhost", Path("trusted-ca.pem"), "owner",
    Path("owner.pw").read_bytes(),
    db_identity="YOUR_INDEPENDENTLY_PINNED_32_HEX_DIGIT_ID",
    private_key_der=Path("owner.der").read_bytes(),
    library=Path("libatomdb.so"),
    require_pq_cert=True,
) as db:
    db.execute("INSERT INTO items VALUES(?,?)", (Unsigned(7), "မြန်မာ"))
    assert db.query("SELECT label FROM items WHERE id=?", (Unsigned(7),)) == [("မြန်မာ",)]
```

Rust/CLI/Python strict selectors fail explicitly on unsupported builds.
The historical server-pq API remains available as compatibility mode and
must **not** be described as mandatory PQ X.509 authentication. The
existing embedded-only and classical server APIS remain compatible.

#### Certificate setup (isolated local QA example only)

OpenSSL with ML-DSA support (3.5.10 exercised in QA) can create a private
testing CA and leaf. Use a controlled secure directory, distinct keys,
independently distribute the CA trust certificate, and protect private key
files. The following commands are suitable for a disposable isolated test,
not a production PKI provisioning or key-custody system.

```sh
umask 077
openssl req -x509 -newkey ML-DSA-65 -nodes -days 2 \
  -subj /CN=ATOM-DB-QA-CA -addext 'basicConstraints=critical,CA:TRUE' \
  -addext 'keyUsage=critical,keyCertSign,cRLSign' \
  -keyout qa-ca.key -out qa-ca.pem
openssl req -new -newkey ML-DSA-65 -nodes -subj /CN=localhost \
  -keyout server.key -out server.csr
printf '%s\n' 'basicConstraints=critical,CA:FALSE' 'keyUsage=critical,digitalSignature' \
  'extendedKeyUsage=serverAuth' 'subjectAltName=DNS:localhost' > server.ext
openssl x509 -req -in server.csr -CA qa-ca.pem -CAkey qa-ca.key -CAcreateserial \
  -days 2 -extfile server.ext -out server.pem
```

For intermediate CAs, append their certificates after the leaf in the
server-chain PEM. The client's PEM trust bundle must contain only intended,
independently trusted ML-DSA-65 CA certificates. Including an unrelated
classical CA in the bundle is a hard error. For deployed systems, prefer
an appropriately protected offline CA, short-lived leaf certificates,
documented trust-root rotation and independent security review. Never
publish or embed a CA/private account key with an SDK.

#### Implementation and guarantees

- `src/pq_tls_policy.rs`: restrict WebPKI's **path verification algorithms**
  and TLS signature scheme mapping, not merely the order of preferences.
  Additional bounded DER-profile checks require canonical ML-DSA-65 algorithm
  identifiers, 1952-byte public keys and 3309-byte signatures, using
  Rustls/WebPKI's full certificate parser for the X.509 structure. All
  presented intermediates (including unused ones) are checked. No custom
  signing or signature verification algorithm.
- The server rejects configuration with a nonmatching private key, a
  classical/mixed supplied certificate chain, or non-ML-DSA-65 signer.
  Rustls/AWS-LC generates the actual CertificateVerify signature.
- The client restricts all roots and calls through to Rustls WebPKI for
  certificate-path signatures, hostname/SAN, validity time and server
  CertificateVerify. Trust anchors are accepted as external trust inputs;
  their self-signatures are not evidence of trust. No application password
  or private-key login proof is sent until this verification succeeds.
- TLS 1.2 forbidden, ALPN protocol and KEM/cipher checks retained, TLS
  resumption and tickets disabled for server-pq. Certificate policy has no
  automatic fallback to the compatibility profile.
- A maximum of 16 presented certificates and 64 KiB per presented or trusted
  certificate limit the strict-policy parsing surface. Configuration paths
  continue using existing bounded PEM loading and Unix key permission checks.

#### Limits and deployment gates

This is not independent security certification, quantum-proof endpoint
security, public CA ecosystem support, or automatic certificate revocation.
The current trust store is explicitly supplied by the operator; CRL/OCSP
policy, online certificate renewal, hardware-backed key custody, trust-root
distribution/rotation with rollback protection and cross-platform runtime
validation remain unfinished. Expired/wrong-name/untrusted chains are
handled by WebPKI; operational deployment must independently establish
trusted CA inputs. Compromised client/server keys or decrypted endpoint
data remain outside TLS protection. Account lifecycle management is a
separate subsystem. The strict C ABI/Python support does not yet imply all
other SDK wrappers expose the selector.

#### Reproducible validation

```sh
cargo test --offline --locked --release --features server-pq --test pq_certificate_policy -- --test-threads=1
cargo build --offline --locked --release --features server-pq
python3 tools/qa/pq_certificate_sdk_e2e.py
```

See `TEST_REPORT_SECURITY.md` for executed results and
artifacts; do not interpret the commands alone as a passed test.


---

<a id="doc-relational-journal"></a>
## Relational Journal

### Encrypted relational commit-intent journal (development)

This is an opt-in authenticated COW commit publication journal for relational databases, extending the previously verified raw intent journal. It is not a general logical WAL, MVCC garbage collection, group commit or point-in-time recovery log.

For each mutating transaction on an opted-in handle: flush staged copy-on-write pages, sync ciphertext, build an authenticated encrypted intent binding the old/new superblocks and exact appended ciphertext digest, persist it exclusively in the database directory and sync that directory, write and sync the new authenticated superblock, then clear the committed sidecar and sync its directory. Read-only/no-op commits do not create an intent. Failed SQL scripts and explicit rollbacks publish no new header. New database identity/mode and generation are verified; raw/relational intent cannot be interchanged. An abandoned intent blocks ordinary open; no silent in-place repair, rollback, or dumping partial records.

#### Usage

Unix directory durability and single-link guard are mandatory; other platforms fail explicitly before creating a journaled database. Use trusted destination directory and sufficient disk. A mode flag is per opened handle, not a permanent file-format change. Existing encrypted relational .atomdb files remain compatible.

```sh
atomdb --encrypted password-file rel-journal-create data.atomdb
atomdb --encrypted password-file rel-journal-sql data.atomdb "CREATE TABLE items(id UNSIGNED PRIMARY KEY, label TEXT); INSERT INTO items VALUES(1,'ok');"
atomdb --encrypted password-file rel-journal-sql-file data.atomdb script.sql
# If an interrupted commit left a pending authenticated intent:
atomdb --encrypted password-file rel-journal-inspect data.atomdb
atomdb --encrypted password-file rel-journal-recover data.atomdb NEW.atomdb INTENDED_GENERATION new-password-file
```

Rust: RelDb::create_encrypted_journaled or open_encrypted_journaled. C ABI flag ATOMDB_JOURNALED=8 requires encrypted relational mode; Python Database(..., journaled=True, password=...). For a dedicated relational server: `serve-rel ... --rel-journal` on Unix; use `--require-owner-keys` in strict owner mode. These options are independently explicit. Recovery copies to a new file with new credentials, preserves all logical rows, table identities/catalog history/constraints/index mappings; new encrypted physical database identity means credentials and owner-key store must be intentionally re-enrolled. No destructive source changes. Recovery verifies the entire intended relational DB and exactly compares the recovered data; errors fail closed.

Limitations: cooperative trusted local OS/file directory, no aliases, no rollback protection without independently trusted anchor, no hardware power-cut proof; crash subprocess tests are not a power-loss certification. WAL/MVCC work still includes portable directory sync ordering, general WAL/checkpoints, online reclaim, multi-writer transaction semantics, distributed consensus. Windows/Android/macOS runtime not asserted by Linux results.


---

<a id="doc-rollback-anchor"></a>
## Rollback Anchor

### Externally trusted exact encrypted rollback checkpoints

ATOM DB 0.4.0, opt-in Rust and CLI checkpoint functionality. No change to
native v1/v2, ATOMENC1 or existing catalog formats. Ordinary encrypted
open remains strict authenticated-header open; it cannot authenticate
freshness against a whole-file or same-location authenticated replay by
itself. An external trusted checkpoint adds freshness for an exact state.

#### Threat model and guarantees

The caller independently stores the latest accepted checkpoint token in a
trusted non-rollbackable location, e.g. access-controlled external service
with its own durable monotonic policy, trusted secure storage, or an
independently controlled backup retained outside the attacker's reach.
The engine does not implement or attest to such storage. A token is public,
not secret or signed; the authorization is the external location, not the
token format. Saving it next to the DB and allowing an attacker to replace
both defeats this feature. If the attacker can modify caller process memory,
credentials, native code or the trusted external token, this does not help.

A trusted token identifies one exact **encrypted** committed snapshot,
including both physical authenticated header frames and every committed
ciphertext frame (including obsolete committed pages). Verification rejects
whole-file rollback, valid encrypted same-location old-frame replay,
same-length substitution, other database identity, different generation,
truncation and altered committed ciphertext. Uncommitted trailing physical
frames are excluded; crash-before-commit does not itself invalidate the
last committed checkpoint. The digest covers bytes, not simply plaintext
logical records; it detects even otherwise valid older ciphertext frames.
Verification also runs the existing full integrity check, including
relational schema/index consistency. No plaintext staging, no custom crypto,
no destructive password counters. Standard RustCrypto BLAKE2b-512 already
pinned in the core. Raw and relational only; plaintext format rejected.

Threat model: offline file tampering while no trusted DB process holds
its lock. The normal exclusive file lock protects cooperating processes
(and platform-specific mandatory Windows lock semantics). This is not a
sandbox or proof against concurrent hostile writes by a process ignoring
advisory locking. The application must always use anchored open for
trusted DB operations; no hidden marker forces that policy for clients
that intentionally call ordinary unanchored APIs.

#### Token format (112 bytes)

All numeric fields little-endian:
- 8-byte magic ATANCH01.
- 16-byte random authenticated encrypted envelope file identity.
- u32 native database mode (raw 1 / relational 2), u32 page size.
- u64 generation, u64 exact committed physical ciphertext length.
- 64-byte BLAKE2b-512 digest of domain separator "ATOM DB trusted exact
  ciphertext checkpoint v1" plus zero byte, first 48 token bytes, and
  exact physical ciphertext prefix from offset zero to committed length.
- Hex representation 224 ASCII characters; parser accepts upper/lowercase
  and outer whitespace, bounds checkpoint file to 226 bytes.

The physical boundary is envelope 4096 plus two 4136-byte encrypted
superblocks plus (page size + 40) times authenticated committed page count.
The digest reads in a 1 MiB buffer, not the entire prefix in RAM. Capture
and verify are O(committed physical bytes) plus semantic integrity check.
This is a full checkpoint scan, not constant-time or an incremental Merkle
tree. Appropriate at selected trusted checkpoints, not on every interactive
lookup or billion-record commit without measured budget.

#### Rust API

Raw:
    let anchor = db.capture_rollback_anchor()?;
    let bytes = anchor.to_bytes(); // store in independent trusted store
    let expected = atomdb::rollback_anchor::RollbackAnchor::from_bytes(&bytes)?;
    let mut db = Db::open_encrypted_anchored(path, password, optional_key, &expected)?;

Relational: same methods on RelDb. For an already locked handle,
verify_rollback_anchor(&expected) verifies exact current state.
No fallback, no missing token default, no automatic anchor issuance on open.

**Safe advancement protocol:** obtain expected token from trusted store;
open/verify exact anchor with same exclusive database handle; perform intended
transaction(s); after successful commit capture new anchor on that still-locked
handle; durably replace trusted token under caller's monotonic authorization/
compare-and-swap policy; only then acknowledge checkpoint to downstream
application. A crash after DB commit but before external trust advance
leaves old anchor stale and anchored open fails closed. The engine cannot
atomically commit to an arbitrary external store in this scope; there is no
automatic recovery/advancement or claim of crash-proof service availability.
Use the application's separately authorized recovery protocol; never blindly
regenerate anchor from an unverified file solely because of mismatch.
Unanchored strict API still available for explicit manual recovery/inspection,
but must not be used to bypass the trust policy.

Backup/restore, non-destructive compaction and rekey produce a fresh encrypted
file identity. Verify source anchor prior to migration, compare all rows via
existing checked copy operations, then capture and independently authorize
new destination anchor, keep source untouched. Original token must not
authenticate destination. Destructive rollback to older generation requires
explicit recovery and independent trust policy, not automatic anchor refresh.

#### CLI

With exact password file and optional key file prefix:
    atomdb --encrypted PASSWORD_FILE anchor-capture FILE.atomdb
    atomdb --encrypted PASSWORD_FILE anchor-verify FILE.atomdb TRUSTED_HEX_FILE
    atomdb --encrypted PASSWORD_FILE rel-anchor-capture FILE.atomdb
    atomdb --encrypted PASSWORD_FILE rel-anchor-verify FILE.atomdb TRUSTED_HEX_FILE

Capture prints hex only; caller is responsible for storage externally.
Verify rejects missing, invalid, stale, foreign or altered token. These
standalone CLI checks are not protection of subsequent separate CLI
mutations against a race; Rust anchored open retains exclusive handle for
the safe advancement protocol. No C/Dart/JNI anchored SDK binding yet.

Future: trusted external service integration, atomic checkpoint advancement
protocol across systems, incremental authenticated Merkle proofs to reduce
I/O, network authentication, concurrency/MVCC and independent security review.
See TEST_REPORT_SECURITY.md for actual regression and benchmark.


---

<a id="doc-rotatable-credentials"></a>
## Rotatable Credentials

### Optional ATOMENC2 online credential / KEK rewrap

ATOM DB engine release remains 0.4.0. New opt-in encrypted backing envelope
ATOMENC2, existing native raw v1 / relational v2, page layout and indexes
unchanged. Existing ATOMENC1 continues supported and remains the default
create_encrypted; older readers fail closed on new envelope. New
create_encrypted_rotatable uses independent random 256-bit data key (DEK)
wrapped by a password/optional key-file derived key-encryption key (KEK).

This is **online credential/KEK rewrap while the live exclusive handle remains
open**. It is not full data-key rotation or re-encryption. Old data key and
file identity do not change, existing encrypted page/superblock frames after
4096-byte envelope remain byte-identical. Old password/key cannot open a
successfully rewrapped current file via normal engine. However anyone who
saved an old wrapper or extracted DEK can still decrypt unchanged data
frames; attacker can replay old copied envelope absent external anchor.
No secure erasure guarantee for historical copies, SSD remanence or
process memory. True data-key rotation still requires non-destructive
copy/rekey (new random data key/identity) today; live incremental data-key
migration not implemented. Do not confuse with full online DEK revocation.

#### Wire format and strict authentication

Physical envelope remains 4096 bytes; two 2048-byte credential slots.
All following encrypted header/page offsets unchanged. Each slot:
- 0..8 ASCII ATOMENC2, byte 8 mode (1 raw / 2 relational), byte 9 optional
  external key flag, byte 10 slot index, byte 11 reserved zero.
- 12..16 little endian u32 page size; 16..32 random file identity;
  32..40 little endian u64 credential generation; 40..56 random Argon2 salt.
- 56..80 independent random XChaCha nonce; 80..112 wrapped encrypted
  32-byte DEK, 112..128 detached authentication tag. KEK derives via existing
  Argon2id (64 MiB, time cost 3, parallelism 1, optional 32-byte key secret).
  Wrap AAD = exact bytes 0..80 (magic, mode, slot, identity, generation,
  page size, salt, nonce). No DEK plaintext on disk.
- 128..152 independent random DEK seal nonce, 152..2032 reserved zero,
  2032..2048 DEK-authenticated metadata seal tag; DEK XChaCha20-Poly1305
  authenticated empty message with AAD bytes 0..2032. Authenticates other
  credential slot metadata even if old password unwraps only one slot.
- Data page AEAD key = random DEK, same native per-frame AAD domain
  ATOMENC1 and random nonce rules; envelope wrapper uses distinct ATOMENC2
  AAD and independent nonces. No custom crypto. Raw DEK state uses
  Zeroizing buffer, existing audited RustCrypto primitives.

Normal open requires both slots structurally valid and matching file
identity/mode/page size, credential generations differ at most one;
derive supplied KEK(s), unwrap at least one DEK, then authenticate both
metadata seals with that DEK. Highest authenticated slot generation must
unwrap with supplied credentials; old credential can't make the engine
fall back to lower slot. When generations equal, both must unwrap with
current creds; same DEK required. No automatic fallback on malformed/
torn slot. CredentialStatus reports generation and redundant=true only
when both slots share latest generation.

#### Live rewrap ordering

Authenticated normal locked handle, healthy data headers required.
Prepare both new credential slots in memory before any write using fresh
independent salts/nonces; generation increments checked. Write inactive
slot then sync_all, then other slot then sync_all; acknowledge only after
both persisted. Current DEK, identity, page sizes, logical/physical data
generation not changed. SharedDb/SharedRelDb serializes rewrap with existing
writes and snapshots remain readable. No claim of simultaneous physical
I/O. Invalid password length rejected before mutation. Serious write/sync
failure poisons handle (drop/reopen). External rollback anchor exact
ciphertext digest necessarily changes; explicitly advance trusted
checkpoint after rewrap using same external-trust policy.

Actual abort after first slot sync with both still intact: new credential
opens highest gen, redundant=false; old credential rejected by normal open
even though older valid slot can independently unwrap old DEK. Complete
redundancy by explicitly rotating again from authorized current handle.
After second slot sync, new credential opens redundant=true even if
process aborted before acknowledgment. Torn/partial slot: strict normal
open refuses both, regardless of password. No automatic in-place repair or
rollback to old credential. Explicit slot inspection/recovery below.

#### Compatibility and explicit recovery

- Existing ATOMENC1 normal files read unchanged. Calling rotate_credentials
  on legacy or plaintext refuses; create distinct NEW v2 file via checked
  encrypted_raw_rotatable/encrypted_relational_rotatable copy-compaction.
  Fresh DEK/identity, all schema/index/rows compared, no plaintext staging.
  Old legacy file unchanged and still readable by old credentials, as intended.
- Backup of v2 reads authenticated logical snapshot using current DEK;
  existing restore creates default v1 with fresh credentials, not silent
  page-key reuse; choose explicit v2 checked copy afterward. Optional raw
  Unix commit-intent journal compatible with v2 encrypted page key, journal
  pending normal-open guard retained. Encrypted copies/restores refuse
  orphan pending destination journal rather than publish blocked output.
- rotation::inspect_slots independently authenticates candidates for
  given supplied credentials, outputs only authenticated slot/generation/
  mode/page size. No unauthenticated candidate accepted.
- Explicit rotation::recover_raw / recover_relational takes NEW output,
  chosen credential slot (0/1), credential generation and explicit
  authenticated data-header generation, source creds and fresh destination
  creds. Read-only exclusive source lock, selected slot KEK+DEK auth,
  selected data superblock authenticated, full semantic integrity,
  fresh rotatable encrypted output staged/reopened/byte-compared using
  existing checked compaction. Never edits source, clears slot, deletes
  files or overwrites destination. Always warns possible later data/
  credential intent loss. Not automatic revival of old password. An
  independently trusted latest external checkpoint remains necessary
  against adversarial replay and caller authorization of recovery.
  Pending journal may contain newer intended commit than selected data
  header; explicit slot salvage may lose it; no combined automatic recovery.

#### Rust / CLI

    let mut db = Db::create_encrypted_rotatable(path, 4096, password, key)?;
    let status = db.rotate_credentials(new_password, new_key)?;
    // status.generation incremented, status.redundant true; DEK unchanged.

Same methods RelDb and shared owner rotation. Existing encrypted open detects
v1/v2; raw/relational mode still strict. CLI with encrypted old credentials:
    atomdb --encrypted PASSWORD_FILE rotatable-create FILE.atomdb [PAGE_SIZE]
    atomdb --encrypted PASSWORD_FILE rel-rotatable-create FILE.atomdb [PAGE_SIZE]
    atomdb --encrypted PASSWORD_FILE credential-status FILE.atomdb
    atomdb --encrypted PASSWORD_FILE rotate-credentials FILE.atomdb NEW_PASSWORD_FILE [NEW_KEY_FILE]
    atomdb --encrypted PASSWORD_FILE rel-rotate-credentials FILE.atomdb NEW_PASSWORD_FILE [NEW_KEY_FILE]
    atomdb --encrypted PASSWORD_FILE rotatable-copy FILE.atomdb NEW.atomdb DEST_PASSWORD_FILE [DEST_KEY_FILE]
    atomdb --encrypted PASSWORD_FILE rel-rotatable-copy FILE.atomdb NEW.atomdb DEST_PASSWORD_FILE [DEST_KEY_FILE]
    atomdb --encrypted PASSWORD_FILE credential-inspect FILE.atomdb
    atomdb --encrypted PASSWORD_FILE credential-recover FILE.atomdb NEW.atomdb SLOT CREDENTIAL_GENERATION DATA_GENERATION DEST_PASSWORD_FILE [DEST_KEY_FILE]
    atomdb --encrypted PASSWORD_FILE rel-credential-recover FILE.atomdb NEW.atomdb SLOT CREDENTIAL_GENERATION DATA_GENERATION DEST_PASSWORD_FILE [DEST_KEY_FILE]

Password files contain exact bytes; do not use command-line inline passwords.
Explicit output path never overwritten. No automatic v1 migration or version
bump. Native C/Dart/JNI rotate-specific APIs not yet exposed; existing
native open can detect v2 via same updated engine. Linux runtime tested
process abort and simulated torn slot; physical power-loss guarantee,
Windows/Android/macOS/iOS exact checkpoint runtime still pending.
See TEST_REPORT_SECURITY.md.


---

<a id="doc-secure-relational-tls-server"></a>
## Secure Relational Tls Server

### Experimental encrypted relational remote access (ATOM DB 0.4.0)

The optional `server` Cargo feature now supports a separate relational TLS 1.3 protocol (`atomdb-rel-v1`); raw protocol behavior remains unchanged. It uses the existing independent Rust storage engine, not an external DB. Build using `cargo build --release --locked --features server`.

#### Provision and connect

Create an encrypted relational database with the existing local engine and define its tables first. Supply protected password files containing exact bytes (no newline stripping), optionally a database key file of exactly 32 bytes. Provision a new verifier store:

```sh
atomdb-server users-create-rel users reader readonly public_data reader.password writer writer public_data writer.password admin admin - admin.password
atomdb-server serve-rel data.atomdb db.password users server.pem server.key audit.log 127.0.0.1:7040
atomdb-server client-sql 127.0.0.1:7040 localhost ca.pem reader reader.password query.sql text-file:word.txt
```

Here query.sql contains a single `SELECT * FROM public_data WHERE word = ?`. A CA must actually validate the server certificate and hostname. Password files and private TLS key must have restrictive OS permissions. The CLI deliberately prints explicit result data to stdout; protect/redact captured output. It treats emitted rows as provisional until the statement completes successfully. No public deployment is recommended from this experimental checkpoint.

Roles: readonly=SELECT/EXPLAIN SELECT; writer=readonly plus single INSERT/UPDATE/DELETE; admin=allowed remote statements against all existing tables. Nonadministrator ACLs are explicit comma-separated existing canonical table names, resolved to persistent table IDs at startup. Legacy users with no ACL have no relational table access. Missing or unauthorized table is one generic denial; malformed, multiple statements, dynamic identifiers, remote DDL, transaction commands and joins are rejected. The ACL is applied to the parsed, typed bound AST, not substring matching. Authorization is checked against actual table ID before SQL execution. All tables remain managed by a trusted local operator; account and ACL changes require stopping and reprovisioning the server.

#### Wire contract

Every message retains the existing u32 big-endian length-prefixed TLS frame. A SQL request is command 16, with little-endian numeric fields, row limit u32, result byte limit u32, SQL byte length u32, parameter count u16, UTF-8 SQL bytes and typed values. Typed value tags are defined in src/remote_sql.rs. Supported values include null, signed/unsigned 64-bit integers, finite f64, Boolean, UTF-8 text and binary blobs. Maximum SQL 1 MiB, 1024 parameters, maximum wire value 16 MiB. Request length is also checked against configured frame limit.

Events use status 8 with event payload (kind, affected u64, count u16, typed fields). Column/row/affected events are provisional; final status zero confirms successful statement resolution. Status 9 indicates a server result budget stop; local client callback cancellation returns status 10 and closes the transport. No server commit event is emitted before resolution. Result row and byte budgets are checked independently on both sides; defaults are 1000 rows and 4 MiB; server hard maximum 10000 rows and 16 MiB. On mutation, exceeding a budget before commit rolls back. A disconnect after commit but before final acknowledgement may leave the outcome uncertain: do not blindly retry. The synchronous scanner may evaluate rows without sending events; cancellation and deadline are checked at output/IO boundaries, not arbitrary CPU instructions. One core row may require the existing bounded core allocation. No claim of general query cancellation or hard execution-memory quota.

All SQL execution across remote clients is serialized by the existing shared relational database lock. No connection pooling, parallel query worker, remote multi-statement transaction, distributed server, TLS runtime platform parity, live ACL administration or full SQL feature coverage is claimed. Existing bounded raw TLS authentication, rate limits, connection and audit controls also apply. Audit records contain generic operation/identity/status, not SQL or values.


---

<a id="doc-secure-tls-raw-server"></a>
## Secure Tls Raw Server

### ATOM DB secure raw TLS server (experimental 0.4.0)

Optional independent raw embedded engine server, not another database
wrapper. Feature "server" must be explicitly enabled; default embedded
crate does not compile/link TLS dependencies or server binary. No storage
format/product version change. This milestone is actual local network TLS
and role enforcement, not a full relational SQL server, distributed
database, production deployment, or high-scale benchmark.

#### Build and local usage

    cargo build --release --locked --features server --bin atomdb-server --bin atomdb

Pinned Rustls 0.23.49, rustls-pemfile 2.2.0, locked ring 0.17.14 and
rustls-webpki 0.103.17; compiled classical ring provider with TLS 1.3 only.
No post-quantum claim (ring provider explicitly classical). Existing
Argon2id crate handles application password verification; no homegrown
crypto. Certificate and private key supplied by authorized operator;
no production private key embedded. Unix TLS key must not be group/world
accessible. Client uses supplied trusted CA roots and verified hostname
or IP, no insecure certificate bypass. ALPN atomdb-raw-v1 required.

Create an encrypted raw DB using existing CLI (exact password-file bytes,
optionally ATOMENC2):
    atomdb --encrypted STORAGE_PW_FILE create STORE.atomdb
    atomdb-server users-create NEW_USERS_FILE admin admin ADMIN_PW_FILE reader readonly READER_PW_FILE writer writer WRITER_PW_FILE

Each user record is a username, one role and password file. Use unique
strong secrets at least 12 bytes (max 1024), separate DB storage password
and user passwords. Users file private 0600 on Unix, fixed Argon2id PHC
salted hashes only, no plaintext. Existing file never overwritten.
No live account management/reload or external identity provider yet.

Run actual server with certificate chain PEM + matching private key PEM
provided by operator:
    atomdb-server serve STORE.atomdb STORAGE_PW_FILE USERS_FILE TLS_CERT_PEM TLS_KEY_PEM NEW_AUDIT_FILE [LISTEN_ADDR] [--db-key-file KEY_FILE] [--allow-remote]

Default address 127.0.0.1:7040, non-loopback bind explicitly opt-in.
No public endpoint automatically enabled or deployed. Key file must be
exactly 32 bytes if used. Explicit LAN/public deployment requires operator
network/firewall/cert management and additional review; this is not
production-ready. Audit path must be NEW per process launch so no
arbitrary existing files (including DB or aliases) can be modified.
Archive previous audit segments separately; no automatic deletion.

Verified Rust remote client API atomdb::server::Client and real CLI:
    atomdb-server client-get ADDR HOSTNAME CA_FILE USER PASSWORD_FILE KEY
    atomdb-server client-put ADDR HOSTNAME CA_FILE USER PASSWORD_FILE KEY VALUE_FILE
    atomdb-server client-delete ADDR HOSTNAME CA_FILE USER PASSWORD_FILE KEY
    atomdb-server client-check ADDR HOSTNAME CA_FILE USER PASSWORD_FILE

GET prints exact bytes as hex, PUT uses a value file (no inline secret in
args), CHECK administrator only. CLI password file paths only; caller
wipes their own secret buffers when appropriate. Client does not retry
mutations automatically; if connection fails after possible commit,
inspect state before retrying.

#### Auth and role policy

- User store ATOMDB-AUTH1 text header then tab-separated username, role,
  PHC verifier. Up to 1024 users and 1MiB bounded file; username ASCII
  alphanumeric first, then alnum/_/./- up to 64 bytes.
- Exactly Argon2id v19, memory 65536 KiB, time 3, parallelism 1, 16-byte salt,
  32-byte digest. Reject malformed/unbounded PHC parameters, group/world
  accessible auth store (Unix) and wrong role/duplicate username. Unknown
  usernames run dummy verifier at same fixed KDF cost, generic auth failure.
- No database operation before application-layer auth over TLS.
- readonly: GET and QUIT; writer: GET, PUT, DELETE and QUIT; admin: all
  raw operations including CHECK. Unauthorized command denied without
  executing; no anonymous read or write. Database-level roles only, no
  relational tables/SQL/general RBAC engine.
- Per-IP initial auth attempts (including malformed initial commands) fixed
  60-second window, default five attempts. Successful attempts count too,
  to bound reconnect/KDF costs. Rate state bounded 4096 peers, expired
  state removed on next attempt, unknown peers rejected when table full.
  Socket auth/connection limits provide additional bound. Oversized frames
  rejected before allocating or KDF.
- Audit per auth and operation: timestamp, peer IP, validated username or
  "-", operation name, static status. No passwords, values, record IDs,
  SQL payload or TLS key material logged. Mutation "intent" synced before
  operation, outcome synced afterward; if post-commit audit fails, close
  without success reply (client outcome uncertain). New audit segments
  with default 16 MiB cap; if full/unavailable fail closed, require new
  segment by controlled restart. Unix private permissions, other platform
  ACL configuration not verified.

#### Framed wire protocol (inside authenticated TLS stream)

Each request and response has u32 big-endian body length, nonzero and
bounded; no plaintext TCP protocol. Request first u8 command:
- 1 AUTH: u8 username byte length (1..64), exact ASCII username bytes,
  followed by 1..1024 password bytes. First request only.
- 2 GET: u64 little-endian key.
- 3 PUT: u64 little-endian key then raw value bytes (may be empty).
- 4 DELETE: u64 key.
- 5 CHECK: no payload, admin only.
- 6 QUIT: no payload, closes connection after reply.
- Unknown/invalid shape rejected, auth required before DB commands.
Replies first u8 status: 0 OK, 1 NOT_FOUND, 2 INVALID, 3 AUTH_REQUIRED
(including bad credentials), 4 DENIED, 5 RATE_LIMITED, 6 BUSY, 7 SERVER_ERROR.
GET OK payload exact raw bytes, CHECK OK payload u64 row count, other
successful replies empty. Request key supports all 64 unsigned bits.

#### Bounded resource and security behavior

Default eight active connection threads (configurable 1..32), default
two concurrent Argon2 authentications (1..4, each 64 MiB KDF), no unbounded
accept queue or worker list beyond OS listener backlog; extra sockets
closed before TLS. Default value cap 1MiB, configurable max16MiB with
connections × value cap <=128MiB. Pre-auth frame cap 1090 bytes, post-auth
value cap +9; lengths validated before allocation. Raw GET checks encoded
value length before allocating overflow data. Core also has existing
bounded cache/page/value limits. TLS buffers limited to 64KiB. Absolute
network-phase deadline (default 5s, configurable 100ms..60s) across
handshake/frame read and write, not just per-syscall timeout; slow drip
cannot hold one frame forever. Session idle timeout/stop and disconnect
release connection slot; ongoing fixed KDF or DB operation may finish.
No asynchronous cancellation or CPU deadline for long admin integrity
check. No unbounded returned record collection.

SharedDb single exclusive encrypted backing, serialized durable writes,
logical concurrent callers/read snapshots, physical I/O mutex. Existing
storage commit and lock semantics preserved. No plaintext staging.
No connection pool, network transaction/session snapshot, streaming
range rows, SQL/parser remote statement surface, relational table ACL,
account CRUD, TLS certificate renewal service, public load/DDoS protection,
multi-node replication or distributed transactions in this slice.
No guarantee against native process compromise, untrusted filesystem/
operator, external credential theft or audit directory tampering.
Windows/Android/macOS/iOS server runtime not verified at this checkpoint.
See TEST_REPORT_SECURITY.md.


---

<a id="doc-security-upgrade-checklist"></a>
## Security Upgrade Checklist

### Production-ready engine upgrade — implementation checkpoints

**Current consolidated status:** [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md) supersedes historical checkpoint status statements; current product source is 0.4.1. Historical 0.4.0 checkpoint statements and test evidence retain their original scope.
**Historical baseline ledger, not the current implementation status.** Use SECURITY.md, CURRENT_FEATURE_MATRIX.md, and TEST_REPORT_ENGINE.md for current claims. Entries below were recorded during the earlier upgrade and have deliberately remained as evidence of prior gaps.

Base audited: ATOM DB 0.4.0 commit 0b5d7ba19c062f273fc6f640c54f52aa698abd5e.
The engine remains experimental; this is not a production-readiness declaration.
No existing database format change; raw v1 and relational v2 continue to use the same reader and writer.

| Requirement | Source/audited baseline | Current deliverable or exact next work |
|---|---|---|
| Independent page engine and storage | src/lib.rs COW slotted pages, 64-bit IDs, B+ tree, CRC; historical pages accumulate | Keep format v1/v2; free page reclamation requires crash-safe snapshot accounting; migration fixtures and fuzzing pending |
| Embedded offline/portable | Db/RelDb, exclusive cooperating writer lock | Offline preserved; cross-platform/hostile-lock validation pending |
| SQL parser/query engine | src/sql.rs independent basic CREATE/INSERT/SELECT/UPDATE/DELETE/COUNT/BEGIN/COMMIT/ROLLBACK, simple predicates | Prepared typed scalar binding integrated from separately verified patch; complete SQL semantics, optimizer/stats, joins/grouping/sort/spill, cancellation, index-aware plans pending |
| Types/constraints | src/relational.rs basic typed columns, NULL, primary ID, NOT NULL | FK/CHECK/defaults/decimal/date/UUID/JSON semantic validation pending |
| Persistent indexes | Per-table primary B+ tree with range traversal | Persistent numeric unique and nonunique posting B+ secondary indexes and collision-safe text hash equality, transactional DML and full checks; composite/ordered-text/generic hash/partial/covering/full-text pending |
| ACID | COW header publish and exclusive file lock; regression tests simulate process abort and invalid headers | WAL/MVCC/isolation/savepoints/deadlocks/parallel readers/writers/checkpoints/real fault injection pending |
| Resource limits | 8 MiB default logical cache/staging, max 64 MiB each, value max 16 MiB | Global RSS/queries and disk quotas, streaming large blobs, backpressure and server limits pending |
| Authentication of encrypted data | Original CRC32C only accidental damage detection | Authenticated offline snapshot archives plus opt-in live page/superblock AEAD; see SECURITY_DETAILS.md |
| Password/key file | None | Archive requires nonempty password; optional independent exact 32-byte external secret; random salt/nonce prefix; no plaintext secret CLI argv. Opt-in new encrypted format and offline non-destructive migration/rekey implemented; secure platform key stores and online rotation pending |
| Encryption and key rotation | None | Archive contents authenticated/encrypted. New random key derivation for each archive; live page/index/COW disk pages encrypted in protected mode; WAL/query temp encryption and online key rotation pending |
| Backup/restore | Raw record export/import only; offline compaction validates | Offline full committed-byte snapshots including relational data; verification; checked no-overwrite restore. Incremental/PITR/online/server backup/repair pending |
| Security threat model | No secure network, no crypto | Archive threat model in SECURITY.md, not independently audited. Raw live DB remains plaintext; CRC not adversarial security |
| Server/client-server | None | Rust bounded encrypted network protocol, TLS, authentication, RBAC, pooling, rate limiting, audit pending |
| Distributed | None | Partitioning/sharding/replication/consensus/failure recovery/distributed transactions pending |
| SDK/platform | Rust API and CLI; separate dictionary experiment, not general SDK | Stable C ABI, Dart FFI/JNI/native languages, documented memory ownership pending |
| Management studio | None | Flutter Studio multi-platform, virtualized data grid, schema/permissions/query/backup UI pending |
| Imports/exports | Raw binary record stream | Streaming CSV/JSON/JSONL/SQL/Parquet and migration tools pending |
| Scalability benchmarks | Synthetic 100M sorted test, 64-byte values, historical comparative results | No new throughput or billion-record claim. Mixed/cold workloads, 1B, distributed, memory and security overhead profiling pending |
| Testing/CI | Existing storage+relational regressions, Linux evidence; CI matrix source | New backup tamper/credential/restore tests; add fuzzing, concurrent/fault and long-running tests; cross-platform results after actual CI |
| Release | Unreleased 0.4.0 | Keep version; no production release or package claims until gates pass |

#### Continuation priority
1. Run storage/relational regression tests and new backup tests on Linux, Windows and macOS; publish only actual results.
2. Add independent archive malformed-input fuzzing and resource bounds for untrusted files. Review third-party dependency security advisories and commission an independent security review before production.
3. Design a separately versioned authenticated random-access page format: a password/keyfile-derived wrapping key, authenticated key envelope, per-page AEAD with page ID and format metadata, unique crash-safe nonce allocation, authenticated superblocks, rollback threat model and crash-consistent key rotation. Never use a sequential backup envelope as the live DB random access format. Define migration from v1/v2 with non-destructive verification and explicit no-downgrade semantics.
4. Implement encrypted WAL, authenticated checkpoints, encrypted temporary execution state and backups, MVCC/transaction concurrency; validate crash consistency and power-failure cases.
5. Implement server auth/TLS/RBAC/rate limiting and resource-aware execution; advanced indexing and SQL semantics; broader SDK and Studio only on verified core.

Next after opt-in live encryption: independent threat-model review, authenticated root/rollback anchoring design, WAL/MVCC/online rotation and in-place/online encrypted reclamation. Offline encrypted raw/relational copy-compaction and explicit surviving-superblock recovery implemented. Do not claim active adversarial replay prevention.

Optional externally trusted exact encrypted checkpoint now implemented, with full integrity and digest verification; no secure store, automatic advancement or anti-rollback guarantee if both file and token controlled by attacker. See SECURITY_DETAILS.md.

Authenticated encrypted write-ahead COW commit-intent journal implemented for raw Unix writer and explicit NEW-file recovery. Full general WAL, relational and cross-platform verified writer remain incomplete.

Seeded mutation/model property security regression added: 822k malformed/structured cases across native header/page, typed catalog/rows/index buckets, SQL parsing/execution, anchor and actual journal AEAD; 9,600 model operations over 1,200 transactions. Decoder guards wrong physical length, impossible zero-generation state, offset overflow. See TEST_REPORT_SECURITY.md. Coverage-guided fuzzing and independent review pending.

Credential/KEK live rewrap implemented for opt-in ATOMENC2; actual online data key replacement, historical wrapper revocation, secure storage erasure and combined external-anchor atomic advancement remain incomplete.

Server security vertical: real TLS1.3 raw network operations, verified client cert/hostname, salted Argon2id credential verification, database-level read-only/writer/admin, rate limiting, audit metadata, bounded resource/deadline behavior. Relational/table-level ACL, server SQL, live account CRUD and production deployment pending.

##### Relational TLS checkpoint

Optional default-off `server` feature: authenticated TLS 1.3 relational single-statement prepared access, parsed AST persistent table-ID ACL, separate ALPN from raw mode, bounded typed streaming, read-only/writer/admin enforcement and local cancellation. See [relational TLS protocol and limitations](SECURITY_DETAILS.md#doc-secure-relational-tls-server). This is not connection pooling, distributed SQL, full role/privilege administration, or arbitrary-query cancellation; see scope and actual test report.

## မြန်မာလို အနှစ်ချုပ်

လုံခြုံရေးပုံစံ၊ encryption format၊ key lifecycle၊ recovery၊ authenticated journal၊ backup နှင့် PQ certificate အသေးစိတ်များကို ဤစာမျက်နှာတွင် စုထားသည်။ Audited KDF/AEAD သုံး၍ page တစ်ခုချင်းကို အတည်ပြုကာကွယ်သည်။ Key ကို လုံခြုံစွာထိန်းပါ။ Data ပျက်စီးမှုတွေ့လျှင် fail-closed ဖြစ်စေပြီး user data ကို အလိုအလျောက် ဖျက်ခြင်း မပြုပါ။

## မြန်မာဘာသာဖြင့် လုံခြုံရေးနှင့် ပြန်လည်ရယူခြင်း အသေးစိတ်လမ်းညွှန်

### Account durable activation
Server account အချက်အလက်ကို ပြောင်းတိုင်း အတည်ပြုထားသော operator သာ epoch အသစ်နှင့် authenticated journal မှတ်တမ်းကို သုံး၍ activate လုပ်နိုင်သည်။ Account အသစ်ကို ခွင့်မပြုမီ ပြောင်းလဲမှုက disk ပေါ်တွင် durable ဖြစ်ရန်လိုသည်။ Restart လုပ်သည့်အခါ trusted minimum checkpoint နှင့် journal ကို ပြန်စစ်သည်။ အဟောင်း account state ကို ပြန်တင်ခြင်းအား ကာကွယ်ရန် checkpoint ကို state ဖိုင်နှင့် တစ်နေရာတည်း မထားသင့်ပါ။ Operator ကိုယ်တိုင် provision ရသည့် Unix strict-PQ scope ဖြစ်သည်။

### Account key lifecycle
Account တစ်ခုချင်းစီတွင် သီးသန့် private key ထားပြီး server က public key ကိုသာ သိရန် ရည်ရွယ်ထားသည်။ Credential enrollment၊ key rotation၊ lost-key recovery နှင့် revoke တို့ကို trusted operator commands ဖြင့် လုပ်နိုင်သည်။ Key အသစ်ကို owner device ပေါ်တွင် generate လုပ်ပြီး public key ကိုသာ ပို့ပါ။ Password plaintext ကို command line၊ code သို့မဟုတ် log ထဲ မထည့်ပါနှင့်။ Account recovery သည် duplicate/fake owner မဖြစ်စေရန် operator မှ ယုံကြည်ရသည့် recovery process ဖြင့် အတည်ပြုရသည်။ Private key ပျောက်ဆုံးခြင်းကို public key မှ ပြန်ထုတ်၍ မရပါ။

### Account live reload
Server ပိတ်ဖွင့်ရုံမဟုတ်ဘဲ AUTH3 live control မှ authenticated account activation/revocation ကို လုပ်နိုင်သည်။ လက်ရှိ session များအတွက် admission/write barrier ထား၍ revoke ပြီးသော credential နဲ့ write အသစ်မဝင်စေရန် ထိန်းသည်။ အဟောင်း active session တွေကို အလိုအလျောက် ဘာသာပြောင်းပေးမည် မဟုတ်ပါ။ Trusted local control ကို public HTTP endpoint အဖြစ် မထုတ်ပါနှင့်။

### Backup
အပြည့်အစုံ snapshot backup ကို XChaCha20-Poly1305 authenticated archive ဖြင့် ထုတ်နိုင်သည်။ Password အပြင် 32-byte external key file သုံးနိုင်သည်။ Restore မပြုမီ archive ၏ အပိုင်းအားလုံးကို authentication နှင့် digest စစ်သည်။ အတည်ပြုပြီးမှ destination ဖိုင်အသစ် ထုတ်သည်။ Existing destination ကို overwrite မလုပ်ပါ။ Backup file နှင့် password/key file ကို ခွဲထားသင့်သည်။ Backup ကို ပုံမှန် restore-test လုပ်ပါ။ Backup ရှိခြင်းတစ်ခုတည်းဖြင့် recovery အောင်သည်ဟု မဆိုနိုင်ပါ။

### Encrypted commit journal
COW engine တွင် data page အသစ်တွေကို commit မတိုင်မီတည်ဆောက်ပြီး authenticated commit-intent journal မှတ်တမ်းဖြင့် crash အကြားအခြေအနေကို ခွဲခြားနိုင်သည်။ Disk သို့ commit ရောက်မရောက်ကို အတည်ပြုပြီး explicit recovery လုပ်နိုင်သည်။ Writer တစ်ခု၏ publication ordering ကို စမ်းထားသော်လည်း arbitrary SQL logical WAL နှင့် full cross-platform power-loss guarantees မဟုတ်သေးပါ။ Recovery သည် မူရင်းဖိုင်ကို တိတ်တဆိတ်ပြင်ဖျက်ခြင်း မဟုတ်ဘဲ သီးခြား destination သို့ ထုတ်သည်။

### Encrypted compaction
UPDATE/DELETE ပြီး ကျန်နေသော COW history ကြောင့် ဖိုင်ကြီးလာလျှင် offline compaction သုံးနိုင်သည်။ Existing encrypted database မှ လက်ရှိ row/schema/index ကို streaming ဖြင့် ဖိုင်အသစ်ထဲ ထည့်ပြီး ပြန်ဖွင့်စစ်သည်။ Credential ပြောင်းနိုင်သည်။ Source ကို မဖျက်ပါ။ Output hash/row checks အောင်မှ ကိုယ်တိုင် backup/cutover policy အတိုင်း ပြောင်းပါ။ Online vacuum နှင့် concurrent compaction မတူပါ။

### Encrypted recovery
Header တစ်ခု ပျက်စီးလျှင် မသေချာသော header ကို အလိုအလျောက် လက်ခံမထားပါ။ Authenticated surviving generation ကို inspect လုပ်၊ ရွေးချယ်ပြီး output အသစ်ထုတ်နိုင်သည်။ မှတ်တမ်းများ ပြတ်နေလျှင် explicit error ဖြစ်ရမည်။ ပေးထားသော password မှားခြင်းကြောင့် source database ကို ဖျက်သည့် စနစ် မပါ။ Repair အတွက်လည်း မူရင်းဖိုင်ကို အရင် backup ထုတ်ပါ။

### Live encryption (ATOMENC1)
ATOM DB native file သည် 4–64 KiB page အလိုက် encryption နှင့် authentication လုပ်သဖြင့် data ကြီးတစ်ခုလုံးကို decrypt လုပ်ပြီး memory ထဲမထားရပါ။ Password မှ Argon2id ဖြင့် key derivation လုပ်ပြီး optional 32-byte key file ထည့်နိုင်သည်။ Page/frame တစ်ခုချင်းစီကို random nonce နှင့် AAD ဖြင့် file identity၊ mode၊ page address တွင် ချိတ်ထားသည်။ Wrong password၊ tamper သို့မဟုတ် malformed file တွင် fail-closed error ပြန်သည်။ Chunk Locker .atom archive နှင့် တူညီသော ဖိုင်အမျိုးအစား မဟုတ်ပါ။ AEAD သည် authentication ပြုလုပ်သော်လည်း external anchor မပါလျှင် ယခင်က အမှန်တကယ် valid snapshot ကို rollback လုပ်ထားခြင်းအား သီးသန့်အမြဲမသိနိုင်ပါ။

### Managed DEK rotation
Credential rewrap နှင့် actual data-encryption key rotation သည် မတူပါ။ DEK rotation မှာ data page များကို key အသစ်ဖြင့် ပြန်encrypt လုပ်ထားသည့် verified file အသစ်အဖြစ် cutover ပြုလုပ်သည်။ Manager key နှင့် trusted minimum checkpoint ကို သီးသန့်ထိန်းသိမ်းပါ။ Managed Unix relational server သည် writer ကို quiesce လုပ်ပြီး အတည်ပြုချက်ရမှ ပြောင်းသည်။ Crash ဖြစ်လျှင် pending rotation intent ကို စစ်၍ အမှန်တကယ် state ကို ပြန်လည်ရွေးနိုင်သည်။ အတွင်း RAM/SSD hardware secure erasure သို့မဟုတ် nonblocking လုံးဝအပြည့်အစုံဟု မဆိုနိုင်ပါ။

### Owner key AUTH3
Database identity ကို 16-byte pin အဖြစ် trusted လမ်းကြောင်းမှ client သို့ အရင်ပေးပါ။ Password နှင့် ML-DSA-65 account private key ပိုင်ဆိုင်ကြောင်း single-use challenge ကို TLS session ဖြင့် ချိတ်ဆက်ထားသော proof နဲ့ အတည်ပြုပေးသည်။ Password တစ်ခုတည်း သို့မဟုတ် public key ရှိရုံဖြင့် restricted server role မရပါ။ Root/owner private key ကို client app ထဲ hardcode မလုပ်ပါနှင့်။ User data သည် ATOM developer ပိုင် VPS မှ ဖြတ်ရန်မလို၊ သက်ဆိုင်ရာပိုင်ရှင်၏ ကိုယ်ပိုင် server ကိုသာ တိုက်ရိုက်ချိတ်နိုင်သည်။

### Post-quantum security
Strict profile သည် X25519MLKEM768 hybrid key exchange နှင့် TLS 1.3၊ ML-DSA-65 identity အပါအဝင် ပြင်ပမှစစ်ဆေးပြီးသော cryptographic primitives ကို အသုံးပြုသည်။ PQ profile ကို သေချာ pin သတ်မှတ်ထားသော client သည် unsupported classical fallback ကို ခွင့်မပြုသင့်ပါ။ Post-quantum ဟုရေးရုံဖြင့် attack အားလုံးကို ကာကွယ်နိုင်ခြင်း မဟုတ်ပါ။ Key ပေါက်ကြားခြင်း၊ endpoint malware၊ implementation bug၊ account misuse၊ denial-of-service တို့ကိုလည်း ကာကွယ်ရသည်။

### PQ certificate policy
Strict-PQ server certificate chain နှင့် CertificateVerify algorithm နှစ်ခုစလုံးကို policy အရ စစ်ဆေးသည်။ Trust root၊ hostname နှင့် independent leaf/identity pin ကို မှန်ကန်စွာ provision လုပ်ပါ။ မကိုက်ညီသော certificate၊ classical-only policy၊ pin ချော်ခြင်းကို downgrade မလုပ်ဘဲ connection ပိတ်သင့်သည်။ Certificate renewal/revocation automation နှင့် external production CA deployment လုံးဝမပြီးသေးပါ။

### Relational journal
Relational table၊ catalog၊ index updates တို့သည် တစ်ခုတည်းသော native COW generation အဖြစ် commit ဖြစ်သည်။ Authenticated intent journal သည် row တင်မက schema/index အတူ crash ordering အတွက် အသုံးဝင်သည်။ Remote journaled server နှင့် explicit atomic batch ကို စမ်းထားသည်။ Logical SQL WAL replay အပြည့်အစုံ၊ general concurrent isolation၊ platform တူညီမှု စသည် မပြီးသေးပါ။

### Rollback anchor
Page encryption က အဟောင်း valid ဖိုင်ကို ပြန်ပေးထားခြင်းအား တစ်ခုတည်းနဲ့ မကာကွယ်နိုင်သောကြောင့် အပြင်ဘက်တွင် DB identity နှင့် minimum generation ကို ချိတ်ဆက်ထားသော authenticated pin သိမ်းထားနိုင်သည်။ App ကိုယ်တိုင် anchor ကို state အဟောင်းမှ regenerate မလုပ်ပါနှင့်။ တိုက်ခိုက်သူသည် database နှင့် anchor အတူ rollback လုပ်နိုင်ပါက ကာကွယ်မှု မပြည့်စုံပါ။ Independent trusted custody လိုသည်။

### Rotatable credentials
Password/optional key file ပြောင်းခြင်းမှာ data page များ၏ DEK ကို မပြောင်းဘဲ encrypted wrapper ကို ပြောင်းခြင်း ဖြစ်နိုင်သည်။ Credential အဟောင်းမသုံးနိုင်တော့အောင် verification နှင့် cutover ပြုလုပ်ရသည်။ Data key ပေါက်ကြားခဲ့ပါက wrapper ပြောင်းရုံ မလုံလောက်၊ actual DEK rotation လိုပါသည်။ Existing ATOMENC1 ကို migrate/adopt လုပ်မည့်အခါ backup နဲ့ exact verification အရင်လုပ်ပါ။

### Secure relational TLS server
Developer ကိုယ်တိုင် run လုပ်သော server မှ relational SQL ကို TLS မှတစ်ဆင့် execute ခွင့်ပေးသည်။ Account role (reader/writer/admin)၊ table ID ACL၊ FK dependency permission၊ type validation၊ bounded frames၊ rate limiting စစ်ထားသည်။ Reader က write မလုပ်နိုင်ရ။ Prepared parameter အသုံးပြုပါ။ Network server ၏ credentials၊ authorization file နှင့် private keys ကို public static directory ထဲ မထည့်ပါနှင့်။ Server management၊ pooling၊ arbitrary SQL၊ remote ACL administration အပြည့်အစုံ မဖြစ်သေးပါ။

### Secure raw TLS server
Raw key/value ကို dedicated TLS protocol ဖြင့် ဖတ်ရေးနိုင်သည်။ Raw နှင့် relational ALPN ခွဲထားသဖြင့် mode မတော်တဆရောသုံးခြင်း တားသည်။ Size/connection limit နှင့် TLS trust စစ်သည်။ Public access ရရန် firewall မှ လိုသလောက်သာ ဖွင့်ပါ၊ test credential မသုံးပါနှင့်။ Remote server အပေါ် data owner ကိုယ်တိုင်ထိန်းချုပ်နိုင်ပြီး ATOM owner relay မလိုပါ။

### Release security checklist
Release လုပ်မီ သက်ဆိုင်ရာ platform မှ actual build/run tests၊ hostile file/fuzz၊ crash recovery၊ backup restore၊ credential rotation/revocation၊ network wrong-pin/auth tests၊ data loss regressions၊ dependency vulnerability နှင့် independent security review စစ်ရန်လိုသည်။ Test အောင်ခဲ့သည့် feature နယ်ပယ်နှင့် မစမ်းရသေးသည့် နယ်ပယ် ခွဲ၍ မှတ်တမ်းတင်ပါ။ ဤအဆင့်သည် independent audit သို့မဟုတ် အကြွင်းမဲ့လုံခြုံရေးအာမခံချက် မဟုတ်ပါ။

### Optional raw compression security
Mode 6 uses independent bounded record compression (maximum decoded inline payload 512 bytes); malformed or unsupported encodings fail, never return guessed records. Encrypted pages retain the authenticated storage envelope, checked mode and identity. Compression is opt-in: ciphertext length and page allocation can disclose information about how compressible data is, so do not combine attacker-controlled input and secrets when observing file growth is a threat. Compression is not encryption, authentication or a security upgrade by itself. Existing plaintext and encrypted modes remain unchanged.

မြန်မာ။ Compression သည် encryption မဟုတ်ပါ။ Record ချုံ့ပြီးသောအရွယ်အစားနှင့် file ကြီးလာပုံမှ အချက်အလက်အနည်းငယ် ခန့်မှန်းနိုင်သည်။ ထိုအန္တရာယ်ရှိလျှင် မချုံ့ထားသော encrypted mode ကိုရွေးပါ။ Encrypted mode 6 မှာလည်း authenticated page စနစ်၊ password/key နှင့် corrupted data စစ်ဆေးမှု ဆက်လက်ရှိသည်။

### Opt-in packed raw live reuse security scope
The pool is derived from both valid superblocks under an exclusive handle. Both generations' reachable tree pages and overflow chains are authenticated/checked and never selected; the native parent-ID greater-than-child constraint is enforced by selecting a free ID greater than all references. Retired index/leaf pages become eligible only after the following durable alternate-header publication. A pool refresh excludes the quarantine, and transaction allocations are removed before write. Private reused IDs cannot enter the committed point cache; transactions bypass it and writes clear cached descriptors. Encryption uses the existing fresh random 192-bit nonce for every full frame rewrite, including reused IDs. A damaged reachable page or header disagreement prevents allocation and poisons the current handle; an insufficient bitmap budget skips scanning and falls back to append-only. No reuse for relational/managed/journal/PITR/distributed or shared snapshot modes. This is not secure deletion and does not extend historical recovery beyond the documented two-superblock scope.

မြန်မာ။ Live reuse တွင် durable header နှစ်ခုမှ အသုံးပြုဆဲ page များကို မည်သည့်အခါမျှ ပြန်မရေးပါ။ မသုံးတော့သော page များကို နောက်ထပ် commit အတည်ပြုပြီးမှ ပြန်သုံး၍ encryption nonce အသစ်ကို စနစ်တကျအသုံးပြုသည်။ Corruption တွေ့လျှင် reuse မလုပ်ပါ။ ဤစနစ်သည် SQL/PITR/shared/distributed အတွက် မဖွင့်ထားသေးပါ။
