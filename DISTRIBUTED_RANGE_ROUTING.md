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
replica consistency, writable leader election/failover (separate durable election control below), network partition
handling, cross-shard transactions, distributed backup, global quotas and
distributed SDK adapters/deployment packages. These limits must remain
explicit rather than imply a production cluster.

## Durable fixed-membership election control (Unix, opt-in PQ identity)

`src/consensus_election.rs` and the `atomdb-election` executable implement
a separate election-control foundation. This does not open a live database, replicate a transaction log or
enable writable leader promotion. The original local file-exchange
control is supplemented by the dedicated strict-PQ listener below. It generates and verifies signed
historical majority certificates for a fixed membership of 3–15 odd
nodes. The original file-exchange process tests simulate partitions by
withholding artifacts; the network extension below uses real sockets.

- The owner-authorized ML-DSA-65 membership is canonical and has a unique
  nonzero cluster identity, epoch, distinct node identities and distinct
  node keys, each separate from the membership authority key. Pin the
  exact artifact BLAKE2b-512 digest, cluster, epoch and authority key via an
  independent trusted channel. No runtime membership change is supported.
- A node owns an exclusive locked private state directory and a distinct
  locally provisioned nonzero 32-byte state MAC key and signing key.
  Immutable bounded HMAC-SHA256 chain records contain membership digest,
  node ID, exact sequence, current term, vote target and request digest,
  last accepted and committed log metadata, and previous state tag.
  Publish each no-clobber record after file sync and sync its directory
  before returning a vote or election request. A publication error
  poisons the live state; reopen using the independently retained floor.
  Scan is capped at 65,536 state records plus at most 64 private orphan
  staging files; gaps, malformed names, invalid permissions, corruption,
  identity/chain mismatch and floor rollback/fork are rejected. No
  automatic deletion/compaction of control state is implemented.
- A trusted operator enrolls the **initial** accepted/committed log
  positions. Their term/index/digest are immutable in this election-only
  implementation. There is no append, commit-index advancement, or proof
  these positions represent native database contents. Candidate requests
  bind exact membership, candidate, term, last and committed positions
  under a separate ML-DSA domain. Verify before updating state. A valid
  higher term is durable even if freshness fails. Committed positions
  must match exactly (conservative until replicated-log prefix proofs
  exist), candidate last position must not be older by (term,index),
  and equal positions must have the same exact digest.
- One durable vote per node per term, bound to the exact request body
  digest. Candidate self-vote is committed before releasing request and
  grant; exact logical retry/resume is supported, but a different
  candidate or different request body in a voted term is denied. Grant
  signatures use their own domain, include voter and candidate identity,
  term, membership digest and request digest. A canonical certificate
  requires distinct authorized voters, candidate self-vote and a strict
  majority; duplicate, minority, mixed-request, invalid-signature or
  foreign-membership artifacts fail validation.
- The safety argument is quorum intersection for cooperating crash-fault
  nodes with durable one-vote state. It does not tolerate a malicious
  node signing twice, cloned node keys/state, rollback of both the store
  and external floor, filesystem administrators, or compromised MAC keys.
  Retain the newest exact checkpoint independently **before releasing
  artifacts to peers**; the CLI fsyncs a no-clobber checkpoint output
  before publishing vote/request files, but the operator must retain it
  in a trusted external location. An older anchor cannot detect removal
  of a later tail. No hardware monotonic counter or external anchor
  service is claimed.

Example local control flow (one real private directory and independent
key material per member, separately trusted artifact exchange):

