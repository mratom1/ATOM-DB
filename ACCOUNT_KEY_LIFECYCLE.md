# ATOM DB AUTH3 account-key lifecycle (development, offline operator)

Build with `cargo build --release --locked --features server-pq`. These are actual local administrator provisioning tools for database-pinned AUTH3 stores. They do not replace the native engine or encrypted database file; the 128-bit database identity pin is preserved, and the account's permissions and table names are preserved across key rotation/recovery. A classical AUTH1/AUTH2 file cannot use these operations.

## Commands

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

### Rotation (owner's private file stays on the owner device)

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

### Recovery (lost key or compromised password)

A trusted local operator may recover the account without the lost old password or private key: create a *new* key and proof with operation `recover`, and specify a new protected password file:

```sh
atomdb-server users-key-request users.current recover owner owner-fresh.public recover.request
# On new key owner's device:
atomdb-server key-sign-request owner-fresh.der recover.request recover.proof
# Operator, using the new password file:
atomdb-server users-recover-key users.current users.recovered owner owner-fresh-password owner-fresh.public recover.request recover.proof
```

Recovery replaces both credentials and refuses the same password or an already enrolled key. The new password must be 12–1024 bytes; Argon2id with a freshly randomized salt is used. The original password is never stored plaintext. Distribute the new password through an independently secured channel and keep password files protected. This is **operator-mediated recovery**, not passwordless end-user self-service; loss of all trusted operator access cannot be recovered automatically.

### Add/revoke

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

## Activation, revocation and rollback

These commands stage a **new** AUTH3 store atomically without clobbering any path. Existing verifier files remain unchanged. Use the explicit trusted local [live activation and revocation barrier](ACCOUNT_LIVE_RELOAD.md) or schedule downtime and completely stop/drain the old server before starting with the exact staged file and `--require-owner-keys`. Staging alone does not affect the running instance. Live activation blocks new commands, drains admitted work, validates the new strict configuration and increments the epoch, invalidating every old session. Test a successful new login and verify old credentials fail. Keep the previous file under restricted operator control for investigation, not as fallback; update the independently trusted restart configuration to the newly activated file. The live barrier rejects previously activated state and retired keys within a process. With the optional [durable AUTH3 activation journal](ACCOUNT_DURABLE_ACTIVATION.md), restarts also require the exact authenticated activation head and retain retired-key history; an externally trusted exact checkpoint detects older or divergent chains. No external checkpoint service is supplied. Deliberately restarting in ephemeral mode remains outside the journal policy.

The request is bounded (`ATOMKEY1`): operation, DB identity, digest of canonical source AUTH3 configuration, SHA-256 of the replacement public key, bounded account name and fresh random 32-byte nonce. ML-DSA-65 signs a separate domain. Verification checks the exact current configuration, account, action, public key and signature before mutation. A request becomes stale after any account credential/role/ACL changes. The signature is proof of new-key possession only—not a login signature, a bearer credential, or authority to update the store. Requests/proofs do not contain private keys or password strings; use an authenticated channel for them and independently verify the current source configuration. The trusted local operator controls role assignment and recovery approval. Initial `users-create-key` provisioning remains compatible and separately trusted.

## Implementation and limits

- `src/account_lifecycle.rs`: canonical state fingerprint, challenge generation, strict mode validation, new-key proof and all lifecycle transitions.
- `src/pq_identity.rs`: domain-separated request signing and verification.
- `src/bin/atomdb-server.rs`: bounded-file CLI with non-clobber output; no private key sent to server.
- `src/server.rs`: existing Argon2id/TLS/AUTH3/role/relational ACL server, explicit shutdown drains workers before return.
- `tests/account_lifecycle.rs`: staged files, TLS restart, rejected old credentials and active-session shutdown, ACL tests and proof rejection.

Remaining: authenticated remote administrator APIs, independently anchored monotonic configuration versions, proactive immediate transport disconnection (old sessions are now denied at their next request via live activation), remote self-service recovery and signed approval policy, production HSM/OS secure keystore integration, external monotonic anchor service, Windows ACL checks, independent audit and production certification. Account key changes are not data encryption DEK rotation, which is a separate mechanism.
