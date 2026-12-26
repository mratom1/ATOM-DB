# AUTH3 live/durable account activation verification (development)

Environment: isolated Linux x86_64 cloud workspace, Rust 1.90, OpenSSL 3.5.10, actual native ATOM DB release `server-pq` builds. All tests used synthetic encrypted databases, loopback TLS and temporary account/key/certificate fixtures. They did not use external services, production data, paid infrastructure or real hardware power cuts.

## Executed focused tests

| Command | Executed result |
|---|---|
| `cargo check --offline --locked --features server-pq` | Exit 0 for durable activation source |
| `cargo test --offline --locked --release --features server-pq --test account_reload -- --test-threads=1` | **3 passed, 0 failed, 0 ignored; 30.85s** after bounded-drain and shutdown hardening |
| `cargo test --offline --locked --release --features server-pq --test account_activation -- --test-threads=1` | **1 passed, 0 failed, 0 ignored; 8.31s** |
| `cargo test --offline --locked --release --features server-pq --lib server::account_activation::tests::activation_publication_crash_and_uncertainty -- --test-threads=1 --nocapture` | **1 passed, 0 failed, 0 ignored, 66 filtered; 26.53s**. Test explicitly invokes the otherwise ignored crash-child fixture, for four independent cases below. |

### Live activation

- Raw loopback TLS: an admitted writer is deliberately blocked on the actual native DB lock. A 100 ms drain attempt fails without activation and leaves epoch 1. A subsequent activation cannot acknowledge while that admitted write is blocked. An already-authenticated idle session is denied during pending activation. The admitted command commits; after activation acknowledges, the old writer's later mutation is denied, and a mathematically valid ML-DSA key proof captured from the old TLS challenge cannot authenticate. Exact database values confirm only the pre-activation write occurred. Stale expected fingerprints, old configuration replay, retired keys, wrong native DB identity and legacy downgrade fail. Audit records one successful transition.
- Relational loopback TLS: an admitted actual atomic SQL batch waits on the native transaction lock. Activation waits, the batch resolves, then old writer/admin sessions are rejected. The new read-only user can query only its authorized real table; hidden table and batch mutations remain denied. Replacement with a nonexistent table ACL fails without advancing epoch.
- Actual CLI process using `--account-reload-stdin`: wrong expected fingerprint returns ERROR and existing session remains usable; valid operator request returns OK epoch 2 without restarting or replacing the listener. Old writer denied, new authorized owner reads prior data, old later key absent.

### Durable restart and externally anchored rollback

- Actual native DB and TLS server with an authenticated activation directory. Successful live revocation persists epoch 2, exact head and retired-key delta before acknowledgement. Current process rejects prior writer use. Inspection fails while another owner holds exclusive journal lock.
- After shutdown, restart with the old verifier store fails attachment; ignoring that error leaves the bound listener poisoned, and serve fails. Restart with the exact new verifier succeeds using the independently retained epoch-1 checkpoint as verified ancestor, maintains epoch 2, refuses old credentials and previously retired key reenrollment even under a different account name, and reads the exact pre-revocation value.
- Copy of intact earlier journal can authenticate without an external anchor (the explicit rollback threat). The same older copy is rejected against the retained epoch-2 checkpoint. A divergent journal fork at the **same epoch** is rejected (exact MAC tag comparison, not numeric counter alone).
- Wrong management key, existing destination, modified authenticated bytes, truncated record and a missing earlier record all rejected. Initial verifier bytes remain unchanged.

### Child process crash and publication-fault cases

The focused unit test spawns its own harness process with production-disabled `cfg(test)` hooks. Each child launches the actual native raw server, authenticates a real ML-DSA-65 writer over TLS, commits a pre-activation value, then invokes the same durable reload function. Parent verifies database records and activation history after each child exits.

| Injected boundary | Observed result |
|---|---|
| Process exits 91 after staged record file sync, before no-clobber publish | Reopen selects epoch 1, ignores unpublished stage; new store rejected, old exact store matches. |
| Process exits 92 after publishing new epoch, before directory sync | Visible authenticated epoch 2 verified and directory synced before accepting; old store rejected, new exact store matches, retired history present. |
| Injected definite prepublication failure | No activation, epoch 1 remains, old writer's subsequent write still commits. The new store does not match the authoritative head. |
| Injected uncertain postpublication/directory-sync failure | API returns poisoned state, status/checkpoint queries fail, previous session denied later write, fresh old-credential login rejected. On explicit reopen, visible verified epoch 2 is authoritative; prior verifier rejected. |

These fault tests demonstrate actual process-exit and injected IO-publication control flow, not real power failure or arbitrary filesystem durability certification.

See [ACCOUNT_DURABLE_ACTIVATION.md](ACCOUNT_DURABLE_ACTIVATION.md) for source paths, record format and checkpoint API, trust boundaries, Unix filesystem requirements, and independent monotonic anchor limits. External anchor advancement and deployment configuration remain operator-managed. No production certification, HSM/OS key store validation, or Windows activation durability is claimed.