```sh
atomdb-election key-public OWNER_PRIVATE_DER OWNER_PUBLIC
atomdb-election key-public NODE_PRIVATE_DER NODE_PUBLIC
atomdb-election membership-sign OWNER_PRIVATE_DER CLUSTER_HEX EPOCH MEMBERSHIP \\
  NODE1_HEX NODE1_PUBLIC NODE2_HEX NODE2_PUBLIC NODE3_HEX NODE3_PUBLIC
# Independently distribute the reported membership_pin, owner public key,
# cluster and epoch. Provision node-specific state key and private directory.
atomdb-election node-init MEMBERSHIP OWNER_PUBLIC CLUSTER_HEX EPOCH MEMBERSHIP_PIN \\
  NODE_HEX NODE_PRIVATE_DER NODE_STATE_KEY PRIVATE_STATE_DIR LAST_LOG COMMITTED_LOG FIRST_FLOOR
# LAST_LOG and COMMITTED_LOG are term:index:128-hex-digest strings;
# genesis is 0:0: followed by 128 zero hexadecimal digits.
atomdb-election node-start MEMBERSHIP OWNER_PUBLIC CLUSTER_HEX EPOCH MEMBERSHIP_PIN \\
  NODE_HEX NODE_PRIVATE_DER NODE_STATE_KEY PRIVATE_STATE_DIR OLD_FLOOR REQUEST SELF_VOTE NEW_FLOOR
# Another member, with its own key/store/floor, receives that request.
atomdb-election node-vote MEMBERSHIP OWNER_PUBLIC CLUSTER_HEX EPOCH MEMBERSHIP_PIN \\
  OTHER_NODE_HEX OTHER_PRIVATE_DER OTHER_STATE_KEY OTHER_PRIVATE_DIR OTHER_OLD_FLOOR REQUEST OTHER_VOTE OTHER_NEW_FLOOR
atomdb-election certificate MEMBERSHIP OWNER_PUBLIC CLUSTER_HEX EPOCH MEMBERSHIP_PIN REQUEST CERTIFICATE SELF_VOTE OTHER_VOTE
atomdb-election verify-certificate MEMBERSHIP OWNER_PUBLIC CLUSTER_HEX EPOCH MEMBERSHIP_PIN CERTIFICATE
```

A denied vote may still advance the term, so retain its new checkpoint.
`node-inspect` authenticates current state and writes a fresh floor outside
the state directory. `node-resume` reissues the exact current durable
candidate self-vote after interrupted artifact output. Output files are
new, private and outside state directories. Never infer a current leader
lease, quorum-committed data, proof of node liveness, writer authority,
automatic failover or replicated log from an election certificate. A
historical certificate remains verifiable after a newer election. Real
replicated-log commitment, broader replicated-log transport, writer fencing,
safe promotion/recovery and dynamic membership remain outstanding.

### Strict-PQ node listener and network campaign

With the `server-pq` feature, the same election binary also runs a
separate election-only TLS listener and an operator-triggered campaign over
real sockets. It never opens the native database for writes. **This election listener is
not a network replicated-log protocol, a heartbeat-based leader service
or a writable failover implementation.** No automatic timer campaigns are
enabled until the leader liveness and replicated-log safety protocol is
implemented.

Provision a separate exact, independently pinned local endpoint map with
one row for each member, including this node. Its UTF-8 bytes are
BLAKE2b-512 pinned out-of-band (not a digest trusted merely because it
comes with the file). Format with literal TAB delimiters:

```text
ATOMDB-ELECTION-ENDPOINTS-V1<TAB>MEMBERSHIP_PIN_HEX
NODE_HEX<TAB>LITERAL_IP:PORT<TAB>HOSTNAME<TAB>ABSOLUTE_CA_PEM_PATH<TAB>LEAF_DER_BLAKE2B512_HEX
```

Order is not significant but the independent digest binds the exact
serialized bytes; every membership node must appear once, addresses
and TLS leaf pins must be distinct, ports nonzero, names valid and CA
paths absolute/local. Reject unknown nodes and nonmatching membership.
Each listener's TLS certificate must match its own independently pinned
leaf; clients verify strict PQ CA path, hostname, ML-DSA-65 certificates
and handshake, ML-KEM hybrid + AES-256-GCM and exact leaf before
transmitting the signed vote request. The dedicated `atomdb-election-v1`
ALPN cannot use raw or SQL protocol. A received vote is verified against
the exact request and expected member key; an authenticated TLS endpoint
cannot count another node's vote.

