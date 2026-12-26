# ATOM DB distributed range-routing foundation (development, 0.4.0)

This is a real, deliberately scoped distributed storage foundation. An
application-side Rust router deterministically directs unsigned 64-bit record
IDs to independently operated native encrypted ATOM DB raw TLS servers. It
does not use another database engine or a distributed-storage dependency.
There is **no replication, leader election, consensus, failover, cluster
snapshot, distributed SQL, or cross-node atomic transaction** at this stage.

## Topology and routing guarantees

- `ShardMap::new` accepts 1–1024 immutable partitions, each with inclusive
  first/last u64 key boundaries, independently pinned encrypted database
  identity (16 bytes), concrete socket address, TLS hostname, a trusted CA
  file, and a distinct independently pinned 64-byte BLAKE2b-512 digest of
  that endpoint's exact leaf certificate DER. Input ordering is normalized by first key; the complete domain
  0 through `u64::MAX` must be covered once and only once. Reversed bounds,
  overlap, gap, zero/duplicate identity or leaf pin, duplicate server endpoint, invalid
  port/hostname/CA path and malformed inputs fail before network activity.
  IPv4-mapped IPv6 duplicates cannot bypass endpoint uniqueness.
- Replication factor is explicitly configured. Only factor 1 is accepted.
  Values other than 1 return `UnsupportedReplication`, not simulated copies.
- Binary search maps every key to exactly one canonical partition; no
  modulo overflow, random/default node, cross-domain write or automatic
  redistribution. `intersecting` returns routing metadata for an inclusive
  range, **not a range scan or fanout query**. The existing raw network
  protocol has no streaming range operation.
- `single_partition_scope` validates a bounded list of transaction-scope keys.
  A cross-shard scope returns `CrossShardTransactionUnsupported` without a
  network request. Same-shard validation **does not execute a transaction**:
  only atomic individual raw GET/PUT/DELETE requests are available via the
  current remote protocol.
- The map is an externally supplied, trusted, static deployment artifact.
  Existing servers enforce DB encryption, actual account permissions and
  independent DB identity. They do not independently enforce range boundaries.
  All routed application writes must pass through this router; direct
  authorized clients and conflicting operator maps can violate placement.
  Changing a map is not data migration or atomic rebalancing.

## Security and fault semantics

The routing/point-client implementation requires `server-pq`, uses the
strict ML-DSA-65 certificate policy from PQ_CERTIFICATE_POLICY.md, enforces
TLS 1.3, X25519MLKEM768 and AES-256-GCM, then compares the verified
peer leaf certificate DER digest against the distinct independent pin **before
sending any AUTH password or account data**. Only after that pin matches does
it perform DB-pinned AUTH3 password plus ML-DSA-65 key proof on every new connection. Password-only/classical
fallback, unknown ID, wrong hostname or CA, missing proof, and failed
authentication fail closed. The older `server` feature exposes only
map validation, intentionally not the weaker password-only router.
The operator must independently trust and pair the exact leaf pin, unique
server private key/certificate and database identity for each shard; never
learn a pin from a first unverified network connection. A different leaf
sharing the same CA and hostname cannot obtain the application password.
The server verifies that its AUTH3 store is pinned to its actual database,
and the pinned connection's challenge is checked against the operator's
independently obtained DB identity. This is not remote attestation of a
malicious server, proof of data freshness, or protection against compromised trusted CA/endpoint. Existing external rollback anchors remain the operator's responsibility; the routing identity pin alone cannot prove that a copied node is at the newest committed generation.

One credential (username, owned zeroizing password bytes, local
`OwnerSigningKey`) is required per exact database identity. No private key
is sent to the service. Native per-account ACLs remain authoritative, and
read-only accounts cannot write through the router. Keep CA/password/key
files independently protected; no credentials are stored on disk by this
router. Callers still control the lifetime of their input secrets and local
endpoint security.

Each Router caches at most 64 authenticated connections with deterministic
least-recently-used eviction (the caller can set a lower maximum). Connections
are opened lazily; the budget holds during a new handshake. Separate routers
may be used by concurrent application workers, subject to native server
limits. This is not a transparent async pool or global cluster limit.

Error contracts:

- `ConnectionUnverified { shard }`: connection, certificate or endpoint did
  not verify for that shard; no operation sent on that failed connection.
- `CertificatePinMismatch { shard }`: strict CA/hostname TLS verification
  succeeded but the exact independently trusted leaf digest did not match.
  No AUTH password, user login proof, or data operation was sent.
