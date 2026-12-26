# Strict post-quantum X.509/TLS policy (development, ATOM DB 0.4.0)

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

## Entry points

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

## Certificate setup (isolated local QA example only)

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

## Implementation and guarantees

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

## Limits and deployment gates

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

## Reproducible validation

```sh
cargo test --offline --locked --release --features server-pq --test pq_certificate_policy -- --test-threads=1
cargo build --offline --locked --release --features server-pq
python3 tools/qa/pq_certificate_sdk_e2e.py
```

See `PQ_CERTIFICATE_POLICY_TEST_REPORT.md` for executed results and
artifacts; do not interpret the commands alone as a passed test.