```sh
# Each member has its own initialized node store, key and external floor.
# The floor output directory already exists and has private permissions;
# it must be disjoint from the native election state directory.
atomdb-election node-serve MEMBERSHIP OWNER_PUBLIC CLUSTER_HEX EPOCH MEMBERSHIP_PIN \\
  NODE_HEX NODE_PRIVATE_DER NODE_STATE_KEY PRIVATE_STATE_DIR OLD_FLOOR \\
  ENDPOINTS_FILE INDEPENDENT_ENDPOINTS_PIN TLS_CERT_PEM TLS_KEY_PEM PRIVATE_FLOOR_DIR TIMEOUT_MS MAX_CONNECTIONS
# Commands on this member's trusted local stdin (TAB before output path):
# status
# campaign<TAB>NEW_CERTIFICATE
# resume<TAB>NEW_CERTIFICATE
# stop
```

The local listener and candidate campaign share a single exclusive native
ElectionNode owner under a mutex. An authenticated request is checked
before state mutation; the lock covers the term/vote and durable exact
floor publication, never outbound peer network waits. A campaign first
durably records its exact self-vote and floor, then queries the other
pinned members sequentially, stopping at majority. Invalid/failed peer
connections and denied votes do not count. It rechecks its own current
term, exact self-vote and request digest before forming a historical
certificate. If a higher term supersedes it or a majority is not
available, no certificate is emitted. `resume` resends the same logical
durable self-vote rather than inventing a conflicting request.

The local floor sink writes immutable, private, no-clobber
`floor-{sequence:020}.pin` files with file and directory sync. It checks
the highest existing exact floor against the native journal on open,
rejects future/forked/missing live floor state, and records any durable
unsigned term/vote prefix before serving after restart. A lost/failing
floor output makes the service fail closed; no signed response is
released until a new exact floor is durable. Even a legitimate denied
vote may advance term and must persist the floor. Keep the newest exact
floor independently of the process/filesystem; this local sink is not
itself a secure external monotonic storage service.

One request per connection, exact bounded signed frame/reply, absolute
handshake/request/reply deadlines, 100–10,000 ms timeout, 1–32 concurrent
connections, fixed global maximum 256 connection admissions per minute.
Connection admission uses constant memory; malicious traffic can still
exhaust availability. Loopback is default, explicit `--allow-remote`
is required for non-loopback listener binding. Output paths are local
operator inputs only, distinct and outside the state and floor dirs.
Trusted stdin EOF stops the service. No network operator controls, data
mutations, automatic leader lease, log replication, writer fencing,
dynamic membership, or Byzantine tolerance.

For a separate already-signed request on a trusted operator device,
`network-request MEMBERSHIP OWNER_PUBLIC CLUSTER EPOCH PIN ENDPOINTS
ENDPOINTS_PIN NODE_HEX REQUEST NEW_VOTE TIMEOUT_MS` verifies the exact
recipient's TLS and vote; it does not create a local self-vote or election
certificate. The tested process fixture is loopback on one Linux host,
not a multi-host reliability certification.

### Authenticated encrypted durable replicated-log foundation

The Unix `pq-identity` Rust election owner now has an opt-in **local
durable replicated-log state machine**. This is not yet a network AppendEntries
protocol, complete Raft consensus, applied SQL/native database writes,
writer fencing, or writable failover. Election TCP remains election-only.
The Rust API transfers bounded signed artifacts in memory; no CLI command
writes plaintext payloads or proof artifacts to disk. The separate
`node-log-enable COMMON OLD_FLOOR NEW_FLOOR` command activates an empty
enrolled log and emits the new exact state floor; `node-inspect` reports
actual last/committed positions and whether the log is activated.

- **V1 compatibility and atomic records.** Existing V1 election stores
  reopen unchanged. A V2 log can only be explicitly activated at actual
  empty genesis, not from nonzero operator-supplied V1 metadata (which
  did not contain log entries). After activation, the same private,
  exclusively locked HMAC-chained sequence journal writes versioned
  ATELLOG2 records for enable, term/vote, append, and commit. A legacy
  reader fails closed on the new magic. The accepted entry and derived
  native log position are committed in one immutable fsynced no-clobber
  record, not in two independently published files; the external
  exact floor remains mandatory. New readers validate V1/V2 chain and
  state transition semantics, exact earlier floor and every accepted
  entry and commit proof on restart, rebuilding bounded entry metadata
  rather than reading the whole payload history into memory.