- `AuthenticationUnverified { shard }`: required identity/account proof
  could not be established; no operation sent. Existing login challenge API
  does not always distinguish wrong credentials from an interrupted proof
  exchange.
- `Rejected { shard, status }`: native authority or request validation
  denied the operation (e.g. DENIED, AUTH_REQUIRED). Session invalidation
  discards cached connection. There is no automatic retry.
- Successful GET returns `Some(bytes)` (including empty values); only the
  exact target's explicit NOT_FOUND returns `None`. Read transport/protocol
  or server failure returns `ReadFailed { shard }`, not a missing record.
- PUT/DELETE transport, unexpected response, or native SERVER_ERROR is
  conservatively `MutationOutcomeUnknown { shard }`: a durable publication
  could have happened before the response was lost. Do not blindly retry.
  The router drops the failed socket, never sends the write to another
  partition and never resends it automatically. Reconcile with a separate
  authenticated read/operation on that same shard first.
- An idle/closed cached connection's next operation can fail rather than
  secretly reconnecting and replaying it. `disconnect(id)` explicitly
  discards the cached connection; the next separate request may authenticate
  a new one to the same exact partition. No retries or failovers.
- `probe(id)` performs one bounded, authenticated read-only GET of that
  partition's assigned first key (never the admin integrity CHECK). Positive
  liveness is `Health::BoundaryPresent` or `Health::BoundaryAbsent`;
  discarded response bytes are zeroized on the client. Auth/transport/
  permission failures keep their exact ordinary request error categories,
  not a false unhealthy/healthy Boolean. This is an on-demand per-shard
  observation, not a heartbeat service, replication health or failover.
  Native raw roles all permit GET; an explicit permission-denial response
  would still remain a `Rejected` error, not an absent record.
- Each native shard's existing COW data publication/durability semantics
  apply; there is no cross-shard durability acknowledgement or atomicity.

## Rust developer integration

Build with the library feature `server-pq`; create or open independent
encrypted databases on the chosen nodes. Provision each node separately with
an identity-pinned AUTH3 verifier store, its own credentials and private
ML-DSA certificate chain. Obtain and trust each database ID via the existing
`atomdb-server identity-raw DB PASSWORD_FILE` mechanism; trust the CA
certificate, hostname and exact leaf DER digest independently. For a securely
obtained copy of the intended leaf certificate, calculate the BLAKE2b-512 pin
locally (take the 128 hex characters from the output):

```sh
openssl x509 -in trusted-server-leaf.pem -outform DER | openssl dgst -blake2b512
```

Provision distinct leaf private keys and certificates per shard. Rotate by
independently re-provisioning the trusted map/pin and constructing a new
Router; automatic certificate or credential rotation in a live Router is
not supported. Server-side account revocation still rejects old sessions
and proof, with no silent retry or downgrade. The operator then starts each raw
node using `atomdb-server serve ... --strict-pq-certs --require-owner-keys`
(see OWNER_KEY_AUTH.md and PQ_CERTIFICATE_POLICY.md for exact CLI arguments).
If remote binding is needed, it remains explicit and requires the existing
`--allow-remote` option and secure networking configuration.

The following application example assumes two already provisioned nodes.
It avoids placeholder or copied production private keys: credential inputs
are caller-owned values loaded from protected files by the caller.

```rust
use atomdb::distributed::{Router, ShardCredentials, ShardMap, ShardSpec};
use atomdb::pq_identity::OwnerSigningKey;
use std::{net::SocketAddr, path::PathBuf, time::Duration};

fn connect(
    a_id: [u8;16], b_id: [u8;16],
    a_leaf_pin: [u8;64], b_leaf_pin: [u8;64],
    a_addr: SocketAddr, b_addr: SocketAddr,
    a_password: Vec<u8>, b_password: Vec<u8>,
    a_key_der: &[u8], b_key_der: &[u8],
) -> Result<Router, Box<dyn std::error::Error>> {
    // The caller supplies independently pinned IDs, CA PEM files, and
    // protected private-key DER. Key material remains local.
    let first = ShardSpec {
        first: 0, last: u64::MAX/2, database_id: a_id,
        address: a_addr, tls_hostname: "shard-a.internal".to_owned(),
        trusted_ca: PathBuf::from("shard-a-ca.pem"),
        leaf_der_blake2b512: a_leaf_pin,
    };
    let second = ShardSpec {
        first: u64::MAX/2+1, last: u64::MAX, database_id: b_id,
        address: b_addr, tls_hostname: "shard-b.internal".to_owned(),
        trusted_ca: PathBuf::from("shard-b-ca.pem"),
        leaf_der_blake2b512: b_leaf_pin,
    };
    let map = ShardMap::new(vec![first,second],1)?;
    let creds = vec![
        ShardCredentials::new(a_id,"writer",a_password,OwnerSigningKey::from_pkcs8(a_key_der)?)?,
        ShardCredentials::new(b_id,"writer",b_password,OwnerSigningKey::from_pkcs8(b_key_der)?)?,
    ];
    Ok(Router::new(map,creds,2,Duration::from_secs(8))?)
}

// In your application after constructing the router:
// router.put(7, "မြန်မာ".as_bytes())?;
// router.put(u64::MAX, b"belongs to second node")?;
// assert_eq!(router.get(7)?, Some("မြန်မာ".as_bytes().to_vec()));
// assert!(router.delete(u64::MAX)?);
```

