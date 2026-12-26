# AUTH3 live account activation and revocation barrier (development)

Live account-key rotation/recovery/enrollment/revocation is now available as an **explicit trusted local operator action**, using the existing independent ATOM DB native raw and relational server. Unix operators can additionally opt into the [authenticated durable activation journal](ACCOUNT_DURABLE_ACTIVATION.md) to persist exact epochs and retired-key history across verified restart. It is not an Internet-facing administrative command or automatic file watcher. See [ACCOUNT_KEY_LIFECYCLE.md](ACCOUNT_KEY_LIFECYCLE.md) for staging a replacement AUTH3 store with new-key ownership proof.

## Local operator CLI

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

## Rust integration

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

## Security and transaction ordering

- Only an AUTH3 store with the original database identity pin, at least one administrator, distinct enrolled keys, and valid mode/table ACL may activate. The expected canonical SHA-256 configuration fingerprint is checked under the publication lock (compare-and-swap); a stale or unchanged candidate fails. Candidate loading is bounded and uses the same protected regular-file/permission checks as startup.
- Each TLS connection authenticates against one immutable AUTH3 configuration snapshot and records its epoch. The final password/key proof acknowledgement is gated by that epoch, so a valid proof signed before an intervening reload cannot authenticate afterward.
- Each admitted raw or relational SQL command holds a shared authorization guard from validation through database operation, commit (or rollback), audit and final response. No guard is held while waiting on a new client frame. Activation sets a pending barrier, rejects new admissions, waits for previously admitted guards to drain, resolves any relational ACL against actual table IDs, validates and audits the activation, then publishes the replacement and incremented epoch together. A raw mutation or atomic SQL batch admitted **before** activation may be durably committed; no old-epoch request is admitted **after** activation is acknowledged. Bytes emitted before publication may arrive at clients later.
- The default drain timeout is 60 seconds; the Rust API `reload_from_file_with_timeout(..., Duration)` permits 1 ms–1 hour. If admitted guards cannot drain by that deadline there is no activation/epoch advance and the API returns an error; the already admitted operations may subsequently finish. Candidate file/KDF processing, relational metadata resolution and storage/audit IO are separate from the drain timer. Local application locks and unhealthy storage can delay those phases; this is not a hard real-time total timeout.
- All old sessions are conservatively invalidated, including unchanged users. Their next command gets authentication-required/closed (or an already idle connection expires at the configured network deadline). Clients must reconnect and reauthenticate. In-progress pre-authentication challenges can only finish against the exact current epoch. No per-user hot-swap or session-resume bypass.
- In-process history rejects previously activated fingerprints, reassigned public keys owned by a different current account and any previously retired public key, even if it is included in an otherwise different replacement file. Histories are bounded at 65,536 distinct prior configurations and 65,536 retired key fingerprints; exhaustion fails closed.
- Audit intent is required before publication; audit-write failure returns an error and leaves the active state unchanged. The audit records epoch and fingerprint only, not key/password material. If a process dies during activation or its stdout notification is lost, the operator must verify authoritative startup state before starting another listener.

## Remaining production limitations

Without the optional durable journal, the epoch/history resets on restart and starting a new process intentionally with a historical AUTH3 store would revive its old credentials. The Unix/server-pq [durable activation journal](ACCOUNT_DURABLE_ACTIVATION.md) now persists authenticated monotonic epochs and retired-key history and accepts an exact externally trusted ancestor checkpoint. No external trusted-anchor service or automatic deployment-manifest update is included; protect and advance the independent checkpoint and startup policy. No network administration, live role-management UI, hardware-backed key store, Windows ACL review, denial-of-service certification, or independent production security certification. Candidate role/credential changes remain trusted local-operator actions; the staged-file ownership proof mechanism is described separately and does not by itself authorize activation. There is no silent fallback to a classical/password-only store.

## Source

- `src/account_reload.rs`: trusted capability, strict validation, CAS, bounded drain, state/key history, activation audit.
- `src/server.rs`: AUTH3 immutable generations, authentication and per-command admission guard, old session rejection, shutdown barrier.
- `src/account_lifecycle.rs`: canonical configuration fingerprint reused by key enrollment proofs and activation.
- `src/bin/atomdb-server.rs`: `users-config-fingerprint` and explicit local stdin controller.
- `tests/account_reload.rs`: real raw, relational and CLI loopback TLS tests.
