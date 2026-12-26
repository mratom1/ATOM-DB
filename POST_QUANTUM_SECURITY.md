# Post-quantum security architecture (development, 0.4.0)

## Implemented and enabled explicitly

- Build `cargo build --release --locked --features server-pq --bin atomdb-server` on a supported platform. Both raw and relational Rustls endpoints and matching clients negotiate TLS1.3 **X25519MLKEM768 only**, with AES-256-GCM/SHA384 only. AWS-LC implements the primitives. Classical-only peers cannot negotiate; no automatic fallback; both sides additionally inspect the negotiated group and cipher before application authentication, and disable resumption/tickets in this profile.
- Standard `server` feature remains classical for compatibility; it does not silently represent itself as post-quantum. Explicit build profile displayed at startup. No change to embedded format.
- TLS certificate authentication still uses verified CA/hostname; classical certificates can be forged by a future cryptographically relevant quantum computer. Hybrid KEM protects against harvest-now-decrypt-later, not all active future attacks. ML-DSA PKI and certificate policy remain separate work; strict application-level password + ML-DSA challenge authentication is implemented in OWNER_KEY_AUTH.md; no claim of end-to-end quantum-proof identity or FIPS-validated product.
- Opt-in `pq-identity` feature (also included in server-pq): AWS-LC ML-DSA-65 detached signatures of immutable exports, verified using **independently pinned** 1952-byte public key. Manifest magic ATOMSIG1, expected 32-byte DB identity, u64 sequence, u64 content length, SHA-512 content digest, 3309-byte signature. Domain-separated signing of the fixed manifest, streaming content hash (64 KiB buffer); no bespoke primitive. Reject wrong key, DB identity, too-old sequence, changed manifest/data, truncation. Externally trusted sequence required for replay protection. This is a low-level Rust API, not yet Studio publishing, an ownership registry, or a file format replacement. Owner keys generated in memory or imported from externally protected PKCS#8, no plaintext private-key file writer.
- Existing live file and backup encryption uses 256-bit XChaCha20-Poly1305 and Argon2id, optional independent 32-byte key file. Strong random keys remain essential even with quantum threat. Password entropy, endpoint security, AEAD nonce/integrity and key custody matter. AES-256-GCM is the strict network suite, not the existing at-rest primitive.

## Owner, user, public access model (partially implemented)

AUTH3 strict enrolled key authentication now enforces database identity pinning, TLS exporter binding, one random nonce per session, and existing admin/writer/read-only ACL after both password and proof pass. Live enrollment, role delegation and KEM recipient wrapping remain future work.

1. Owner generates signing and KEM keys on trusted device. Never transfer signing private key to the server. Establish owner identity separately from DB encryption password. Register independently verified public keys; one DB identity, explicit policies; no global master bypass.
2. Owner grants per-user public-key identity, role, scope and expiry (owner, delegated admin, editor, read-only). Verify fresh challenge bound to DB/user/session/TLS channel; prevent replay, enforce revocation and authorization in engine/server for every operation. Key possession proves cryptographic control, not legal ownership.
3. Encrypt data with a random symmetric DEK; wrap per-recipient using standardized ML-KEM-1024 + audited KDF/AEAD envelope where sharing is requested. KEM public key lets senders encapsulate, never read protected data. Read-only enforcement is separate access authorization, not a property of public key encryption.
4. Public release is explicit immutable snapshot: signed with owner ML-DSA key, readable without secret only for data owner chooses to publish. Reader must trust owner public key out of band, verify before exposing; modifying a local copy does not forge owner's signature. Private shared content requires per-recipient decryption. No plaintext public/owner mixing.
5. Key rotation, revocation and encrypted offline recovery, independently trusted rollback anchors, bounded authentication challenges/rate limits, auditable ACLs, UX for key backup and forgotten password. Offline copies cannot be revoked retroactively once a reader has decrypted them; UI cannot enforce DRM against a recipient who controls their own device.
6. Mobile/desktop embedded SDK stays offline independent of server and distributed mode. No mandatory accounts/online calls for local DB use. Native device key stores require platform-specific verification. Do not break existing .atomdb files. Chunk Locker .atom remains separate.

## Standards and sources

- NIST FIPS 203/204/205: https://csrc.nist.gov/Projects/Post-Quantum-Cryptography
- Rustls provider defaults: https://docs.rs/rustls/latest/rustls/manual/_05_defaults/index.html
- Rustls AWS-LC hybrid group: https://docs.rs/rustls/latest/rustls/crypto/aws_lc_rs/kx_group/static.X25519MLKEM768.html