A path-driven executable Rust example is `examples/distributed_client.rs`.
Use a trusted, eight-line UTF-8 configuration for each node, in this exact
order (no labels, no secret bytes, blank lines rejected):

```text
DB_ID_32_HEX_DIGITS
127.0.0.1:7040
shard-a.internal
shard-a-ca.pem
LEAF_CERTIFICATE_DER_BLAKE2B512_128_HEX_DIGITS
writer
shard-a-password.pw
shard-a-account-private.der
```

Use the actual ID, endpoint, hostname, CA, independently verified exact leaf
pin and credentials for each node.
Relative paths resolve from the config file's directory. Secret files
are bounded, regular files and must be private (Unix permission checks;
operator ACLs on other platforms). Password bytes are exact, including
any newline. The example uses only node configuration paths as CLI
arguments; no passwords or private keys appear on the command line.

```sh
cargo build --offline --locked --release --features server-pq --example distributed_client
# A covers 0..9, B covers 10..u64::MAX:
./target/release/examples/distributed_client 9 A.conf B.conf put 9 value.bin
./target/release/examples/distributed_client 9 A.conf B.conf get 9 > retrieved.bin
./target/release/examples/distributed_client 9 A.conf B.conf probe 10
./target/release/examples/distributed_client 9 A.conf B.conf delete 9
```

`get` writes exact bytes to stdout; a missing record is a nonzero error.
`probe` takes a routing key, resolves its shard, and reads only the lower
boundary. A separate full executable smoke
`tools/qa/distributed_client_e2e.py` starts two independent command-line
server processes, generates isolated certificates/account keys, creates
native encrypted DB files and drives this example.

A fully executable three-node test also lives in
`tests/distributed.rs::real_nodes::three_native_tls_nodes_exact_routing_bounded_cache_and_reopened_data`.
It provisions temporary ML-DSA certificates/users, starts three genuine
loopback TLS servers with separate encrypted database files, constructs the
map, performs routed CRUD including u64 boundary keys, verifies exact local
placement, closes the servers and reopens each preserved database.

## Source, tests and limits

- `src/distributed.rs`: validation, routing, bounded verified-client cache,
  pre-authentication exact leaf pin, point API, explicit failure semantics.
- `src/server.rs`: verified TLS peer leaf BLAKE2b-512 digest and graceful
  pre-authentication close helpers.
- `tests/distributed.rs`: malformed-map, exact-range, three-node data
  survival, node failure, pin/auth/ACL tests.

```sh
cargo test --offline --locked --release --features server-pq --test distributed -- --test-threads=1
cargo build --offline --locked --release --features server-pq --example distributed_client
python3 tools/qa/distributed_client_e2e.py
```

See DISTRIBUTED_RANGE_ROUTING_TEST_REPORT.md for the actual result.
The Rust integration tests use multiple socket listeners and independent stores inside
one local test process; the executable smoke runs separate server processes.
Neither is a multi-host resilience certification.
The optional Unix signed static topology now provides server-enforced raw
partition bounds and independently pinned authenticated static maps (see
SIGNED_STATIC_TOPOLOGY.md). Remaining: cross-platform enforcement, dynamic map
distribution, safe repartitioning, shard-wide query/transaction protocols,
replica consistency, leader election, failover/recovery, network partition
handling, cross-shard transactions, distributed backup, global quotas and
distributed SDK adapters/deployment packages. These limits must remain
explicit rather than imply a production cluster.
