# Security status
Development-only embedded engine. No network listener, authentication, encrypted files, password features, TLS or production key handling implemented. Do not open sensitive data with this version. CRC32C is NOT cryptographic authentication; a malicious file can forge checksums. File permissions are OS-controlled. Exclusive advisory lock protects cooperating processes, not hostile writers. Use isolated unprivileged processes for testing untrusted files.

Implemented bounds: validated page size, CRC, slot count, pointer direction, checked u64 offsets, max tree depth 64, bounded 16 MiB value allocation, strict ordering and integrity checks. Reject existing destination files, reject malformed/truncated committed headers, block writes on degraded header. No unsafe Rust in storage code. No destructive repair.

Future: threat model by mode; audited AEAD with unique authenticated page/log nonces, Argon2id and optional external key file, zeroization, versioned key envelopes, key rotation; protect backups/WAL; fuzz parser and storage; fail closed on invalid authentication; TLS and auth rate limits; RBAC. No homegrown cryptographic primitive.
