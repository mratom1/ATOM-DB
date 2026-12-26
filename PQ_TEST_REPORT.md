# Post-quantum transport and detached signatures verification

Development validation on Linux x86_64 with Rust 1.90, Rustls 0.23.49 and AWS-LC-RS 1.20.0, release, no external network listener. Full Linux release regression with server-pq: 219 passed, zero failed, six intentional crash-child helpers ignored. Classical server profile separately passed cargo check. All scoped native tests passed: 14 relational TLS (actual authenticated connection, typed SQL, ACL, concurrency), 8 raw TLS (including CLI, certificate/hostname denial, auth limits, wire capture, actual hybrid negotiation and classical-only downgrade denial), and 1 ML-DSA-65 detached signature test. The latter streams a 1 MiB+7-byte fixture, verifies pinned owner key/database identity/sequence, rejects wrong key, changed data, truncated data, changed manifest and insufficient freshness. No proprietary cryptographic primitive. TLS test certificate fixtures are classical; no post-quantum certificate-policy guarantee. Native Windows/Android/Apple builds of the optional PQ feature are not yet verified.

Commands:
```
cargo test --offline --locked --release --features server-pq --test pq_identity --test tls_server --test relational_tls_server -- --test-threads=1
cargo test --offline --locked --release --features server-pq -- --test-threads=1
```
