# Database-pinned post-quantum account authentication (development)

Build with `cargo build --release --locked --features server-pq`. A strict ATOMDB-AUTH3 verifier file binds permissions to the encrypted database's 128-bit native identity. Each account has a distinct enrolled ML-DSA-65 public key and an Argon2id password verifier; the private key stays on the owner's or reader's device. The operator's trusted enrollment broadcasts neither private keys nor passwords. Every account in an AUTH3 file is key-bound; mixed or duplicate public keys are rejected. A legacy store cannot be used with `--require-owner-keys`, or with an AUTH3-only server configuration. Classical build rejects AUTH3. The actual datastore identity must match before binding the listener.

Protocol: authenticated TLS 1.3 with X25519MLKEM768 + AES-256-GCM is mandatory. Password alone is only step one. Server sends a fresh OS-random 256-bit nonce plus database identity, and waits for exactly one bounded ML-DSA-65 proof under the existing absolute network deadline. The signed message uses a separate login domain, database identity, nonce, TLS exported keying material (label and negotiated protocol), and account name. The client must pin the expected database identity independently before signing. The proof is useless on a different challenge, database, account or TLS connection. A malformed/wrong/missing proof closes the session, and no SQL/raw operations can execute first. Password-only client gets KEY_PROOF_REQUIRED, not OK; wrong-password and invalid-proofs do not grant access. Existing server RBAC and relational table-ID ACLs apply after successful proof. Read-only principal cannot mutate; scoped relational principals cannot access an unrelated table. Audit records outcome but no password/private key/signature.

## Local provisioning example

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

## Security limits and continuation

Current admin is the owner-capable principal for DB operations; distinct live owner/admin delegation and signed user/ACL CRUD have not yet been implemented. Enrollment files are trusted local operator-controlled files, not signed ownership registries; OS ACL and secure host remain mandatory. Keep `--require-owner-keys` in deployment configuration to reject legacy password-only stores. No silent migration of old verifier files. Staged rotation/revocation/recovery now use the new-key proof lifecycle described in ACCOUNT_KEY_LIFECYCLE.md and require full stop/restart; existing sessions cannot be revoked live yet. Database identity changes during copy/rekey require intentional re-enrollment against the new identity. The legacy hybrid TLS profile uses ordinary PKI. An explicit strict ML-DSA-65 certificate and handshake policy is now available; see PQ_CERTIFICATE_POLICY.md. Opt in at both server and client to reject classical chains/signatures without downgrade. Key compromise, endpoint malware, malicious server operator, SQL/runtime bugs and plaintext in process memory are separate threats. A public signed snapshot is distinct from live database read permission. No production security certification claimed.