- **Exact encrypted contents.** Each entry is at most 1 MiB of payload,
  bound to the membership, elected current-term candidate, exact
  election request digest, term/index, predecessor position/digest,
  and a fresh random 32-byte salt with domain-separated payload hash.
  A separately domain-signed entry header binds its position digest;
  retry uses exactly the same entry. A new local per-node AEAD key is
  derived by domain-separated HMAC from the local state MAC secret;
  fresh 192-bit XChaCha20-Poly1305 nonces protect the full signed entry
  plus payload, and the full commit certificate (including the secret
  payload salt), with state/record context as AAD. Outer HMAC authenticates
  all state metadata and ciphertext. No plaintext payload, digest or
  salt is written in the state journal; term/index, salted position
  digests, lengths and election/commit metadata remain visible.
  Plaintext is processed in bounded zeroizing memory; callers must
  protect artifact/proof transport and any copies outside the journal.
- **Append safety.** A proposal needs a verified majority election
  certificate and the local leader's current persisted exact self-vote;
  a follower checks that certificate, the leader's separate entry
  signature, exact payload and predecessor, and actual accepted log
  positions corresponding to the certified election's last/committed
  prefix. The follower accepts only an exact next contiguous entry
  (or idempotent retry at identical position). A higher valid entry
  term and reset vote are persisted atomically with the entry; same-term
  vote cannot be changed. Conflicting, missing, noncontiguous or
  stale-term append is refused. No destructive truncation or overwrite,
  including of uncommitted tails, is implemented; safe conflict
  resolution/catch-up and richer replicated-log freshness are future
  work. This conservative restriction limits liveness.
- **Local acceptance versus quorum commitment.** An accepted entry is
  not committed or applied data. Its separate ML-DSA-65 ACK is signed
  only after durable authenticated append under the node lock and
  binds the exact membership, current term, entry digest/index, elected
  leader, voter and election request digest. The Rust API caller must
  retain the new external exact floor **before transmitting** an ACK.
  A canonical commit proof must contain a strict majority of distinct
  pinned nodes including the elected leader's own durable ACK, all for
  the same entry/current election. A commit record validates that proof
  against the exact actual accepted local entry in the current term and
  atomically advances the committed index (the verified contiguous prefix).
  Stale-term proof cannot advance commitment, duplicate proof is
  idempotent, and no committed prefix can roll back. A verified higher
  proof does not create native database writer rights.
- **Restart and recovery.** File sync and directory sync precede the
  append ACK or commit return; ambiguous publication poisons in-memory
  state until explicit reopen with the independently retained floor.
  Recover the exact locally accepted signed entry and its election
  certificate in zeroizing memory for idempotent retry; a signed
  entry without commit proof remains accepted-but-uncommitted.
  `committed_payload(index)` authenticates the exact original state
  record sequence/tag and its payload before returning data in memory,
  and rejects uncommitted indices. No native transaction application.
  The journal still caps sequences at 65,536, stages at 64, and memory
  at bounded entry metadata plus one bounded payload; no journal
  compaction/snapshot transfer, no Byzantine protection or hardware
  power-loss certification.

Rust workflow with independent enrolled nodes (not a promotion API):

```rust,ignore
a.enable_replicated_log()?;
b.enable_replicated_log()?;
// Existing durable signed majority election certificate for a.
let (entry, ack_a) = a.propose_entry(&election, payload)?;
let ack_b = b.append_entry(&election, &entry)?;
// Retain each latest external floor before sending its receipt.
let proof = CommitCertificate::build(&membership, &election,
    &entry[..ENTRY_HEADER_BYTES], &[ack_a, ack_b])?;
a.commit_entry(&proof)?;
b.commit_entry(&proof)?;
// Only an authenticated committed log payload; native DB apply is absent.
let bytes = b.committed_payload(1)?;
```

Remaining: authenticated bounded network append/ACK/commit delivery,
historical prefix catch-up, durable uncommitted conflict reconciliation,
heartbeat/leader liveness, membership changes, native logical/physical
operation application and crash-idempotent apply marker, writer fencing
and current-leader authorization before enabling writable failover.
