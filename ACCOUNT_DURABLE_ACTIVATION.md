# Authenticated durable AUTH3 activation journal (development, Unix/server-pq)

Optional durable account control builds on the real [live activation barrier](ACCOUNT_LIVE_RELOAD.md). It preserves the independent database engine and existing AUTH3 verifier-file format. Legacy setup is unchanged unless the trusted operator explicitly enables the journal. Within that setup, a successful activation does not silently return to an earlier verifier store on restart; previously retired login keys remain rejected.

## Rust API and deployment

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

## Record and checkpoint format

The private directory contains one zero-length exclusively locked `ACCOUNT.LOCK` and append-only epoch records named `epoch-00000000000000000001.auth3`, etc. Each independently authenticated bounded binary record contains:

- magic `ATACJR01`, random 128-bit journal identity, pinned 128-bit native database identity;
- big-endian 64-bit epoch and canonical SHA-256 AUTH3 configuration fingerprint;
- predecessor HMAC-SHA256 tag (zero for initial epoch);
- a length-bounded, sorted delta of SHA-256 fingerprints of newly retired account login public keys;
- full HMAC-SHA256 tag over the preceding bytes, under the independent management key.

The record size is bounded by the maximum account count. At most 65,537 committed records (initial + 65,536 changes) and 65,536 distinct retired key fingerprints are permitted. Each scan requires contiguous epochs, matching identities/tag chain, no prior configuration replay, no retired-key duplicates and valid record authentication. Current account keys are checked against durable retired-key history on attachment. Unexpected/malformed files, gaps, truncation, bad MAC, unknown history, old/reassigned keys and incorrect external checkpoints are errors, not fallback signals. Unpublished private staging orphans with reserved prefix `.atom-auth-stage-` are ignored (bounded at 1,024), never authoritative. They are retained for operator diagnosis; no destructive cleanup occurs.

An `AccountActivationCheckpoint` contains journal identity, DB identity, epoch, configuration fingerprint and exact record authentication tag; fixed 112-byte representation via `to_bytes()` / `from_bytes(&bytes)`. Parsing is not authentication. Passing a checkpoint from independently retained storage to open/inspect requires the exact record at that epoch to occur in the authenticated chain. A verified descendant is accepted; a truncated suffix that no longer contains the checkpoint, or a different fork at the same epoch, is rejected. A separately created journal (even with the same DB/initial store/key) has a different random journal identity. The checkpoint is therefore stronger than checking just a non-decreasing epoch number.

## Crash and live admission ordering

The live barrier blocks new commands and waits for old raw/SQL commands to drain before any activation is attempted. It verifies the candidate and audits the impending activation. For durable mode:

1. Encode a new authenticated record referencing the exact currently active record and retirement delta.
2. Create a private temporary record in the same directory, write bounded bytes and sync the file.
3. Publish the unique next-epoch filename with no-clobber atomic persistence and sync the directory. Previously committed files are untouched.
4. **Only after successful durable directory sync**, publish the new in-memory AUTH3 configuration and epoch while the same exclusive admission barrier is held.
5. Acknowledge success. New sessions authenticate under only the new configuration; old epoch commands and old proof challenges are denied. The operator records the returned exact checkpoint independently.

Validation errors, drain timeouts, or definite failures before publication leave current authority unchanged. Any error attempting final no-clobber publication or its directory sync is treated as uncertain: poison all account admission, return `Error::Poisoned`, reject old and new sessions and subsequent reloads, and require explicit stop/reopen against the authenticated on-disk head. No automatic retry or fallback. Crash before publication leaves only the old committed epoch authoritative; a crash after publication can leave a valid new epoch, and a missing/corrupt authoritative record fails closed. A process crash is not a physical power-loss or filesystem reliability certification.

## Remaining trust

No external trusted-anchor service or general adversarial rollback immunity is claimed. Retain and update the checkpoint through an independent monotonic policy after each successful activation. A local attacker able to replay the complete journal and verifier files can remove a valid suffix if the externally retained checkpoint has not advanced beyond it. Without an independent checkpoint, an earlier intact chain remains cryptographically valid. Possessing the management key or trusted operator capability is a privileged trust boundary. A copied checkpoint on the same attacker-controlled filesystem is not independent. The operator must require journal attachment across service restarts; deliberately launching the backward-compatible ephemeral API bypasses that deployment policy. Existing AUTH3 key ownership proof is distinct from this activation MAC and native database encryption.

Unix directory durability and file locking are required. This implementation is not certified for Windows, arbitrary network filesystems, hardware power faults, hostile local root/operator access, HSM integration, external monotonic counter services or audited production deployment.

Source: `src/account_activation.rs` (record, checkpoint, bounded parser, non-clobber publication and locks); `src/account_reload.rs` (durable-before-memory epoch, fail-closed poisoning, history attach); `src/server.rs` (admission and startup enforcement). Verification: `tests/account_activation.rs` (actual TLS restart and rollback/fork/corruption tests); `server::account_activation::tests::activation_publication_crash_and_uncertainty` (actual child process crash/failure injection).

## Explicit trusted operator CLI (Unix server-pq)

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
On successful activation, persist the fresh checkpoint in independently trusted monotonic storage and update the externally protected deployment reference to the new verifier file. Startup refuses a stale store, even if that store has valid older keys; no network administration is exposed. An unknown or uncertain publication error never implies the old configuration is safe to resume. Stop/reopen after inspecting the authenticated head and matching staged verifier file. Managed fresh-DEK and durable AUTH3 control can share one trusted stdin stream under the strict PQ managed server; see MANAGED_DEK_ROTATION.md.
