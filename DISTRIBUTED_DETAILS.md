# Distributed system, MVCC and replica details

Consolidated from the original engineering documents. Detailed evidence, commands and historic scope remain below; current release status is in [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md) and [CURRENT_FEATURE_MATRIX.md](CURRENT_FEATURE_MATRIX.md).

## Contents

- [Distributed Range Routing](#doc-distributed-range-routing)
- [Mvcc Point Transactions](#doc-mvcc-point-transactions)
- [Mvcc Range Transactions](#doc-mvcc-range-transactions)
- [Physical Pitr Archive](#doc-physical-pitr-archive)
- [Recorded Time Pitr](#doc-recorded-time-pitr)
- [Replica Archive Shipping](#doc-replica-archive-shipping)
- [Signed Static Topology](#doc-signed-static-topology)
- [Snapshot Isolation](#doc-snapshot-isolation)


---

<a id="doc-distributed-range-routing"></a>
## Distributed Range Routing

### ATOM DB distributed range-routing foundation (development, 0.4.0)

This is a real, deliberately scoped distributed storage foundation. An
application-side Rust router deterministically directs unsigned 64-bit record
IDs to independently operated native encrypted ATOM DB raw TLS servers. It
does not use another database engine or a distributed-storage dependency.
There is **no replication, leader election, consensus, failover, cluster
snapshot, distributed SQL, or cross-node atomic transaction** at this stage.

#### Topology and routing guarantees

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

#### Security and fault semantics

The routing/point-client implementation requires `server-pq`, uses the
strict ML-DSA-65 certificate policy from SECURITY_DETAILS.md, enforces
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

#### Rust developer integration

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
(see SECURITY_DETAILS.md and SECURITY_DETAILS.md for exact CLI arguments).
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

#### Source, tests and limits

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

See TEST_REPORT_DISTRIBUTED.md for the actual result.
The Rust integration tests use multiple socket listeners and independent stores inside
one local test process; the executable smoke runs separate server processes.
Neither is a multi-host resilience certification.
The optional Unix signed static topology now provides server-enforced raw
partition bounds and independently pinned authenticated static maps (see
DISTRIBUTED_DETAILS.md). Remaining: cross-platform enforcement, dynamic map
distribution, safe repartitioning, shard-wide query/transaction protocols,
replica consistency, writable leader election/failover (separate durable election control below), network partition
handling, cross-shard transactions, distributed backup, global quotas and
distributed SDK adapters/deployment packages. These limits must remain
explicit rather than imply a production cluster.

#### Durable fixed-membership election control (Unix, opt-in PQ identity)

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

##### Strict-PQ node listener and network campaign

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

##### Authenticated encrypted durable replicated-log foundation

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

Remaining: historical prefix catch-up, durable uncommitted conflict reconciliation,
heartbeat/leader liveness, membership changes, native logical/physical
operation application and crash-idempotent apply marker, writer fencing
and current-leader authorization before enabling writable failover.


#### Bounded strict-PQ replicated-log delivery (Unix, operator-triggered)

The same pinned strict-PQ node listener now negotiates a distinct
`atomdb-replicated-log-v1` ALPN, without changing V1 election frames.
A bounded APPEND request carries the exact election certificate and signed
entry (payload at most 1 MiB); COMMIT carries the exact majority proof.
The client independently verifies the peer CA, hostname and pinned leaf
**before** sending any application bytes. A verified signed append ACK binds
the expected peer and exact entry. A separately domain-signed commit receipt
binds the expected peer, exact proof, committed position and latest
authenticated floor. The receiver persists its native journal and independent
floor before returning either receipt. Bounded connection and frame limits
remain in force; failure releases no success receipt.

Use the existing trusted stdin on the elected candidate's `node-serve`:

```text
replicate<TAB>EXACT_ELECTION_CERTIFICATE_FILE<TAB>PAYLOAD_FILE
status
replicate-resume<TAB>INDEX
```

Here `<TAB>` is a literal tab, and the operator provides an explicitly bounded
payload file. A new entry requires no uncommitted tail. The local elected
candidate durably accepts the entry and retains its floor, releases the
node lock during network operations, collects distinct exact ACKs including
its own, and rechecks current term/self-vote before durable local commit.
Report fields distinguish `accepted`, `unavailable`, `local_committed`,
`remote_committed` (verified remote commit receipts), and `superseded`.
A minority can leave an accepted entry but cannot create a majority commit.
After restart, exact latest-current-term resume reconstructs the encrypted
accepted artifact; it can finish a pending entry or redeliver an already
locally committed proof. It is not a general historical catch-up protocol.
The signed proof is retained encrypted in native node state; no proposal or
proof file is emitted to disk. Independently stop/reopen a node with its
trusted floor and compare committed bytes without printing data:

```text
atomdb-election node-log-check COMMON OLD_FLOOR INDEX EXPECTED_FILE
```

Three independent V2 process listeners exercised minority, restart/resume,
failed-floor withholding, wrong leaf before payload, stale certificate,
malformed frame, missing prefix, exact independent committed bytes and no
plaintext journal. The V1 election-only transport also passed unchanged.
No arbitrary native database writes, historical/conflicting-tail repair,
heartbeat, leader lease, writable promotion or distributed transactions are
provided by this checkpoint.


---

<a id="doc-mvcc-point-transactions"></a>
## Mvcc Point Transactions

### Bounded point-key optimistic MVCC transactions

ATOM DB 0.4.0, development. The native append-only COW engine already retains old roots and gives immutable in-process read snapshots. Previously any later committed database generation invalidated an optimistic write, including disjoint keys. This opt-in Rust API adds **exact point read/write-set validation**. It is not general SQL MVCC, multi-process parallel writers, fine-grained predicate locking, or physical old-page reclamation.

#### Use from Rust

`src/mvcc_points.rs` is re-exported by `src/snapshot.rs`.

```rust
use atomdb::{Db, snapshot::{SharedDb, PointLimits, PointCommit}};
let shared = SharedDb::new(Db::open_encrypted("store.atomdb", b"example", None)?)?;
let mut tx = shared.begin_points(PointLimits::default())?;
let value = tx.get(42)?; // captured version, including absence
tx.put(42, b"new value")?;
match tx.commit()? {
    PointCommit::Committed { generation } => println!("Committed generation {generation}"),
    PointCommit::Conflict => println!("Retry from a fresh snapshot and recompute"),
}
# Ok::<(), atomdb::Error>(())
```

For relational explicit primary keys, construct `SharedRelDb` from a native `RelDb` (including Unix encrypted journaled relational mode). `begin_points` returns `RelPointTransaction`, with `get(table,id)`, `insert(table,Row)`, `update(table,Row)`, `delete(table,id)`, `commit` and `rollback`. Read-your-writes shows staged statements, including delete then insert. Ordered DML replay preserves FK/unique ordering; every statement is executed and constrained again inside a single native transaction. If any operation fails, the whole transaction is rolled back, except ordinary native I/O uncertain-commit semantics still require reopen/verification. Never blindly retry uncertain writes.

#### Guarantees and boundaries

- Each begin captures the immutable native COW catalog/root and holds the shared owner alive. Computation and staging can happen independently on multiple threads; physical commits still serialize under the owner mutex and current native durability mode.
- Each unique read key (including missing records), and each blind write key, is observed. If generation changed, commit compares exact original snapshot bytes with the current committed bytes for **every** observed key. No hash collision assumption. Value-returning reads do not expose untracked snapshot predicates. A changed observed byte value yields `Conflict` before staging any physical mutation. Equal current values may be serialized after intervening non-observable changes. Disjoint writes may commit based on the same captured generation.
- Relational scope validates stable table identity, schema, constraints, foreign-key metadata, and index definitions (ignoring mutable roots/counts/statistics and explicit-ID auto-sequence high-water). Schema drop/rename/alter or changed referenced-by metadata rejects stale operations. Native FK/UNIQUE/CHECK enforcement occurs at actual commit against current state. Validation uses exact wire bytes, including signed-zero representation. Different constraint failure is an actual error, not a false success/conflict.
- Staged writes and read-set sizes are bounded per transaction, default 1,024 unique points, 2,048 staged mutations and 32 MiB logical write bytes; configurable ceilings 4,096 / 8,192 / 64 MiB. Intermediate relational ordered operations count towards byte budget. Staged buffers zeroize on drop. Aggregate admission is shared by every clone of one owner: default up to 32 active point transactions and 256 MiB reserved logical write budget, configurable via `new_with_point_budget(db, PointOwnerLimits { ... })`; reservation is acquired before snapshot and released on commit/conflict/error/rollback/drop. A failed operation poisons the staged transaction; commit cannot publish earlier mutations. In addition to staged budget, bounded native page/cache, catalog descriptors, temporary record copies and caller-owned data exist. This is not a global process-memory cap; independent owners, regular snapshots, native buffers, temporary and caller-owned data are outside it.
- The original begin_points API does not expose range/predicate reads; the optional begin_ranges/read_range API now supports bounded primary-key intervals (see DISTRIBUTED_DETAILS.md). Arbitrary predicates, index lookup, SQL, generated IDs, schema DDL and multi-database transactions are not exposed. Existing whole-generation `commit_if_current` is the conservative path for tracked range/predicate reads; do not mix new point transactions with external reads that cannot be validated. There is no serializable claim for decisions based on data read outside this transaction. Explicit IDs only; constraints and foreign-key dependencies run at commit.
- Reads/commits share one process-owned handle; no writer parallel disk I/O, no cross-process MVCC, no automatic GC or reclamation while snapshots retain old COW pages. Native file compatibility unchanged. Rust SDK only for this new point API; other SDKs currently use prior shared/native SQL modes.

#### Reproducible verification

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 CARGO_BUILD_JOBS=2 \
cargo test --offline --locked --release --no-default-features --test mvcc_points -- --test-threads=2 --nocapture
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 CARGO_BUILD_JOBS=2 \
cargo run --offline --locked --release --no-default-features --example mvcc_points_bench -- 100000
```

Initial six focused release tests passed (0 failed): eight threads staged disjoint key writes from the same snapshot, all committed; write skew, absence, blind overwrite and budget conflicts blocked; four contending incrementers committed exactly 200 increments with 17 actual conflicts/retries; relational unique constraint atomic rollback, schema change and max-u64 read-your-writes; journaled FK ordering and durable reopen. Final expanded regression includes 4 simultaneous journaled relational writers and deterministic reference model.

#### Measured benchmark (actual)

Linux x86_64 shared VM, Intel Xeon Platinum 8573C, 9 available CPUs, ext4, ~9.7 GiB machine memory. 4,096-byte native pages, 100,000 encrypted 64-byte raw records per fresh independent database. Eight workers / 100 synchronized waves / 16 disjoint records per worker. Each wave intentionally starts at one shared generation. Exact full 100k values and integrity after reopen verified for both paths. No retries in this specific workload, identical commit durability mode and storage. This workload measures avoidable conflict rate, not general throughput or a claim over external engines.

| Mode | Attempts | Commits | Conflict | Rows updated | Update stage seconds | Complete verify seconds | Physical bytes |
|---|---:|---:|---:|---:|---:|---:|---:|
| Whole generation | 800 | 100 | 700 | 1,600 | 0.423894 | 0.140525 | 10,410,272 |
| Fine-grained point | 800 | 800 | 0 | 12,800 | 0.767282 | 0.132071 | 19,985,112 |

The point mode committed eight times as many actual transactions in this purposely disjoint workload, not eight times faster; it wrote more pages and took longer in total. Full old-version reclamation, broader logical WAL and distributed consistency are separate gates.

Final expanded focused server-pq release regression: **8 passed, 0 failed, 0 ignored, 5.15s**. Actual four simultaneous journaled relational writers with distinct primary IDs and persistent unique index, all 200 rows and indexed results verified after close/reopen; deterministic 64-wave reference model checks observed-key conflict outcomes and exact data after each wave; contending four-thread increments exact 200 with 16 observed retries. Staged data buffers now zeroized. Full current repository regression is separate.

Current full-suite execution of `tests/mvcc_points.rs`: **9/9 passed, 0 failed, 3.48s**, including aggregate owner reservation rejection and release across failure, rollback, drop and successful commit (cloned owners share aggregate budget). No native storage format change.


---

<a id="doc-mvcc-range-transactions"></a>
## Mvcc Range Transactions

### Bounded primary-key range MVCC (development)

The native Rust in-process shared owner now has an opt-in exact range
read/compute/write path for raw u64 keys and relational primary IDs.
It extends the existing point read/write validation without changing
native disk formats, COW publication or journal/physical PITR behavior.
This is not general SQL predicate MVCC, parallel physical writers, cross-
process MVCC or automatic old-version reclamation.

#### Rust usage

```rust
use atomdb::{Db, snapshot::{SharedDb, PointLimits, RangeLimits, PointCommit}};
let db = SharedDb::new(Db::open_encrypted("store.atomdb", b"example", None)?)?;
let mut tx = db.begin_ranges(PointLimits::default(), RangeLimits::default())?;
let observed = tx.read_range(100, 199)?; // inclusive, ordered, complete
if observed.is_empty() { tx.put(100, b"reserved")?; }
match tx.commit()? {
    PointCommit::Committed { generation } => println!("Committed {generation}"),
    PointCommit::Conflict => println!("Retry with fresh reads and recompute"),
}
# Ok::<(), atomdb::Error>(())
```

Use `SharedRelDb::begin_ranges` and `tx.read_range("table", low, high)`
for ordered typed `Row` values. Existing explicit-ID insert/update/delete,
point get, rollback and commit APIs are available on the same transaction.
Both range readers return a complete result or an error (never an
untracked prefix), merging all staged writes and deletes up to that read.
Calling a range read on a transaction opened with `begin_points` fails
closed; explicit range admission is required. Existing point and snapshot
APIs remain unchanged.

#### Exact conflict validation

Every range observation records its original inclusive key interval, even
if empty. The transaction captures an immutable native COW root. When
generation has changed, commitment compares every old and current ordered
row key and exact stored value in every observed range while holding the
serialized native owner commit lock. This covers inserts into gaps and
empty ranges (phantoms), deletes, changed values (including changed
zero-length values), and overlapping intervals. No digest collision
assumption. Equal exact ranges permit unrelated writes in intervening
generations; point read/write checks remain in place for individual keys.
Relational validation also compares the captured stable table identity,
schema/constraints and index descriptors against the current catalog,
including empty ranges. DDL rename/drop/schema edits conflict, and
the final transaction reexecutes native FK, unique and other constraints.
Staged operations publish only after all validation succeeds. Ordinary
durability behavior of each underlying native transaction is preserved,
including opt-in Unix intent and physical recorded-time PITR.

Read-only transactions are also validated when explicitly committed;
snapshot reads not included in a transaction are not covered by this
guarantee. The API makes no claim about arbitrary SQL predicates or
external reads. Same-value intervening updates can serialize after the
other commit (the value observed is still identical).

#### Bounded resource model

`RangeLimits` defaults to 16 complete interval descriptors, 16,384
cumulative base/staged row touches, 16 MiB cumulative encoded read bytes
per transaction. Configurable maximum 64 descriptors, 65,536 row touches,
64 MiB read bytes. Repeated/overlapping reads count toward the cumulative
budget each time; staged changes are conservatively charged even when
overwriting/removing values already scanned. A too-large read, invalid
bounds, error during materialization, or exhausted budget poisons staged
transaction; no partial result or earlier staged changes commit.

Range reads materialize bounded native data through existing ordered
batch traversal (max 256 rows and 16 MiB of values per batch). User
receives an owned result, no callback under owner lock. Commit compares
only batches of the already-bounded observed old interval, plus at most
one current batch detecting the first mismatch. The same owner reservation
cap reserves `PointLimits.max_write_bytes + RangeLimits.max_read_bytes`
up front; the public legacy field `PointOwnerLimits.max_reserved_write_bytes`
caps this combined budget. Reservations release on all exits. Ordinary
point transactions reserve only their existing write budget. These are
logical resource budgets rather than precise process heap/RSS limits:
transient batches/record decoding overhead, native cache, arbitrary caller-
retained results and other owners are excluded. Physical commits serialize.

#### Verification

```sh
cargo test --locked --release --no-default-features --test mvcc_ranges -- --test-threads=2
cargo run --locked --release --no-default-features --example mvcc_ranges_bench -- 10000000
```

Tests cover real concurrent write skew/empty range phantoms, unrelated
mutations, raw and typed overlay, exact multi-batch records and u64
boundaries, aggregate admission, deterministic reference serial model,
relational schema/index behavior, constraint-preserving journaled
transactions and authenticated PITR recovery. See the evidence in
`TEST_REPORT_DISTRIBUTED.md`.

#### Remaining limits

This API is native Rust only. General expression/index predicate tracing,
savepoint-specific read tracking, broader isolation APIs, multi-process
writer concurrency, physical version reclamation/GC, portable WAL and
distributed transactions/consensus are not yet implemented. No external
production readiness or security certification claims.


---

<a id="doc-physical-pitr-archive"></a>
## Physical Pitr Archive

### Authenticated physical COW redo archive, generation and recorded-time recovery (development)

ATOM DB can opt into a persistent encrypted **physical page redo archive** for selected-generation recovery and authenticated recorded-time selection in new v2 archives. This is not a SQL/logical statement WAL, an externally trusted wall-clock PITR service, a binary replication protocol, or a replacement for the existing native encrypted commit-intent journal. The archive stores exact independent native COW pages and metadata under a separate key; a recovered branch requires neither the original database file nor its original password. Existing native ATOMENC1/ATOMENC2 formats are unchanged.

#### Rust integration and lifecycle (Unix)

Use an independently generated random 32-byte archive key, stored separately from database passwords, external storage keys, DEKs and account-management keys. Create the archive directory only once. Source DB and archive directory both remain protected and exclusively locked through the attached handle.

```rust
use atomdb::{journal::JournalDb,pitr};

fn run(db_file: &std::path::Path, archive_dir: &std::path::Path,
    archive_key: &[u8;32], source_password: &[u8]) -> atomdb::Result<()> {
    // Existing database must be opened with its native encrypted journal.
    let mut db = JournalDb::open(db_file, source_password, None)?;
    let initial = pitr::create_raw_archive(&mut db, archive_dir, archive_key)?;
    // Retain initial.to_bytes() in independently trusted monotonic storage.
    db.write(|tx| {
        tx.put(1, b"first archived value")?;
        tx.put(2, b"second archived value")?;
        Ok(())
    })?;
    let head = pitr::raw_checkpoint(&db)?;
    assert!(head.generation > initial.generation);
    // Advance independent trusted checkpoint after successful commit.
    Ok(())
}
```

For an existing archive use `pitr::open_raw_database(db_file, source_password, source_key, archive_dir, archive_key, minimum_checkpoint)`. Relational writers initialize through `RelDb::create_encrypted_journaled` / `open_encrypted_journaled` and `create_relational_archive`, then reopen exclusively through `pitr::open_relational_database` (same arguments). SQL scripts, prepared writes, and transactions on the attached handle use the same native commit integration. Retrieve a verified current head with `raw_checkpoint` or `relational_checkpoint`.

The archive creates a base from the source's actual committed generation (not necessarily zero, so older pre-base generations are not recoverable). Existing directory or output paths cannot be reused. Attachment verifies the healthy source's native record/schema integrity; reattachment additionally authenticates the entire archive chain and compares **all archived native page bytes** to the locked source's immutable committed prefix, identity and exact current/previous superblock metadata. Failed attachment poisons the selected handle; it cannot silently continue without archive protection.

After successful initialization, the source is persistently associated with its archive. A private same-directory `<database>.wal.pitr-association` marker contains the exact base checkpoint, sealed and authenticated under the source database's existing native key. The durable base must exist before no-clobber marker publication; marker-directory fsync precedes successful initialization. Dedicated open verifies the marker and complete chain while holding the source lock, compares the authenticated base checkpoint, and rechecks marker authenticity before appending every commit. Current ordinary database open and native recovery APIs refuse the marked path; diagnostic native inspection remains available. A corrupt marker is not treated as absent. The marker is not embedded in the native file format: deliberate manual deletion, rename/copy without its marker, hard-link aliases created outside the engine, and older binaries that ignore the marker are outside this guard. No automatic catch-up, auto-detach, background shipping or gap repair. If initialization dies before marker publication, its base archive may exist as an unacknowledged orphan; use a new archive directory, never overwrite existing records. After marker visibility, dedicated open validates and directory-syncs it before admission.

Source credential/KEK rewrap on ATOMENC2 is logically independent: the archive stores authenticated native pages under its separate key, not original ciphertext/envelopes. Managed DEK cutover does not currently preserve the archive attachment through its separate manager; combining them requires an explicit supported rollover protocol.

#### Recover independently from the archive

```rust
use atomdb::pitr;
fn restore(archive_dir: &std::path::Path, destination: &std::path::Path,
    key: &[u8;32], minimum: Option<pitr::PitrCheckpoint>,
    target_generation:u64, new_password:&[u8]) -> atomdb::Result<()> {
    let inspection = pitr::inspect(archive_dir, key, minimum)?;
    assert!(target_generation >= inspection.base_generation);
    let restored = pitr::recover(archive_dir, destination, target_generation,
        key, minimum, new_password, None)?;
    assert_eq!(restored.selected.generation, target_generation);
    Ok(())
}
```

Inspection authenticates the whole available chain; it refuses while another process owns the archive lock. Restore requires an explicit archived native generation, verifies **the whole available archive including later segments**, creates a new private encrypted staging file, reconstructs the exact selected and previous native headers and logical page IDs/content, syncs it, checks every reconstructed page byte against the authenticated archive, opens native metadata and runs full raw record or relational catalog/table/row/constraint/index integrity checks. Only then is the new protected file published without clobbering any destination. There is no plaintext staging file and no source modification. The destination uses fresh ATOMENC2 credentials/DEK/file identity, but native generation/page IDs, records/schema, index descriptors, FK metadata, table-name history, AUTOINCREMENT state and exact encoded values are preserved. A fresh crypto identity deliberately distinguishes a recovered branch; enroll new identity-bound AUTH3 credentials and start a separate new archive if continuing writes on it. Supply a destination path outside the archive directory.

If a later segment is damaged, recovery fails closed even when an earlier requested prefix appears valid; no silent prefix salvage. If a destination durability error occurs after no-clobber publication, the output might already exist; verify it rather than overwriting it.

#### On-disk format and authentication

Private archive directory:
- `PITR.LOCK` exclusive advisory lock.
- `base.pitr` contains all logical native pages in the committed prefix at initialization.
- Immutable `generation-NNNNNNNNNNNNNNNNNNNN.pitr` files, one for every subsequent committed COW generation, each storing only the newly appended native pages.
- Private unpublished temporary files with reserved prefix `.atom-pitr-stage-`, never authoritative (bounded at 1,024; no automatic destructive cleanup).

Each bounded 208-byte public header includes magic/version, base/delta role, authenticated recorded time (new archive format only), random archive identity, original native encrypted DB identity, random 128-bit nonce prefix, previous full segment's BLAKE2b-512 ciphertext digest, exact prior/new portable native metadata (mode, native generation, page size, root, page count, record count). Native row data are not public. Each page stream is chunked at 1 MiB, encrypted and authenticated using independent XChaCha20-Poly1305 with nonce prefix plus 64-bit chunk index; AAD binds the entire header, chunk index, size and final marker. A mandatory authenticated empty final chunk commits exact length, including empty bases or page-free transitions. The full ciphertext/header/tag digest is computed and verified. Chain verification requires contiguous generations, matching prior/new metadata, fixed archive and source identities and correct preceding exact digest. Unexpected files, malformed metadata/chunk lengths, gaps, authentication failures, replayed or substituted segments and trailing bytes reject the chain. At most 1,000,000 segments are supported per archive, including the base; fail closed on bound exhaustion rather than skip a generation. Payload streaming and readback use bounded buffers, not RAM proportional to total database size.

The public `PitrCheckpoint` contains archive identity, source DB identity, native generation and exact BLAKE2b-512 segment digest. Its fixed representation is 112 bytes via `to_bytes()` and `from_bytes()`. Parsing alone does not establish trust. Pass an independently retained minimum checkpoint to inspection, reattachment and recovery; its exact generation and authenticated digest must be present in the verified chain. A newer chain containing that ancestor is accepted; old suffix rollback or same-generation divergent branches are rejected. Advance the external checkpoint after each successful commit through independent trusted monotonic policy. No automatic external checkpoint service is provided. Without an independently advanced checkpoint, an intact earlier archived chain can still authenticate if the suffix is rolled back; do not claim adversarial rollback immunity.

#### Commit and crash ordering

For native COW mutation with an attached archive:

1. Materialize appended native pages and sync source data.
2. Publish and directory-sync the existing source native encrypted commit-intent sidecar (`.wal`), covering prior/new metadata and exact appended source ciphertext.
3. Read/authenticate newly appended **logical native pages**; encrypt an immutable archive segment under the independent archive key, sync staging, readback-authenticate its exact bytes, no-clobber publish and directory sync.
4. Only after archive durability, publish and sync the alternating native source superblock. Clear the already-committed source intent and sync its directory.
5. Then return commit success and the updated archive checkpoint.

Recovery destinations (including canonical aliases) must be outside the protected archive directory. The durable archive record is a physical redo decision. If a process/IO failure occurs after its publication but before source header acknowledgement, the operation is outcome-uncertain to the caller. The current native handle remains poisoned and source `.wal` blocks normal reopen; archive inspection/recovery can yield the intended generation to a **new** protected branch. If the process dies after publishing the source intent but before publishing the archive record, the intended transaction is not in the archive: its latest archived generation remains prior, while read-only native journal inspection may diagnose the intended source state. Native journal recovery is deliberately denied for the marked source; the archive is the authoritative recoverable redo decision. No automatic replay, source truncation/repair, or silent choice of prior/new generation. A visible valid archive segment after interrupted publication is reauthenticated and directory-synced on inspection before being considered authoritative. If a record is lost due hardware failure and the trusted external checkpoint is newer, recovery rejects.

#### Remaining limits

Physical COW page images, not logical SQL WAL. New v2 archives support authenticated system-clock observations for time selection; legacy v1 archives retain generation-only recovery. Recorded-time selection is bounded by the archived observation interval and does not guarantee an exact externally trusted commit time. Includes obsolete COW pages in base/deltas; no automatic compaction, retention/pruning, archive key rotation, online rollover across managed DEK cutover, automated synchronous replication/consensus, or external durable checkpoint service. Keep archive key and exact trusted anchor backed up securely; removing either may make recovery impossible. Large streams require disk space and the source DB lock during attachment/compare. Unix file/advisory locks and directory durability required; Windows durability and arbitrary network filesystem behavior unverified. Actual process-exit and injected publication-failure tests do not certify hardware power-loss semantics or independent production security. No claim of billion-record performance without measured tests.

Source: `src/pitr.rs` (format/crypto/chain/replay), `src/lib.rs` (COW commit hook), `src/journal.rs` (journaled raw attachment), private recovery/rotation initializers (archive-free read-only snapshots). Integration and fault tests: `tests/pitr.rs`, `pitr::tests::real_pitr_crash_and_uncertain_archive_publication_recovery`, standalone `examples/pitr_bench.rs`.

See [DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-recorded-time-pitr) for the v2 archive extension, clock semantics, compatibility, CLI, and evidence.

#### Authenticated incremental replica archive shipping

Native Unix primary archives now export bounded encrypted bundles to an
independent enrolled read-only replica archive, authenticated against exact
trusted predecessor/target checkpoints. Live trusted-local server export,
independent restore and crash-prefix resumption supported; see
[DISTRIBUTED_DETAILS.md](DISTRIBUTED_DETAILS.md#doc-replica-archive-shipping). Strict-PQ explicit network pull and independently signed-target automatic follower are implemented. Automatic separate verifying authority publication now requires native chain verification before signing; cross-host signed artifact delivery and external floor trust remain operator-controlled; this replica path alone supplies no election, replicated-log consensus or writable promotion. No full distributed production claim.


---

<a id="doc-recorded-time-pitr"></a>
## Recorded Time Pitr

### Authenticated recorded-time physical PITR (Unix, development checkpoint)

ATOM DB's native physical COW redo archive now also supports recovery selected
by an authenticated recorded Unix time in milliseconds. It is not a general
logical SQL WAL, continuously shipped backup, or an independently certified
time source.

#### Format and backwards compatibility

The encrypted native database, 112-byte external PITR checkpoint, source
association marker and 208-byte archive segment header size are unchanged.
New archives use magic `ATPITR02`. Header byte 8 is still the base/delta
role; bytes 9..16 (exclusive upper bound) contain an unsigned big-endian
56-bit Unix millisecond value (0 is invalid). Existing v1 `ATPITR01` files
require seven zero bytes there, still read/append/recover by generation,
and never acquire fictional timestamps. Every timestamp, magic and
metadata byte remains in the existing XChaCha20-Poly1305 associated data;
the authenticated final frame and whole-segment BLAKE2b-512 chained
checkpoint cover them. Mixed v1/v2 streams and authenticated timestamp
regression are rejected. Old binaries fail closed on v2 rather than
misinterpreting a new archive. No automatic migration of v1 histories.

The source is still required to have an independent archive key and
authenticated source association. To detect rollback of an entire valid
suffix, retain and advance an exact trusted checkpoint externally; time
metadata does not replace rollback anchoring.

#### Clock semantics and selection

A new v2 base has a local system-clock observation, and each actual
committing COW generation records another observation before native intent
publication. No-op transactions do not append an observation. A backward
clock observation is rejected before native intent or superblock publication.
Already-written uncommitted COW bytes may remain as normal unused tail;
the committed logical data and archive head remain unchanged. The caller
can correct the clock and retry; failed logical transactions do not silently
publish records.

The observation is not an independently trusted UTC timestamp, nor the exact
instant a durable write is acknowledged. It is the engine's pre-publication
system-clock reading, authenticated into the eventual durable archive
decision. Real clock steps forward cannot be distinguished from real elapsed
time. Operators must maintain a correct, trusted clock.

Select the latest native generation whose recorded milliseconds are less
than or equal to the requested target; equal millisecond ties choose the
latest generation. The requested time must be within the authenticated
base-through-head observation interval. In particular, the engine does
not invent an earlier history, claim coverage beyond the latest authenticated
observation, or approximate a legacy v1 archive with filesystem timestamps.
The whole available chain, including later segments, is authenticated before
returning a selected checkpoint or publishing a recovered destination.
Recovery holds the same archive lock across time selection and exact
selected-generation restore and verifies native data, schema and indexes
as before. No in-place rewrite or unencrypted staging.

#### CLI

Construct an archive with normal `pitr-init` or `rel-pitr-init` on a
journal-enabled encrypted source. New archives are v2 by default.

```sh
atomdb pitr-inspect ARCHIVE KEY_FILE TRUSTED_MINIMUM
atomdb pitr-select-time ARCHIVE KEY_FILE UNIX_MILLISECONDS TRUSTED_MINIMUM
atomdb --encrypted DEST_PASSWORD_FILE pitr-recover-time ARCHIVE KEY_FILE UNIX_MILLISECONDS NEW.atomdb TRUSTED_MINIMUM
```

The output identifies the selected native generation, its recorded time
and the archive head observation. Use the separate trusted checkpoint
file retained from a verified archive commit, not an untrusted time or
checkpoint supplied alongside a file. `pitr-recover` still supports
explicit generation selection for both versions.

#### Native Rust

```rust
use atomdb::pitr;
fn restore_time(archive: &std::path::Path, output: &std::path::Path,
    archive_key: &[u8;32], minimum: pitr::PitrCheckpoint,
    target_ms: u64, output_password: &[u8]) -> atomdb::Result<()> {
    let report = pitr::recover_recorded_time(archive, output, target_ms,
        archive_key, Some(minimum), output_password, None)?;
    assert!(report.selected_recorded_ms.is_some());
    Ok(())
}
```

See actual CLI integration `tools/qa/pitr_cli_e2e.py` and cross-version
binary fixture `tools/qa/pitr_time_legacy_e2e.py`. For a reproducible
exact-data benchmark use `cargo run --release --example pitr_time_bench -- 1000000`.
The benchmark restores the pre-update and current states by recorded time,
then checks every value and record count.

#### Remaining gates

No automatic in-place replay or source mutation; no independent external
time authority, automatic checkpoint advancement, archive retention, online
rotation/rollover, distributed archive shipping, Windows directory durability,
or global transaction clock. Source marker cannot protect against a hostile
OS owner ignoring or deleting sidecar. Hardware power-loss validation,
logical WAL and full MVCC/version reclamation, replication/consensus, broader
language SDK time API bindings and all-platform runtime remain incomplete.


---

<a id="doc-replica-archive-shipping"></a>
## Replica Archive Shipping

### Authenticated, incremental physical archive replica shipping (Unix)

ATOM DB can now ship immutable encrypted native PITR archive segments
from a live or closed primary and restore a separate replica without the
primary database file/password. This is **asynchronous physical archive replication**, including an explicit authenticated network pull and automatic independently signed-target follower. It is not autonomous continuous primary-side publication, leader election, quorum acknowledgement, read replica query
server, automatic failover, multi-primary or distributed consensus.

#### Usage and trust

The primary is an ordinary journaled encrypted ATOM DB with attached
PITR archive. The transport bundle contains exact ciphertext segment
files, never database/archive passwords or decrypted pages. The recipient
receives the archive key and exact trusted previous/target checkpoint
files through independent authorized secure channels. Do not trust pins
merely because supplied alongside a bundle. Transport the bundle via an
authenticated channel or as a file; the exact terminal pin and segment
AEAD verify content regardless of file transport. The archive key must
be separately protected. Possession grants access to historical data;
no claim of protection from a hostile administrator holding key material.
Every generation in a package is contiguous and independently verified.

A historical exact checkpoint can be selected on the source after
authenticating the complete currently available source chain against an
independently retained minimum:
```sh
atomdb pitr-checkpoint-at PRIMARY_ARCHIVE ARCHIVE_KEY TRUSTED_MINIMUM GENERATION NEW_CHECKPOINT
```

Bootstrap an independent follower and later send only an incremental suffix:
```sh
# Initial archive. '-' means no previous replica head.
atomdb pitr-export-bundle PRIMARY_ARCHIVE ARCHIVE_KEY - TARGET_CP BOOTSTRAP.bundle MAX_BYTES
atomdb pitr-import-bundle NEW_REPLICA_ARCHIVE ARCHIVE_KEY - TARGET_CP BOOTSTRAP.bundle MAX_BYTES

# Later, exact previous head and independently obtained newer primary pin.
atomdb pitr-export-bundle PRIMARY_ARCHIVE ARCHIVE_KEY PREVIOUS_CP NEXT_CP DELTA.bundle MAX_BYTES
atomdb pitr-import-bundle REPLICA_ARCHIVE ARCHIVE_KEY PREVIOUS_CP NEXT_CP DELTA.bundle MAX_BYTES

atomdb pitr-inspect REPLICA_ARCHIVE ARCHIVE_KEY NEXT_CP
atomdb --encrypted NEW_DB_PASSWORD pitr-recover REPLICA_ARCHIVE ARCHIVE_KEY GENERATION recovered.atomdb NEXT_CP
```

A bundle may contain at most 256 segments and the caller's explicit total
byte budget (max 1 TiB, checked 64-bit arithmetic). Large histories can
be exported in contiguous smaller segments using exact historical
checkpoints. The bootstrap must contain a base segment; incremental
packages must begin immediately after the exact independently pinned
current head. Replay, downgrade, gaps, same-generation forks, rollbacks,
mismatched source identities and trailing bytes are denied. No implicit
replacement or fallback to another primary.

#### Live primary export

Rust APIs: `pitr::export_raw_archive_bundle`,
`pitr::export_relational_archive_bundle` and
`SharedRelDb::export_pitr_bundle`. Historical pin methods
`raw_archive_checkpoint_at`, `relational_archive_checkpoint_at` and
`SharedRelDb::pitr_checkpoint_at` verify the exact active head before
selecting a generation. `export_archive_bundle` is for an unlocked archive.
The shared relational owner serializes export with writes; a long export
can pause writes, so use bounded packages and schedule appropriately.

A strict-PQ relational server with existing `--pitr-checkpoint-stdin`
can be controlled by its trusted local operator (tab-delimited lines,
not a remote network management protocol):
```text
pitr-checkpoint-at<TAB>GENERATION<TAB>NEW_CHECKPOINT
pitr-export-bundle<TAB>PREVIOUS_CP_OR_-<TAB>TARGET_CP<TAB>NEW_BUNDLE<TAB>MAX_BYTES
```
The process reports verified generation/segment/byte totals. Operator
then transfers the file to the independent follower host and invokes the
import command. For actual server use see `tools/qa/pitr_server_e2e.py`.

#### Strict PQ remote pull (explicit opt-in, Unix)

On the existing journaled relational PITR primary, add the following
flags to the strict-PQ AUTH3 server invocation:

```sh
mkdir -m 700 private-pull-spool
# In addition to --rel-journal, --pitr-archive-dir, --pitr-key-file,
# --pitr-minimum-file, --require-owner-keys and --strict-pq-certs:
# --replica-pull AUTH3_ADMIN private-pull-spool MAX_BYTES
```

The named existing full-access AUTH3 admin alone is permitted, not other
admins or table-scoped readers/writers. A normal listener has no pull
permission. The explicit constructor `Server::bind_relational_replica`
builds strict ML-DSA-65 X.509 TLS and requires the native attached archive.
Obtain the exact previous/target checkpoint files, DB identity, TLS CA
and the BLAKE2b-512 digest of the leaf's DER bytes via independent trusted
channels. The recipient keeps its own password, account signing private
key and archive decryption key local. Pull and apply from the follower:

```sh
atomdb-server --strict-pq-certs --key-login DB_ID PRIVATE_DER \
  client-pitr-pull HOST:PORT HOST CA_PEM AUTH3_ADMIN PASSWORD_FILE \
  TLS_LEAF_BLAKE2B512_HEX PREVIOUS_CP_OR_- TARGET_CP REPLICA_ARCHIVE ARCHIVE_KEY_FILE MAX_BYTES
```

`ReplicaClient::connect` enforces CA/hostname, hybrid X25519MLKEM768,
AES-256-GCM, ML-DSA-65 certificate signatures and handshake, independently
pinned leaf **before** the application password, then database-bound
AUTH3 proof. `ReplicaClient::pull` consumes the connection and only
publishes authenticated, exact contiguous native archive segments using
the existing independent pin and no-clobber importer. The archive key
never travels to the primary as part of pull.

Protocol extension: BEGIN (24) carries explicit u64 BE max bytes, prior
flag and two exact 112-byte checkpoint slots. Reply is the u64 BE total.
NEXT (25) carries expected u64 BE offset and returns the same offset
and up to 128 KiB of ciphertext; sequential offsets, bounded client
reply size, exact final length. CANCEL (26) drops staging. Per server,
one active bounded spool; a private empty operator directory is required
and exclusively reserved using PULL.LOCK. An unrelated command,
disconnect, invalid offset, cancel, reload invalidation or end drops the
private spool. The 900-second transfer lifetime is checked before/after
staging and at chunk admission, plus existing per-I/O timeout.
Each chunk crosses the existing AUTH3 epoch admission gate; a completed
revocation prevents any subsequent old-session request. A request already
admitted may drain before reload acknowledgement. A verified full bundle
already downloaded cannot be revoked retroactively.

A process crash can leave encrypted spool/reservation files; startup
refuses a nonempty spool rather than deleting them. Operators must
inspect and explicitly remove abandoned staging or configure a new
private empty spool. Export still serializes with primary writes and
authenticates the full current archive before staging; this is not a
nonblocking background replication daemon. Pull is relational Unix only;
raw partition routing stays separate. The named account is a full admin,
not a least-privilege separate replica role. Local certificate/pin/account
and independent checkpoint distribution remain operator responsibilities.
No autonomous continuous replication, quorum commit, promotion, leader
election, distributed transactions or WAN throughput guarantee.

Working separate-process example: `tools/qa/replica_pull_e2e.py`.
Reproducible loopback benchmark: `examples/replica_pull_bench.rs`
(RECORDS TEMP_PARENT ROOT_PEM LEAF_PEM LEAF_KEY).

#### Independently signed automatic follower (Unix, strict PQ)

This extends the explicit remote pull above with a local bounded watch of
immutable, independently signed checkpoint manifests. It is asynchronous
follower advancement, not leader election, quorum acknowledgement,
automatic promotion or multi-primary. Manual independent signing remains supported; the separate verifying authority below can now automate publication.

On an independent trusted authority device, retain the exact checkpoint
selected by the authorized native primary operator, an independently
created nonzero 16-byte policy ID (32 hexadecimal digits), and a separate
ML-DSA-65 private key. Never give this key to the database login account or
the primary service. Pin the matching authority public key, policy ID,
exact trusted minimum checkpoint, DB identity, TLS CA/hostname and leaf
BLAKE2b-512 digest on the follower through independently trusted channels.
The authority signs exact trusted checkpoint bytes, not primary data or
an unauthenticated self-reported remote head.

```sh
# Authority side; the directory must already exist and be private.
atomdb-server key-public AUTHORITY_PRIVATE_DER NEW_AUTHORITY_PUBLIC
atomdb-server pitr-sign-target AUTHORITY_PRIVATE_DER POLICY_HEX TRUSTED_CHECKPOINT PRIVATE_MANIFEST_DIR

# Follower has already bootstrapped its enrolled replica using the explicit
# independently pinned pull (or authenticated native bundle import).
atomdb-server --strict-pq-certs --key-login DB_ID LOGIN_PRIVATE_DER \
  client-pitr-follow HOST:PORT HOST CA_PEM AUTH3_ADMIN PASSWORD_FILE \
  TLS_LEAF_BLAKE2B512_HEX POLICY_HEX AUTHORITY_PUBLIC TRUSTED_FLOOR \
  PRIVATE_MANIFEST_DIR ENROLLED_REPLICA ARCHIVE_KEY_FILE MAX_BYTES POLL_SECONDS MAX_POLLS
```

Use a private manifest directory separate from the archive; transport signed
manifests from the authority by an authorized local delivery mechanism,
publishing each atomically/no-clobber. `MAX_POLLS=0` explicitly requests
continuous watch; otherwise the process checks a bounded number of times
(1–1,000,000). Poll interval 1–3600 seconds; idle polls do not authenticate
or contact the primary. CLI logs readiness, actual applied generations
and bounded retry count; a reported idle head is the last verified head,
not a fresh disk read. Stop a continuous watcher using normal process
supervision. No primary endpoint or arbitrary paths come from the signed
manifest itself.

The signed artifact is exactly `ATPRPIN1` (8), policy ID (16), exact
112-byte native PITR checkpoint, and a 3309-byte ML-DSA-65 signature under
a dedicated replica-checkpoint domain, distinct from login, topology and
snapshot signatures. Canonical filename
`generation-{generation:020}.pin`; at most 1024 entries including staging,
private regular guarded files with a single link, strict length/no trailing
bytes. The signer refuses to overwrite any generation or overfill the
directory. Atomic staging is not trusted; an interrupted or temporarily
linked publication triggers bounded retry, then explicit operator review
if unresolved. Authenticated historical pins are checked in one streamed,
locked native archive scan if changed, rather than independently re-reading
the archive for each pin. A conflicting historical pin, stale pin below
the configured floor, wrong policy/archive/DB/signature, same-generation
equivocation, missing role marker or missing signed bridge fails closed.

The native follower retains exact last verified head and a bounded map
of observed unapplied signed pins, chooses the newest signed target
within the existing 256-segment transport limit, and authenticates the
replica against its last head before pull. All observed signed intermediate
checkpoints in the chosen suffix are verified by the native importer
**before any segment becomes authoritative**, in addition to terminal
pin/chain authentication. A completed transfer advances only to the
signed target. If an I/O interruption left a native verified contiguous
prefix, inspect against the prior trusted head and resume from that exact
prefix; only explicit transient I/O categories get up to three consecutive
retry attempts. Cryptographic failures, revocation, policy errors and
unexpected archive changes stop rather than silently downgrade. No new
manifest can bypass the existing AUTH3 session gate or the strict PQ
certificate and independent leaf pin. The authority key must differ
from the AUTH3 client signing key.

The persisted native replica plus independently retained floor are the
restart trust base. A malicious filesystem owner able to roll back both
the archive and independent trust material is outside this model; advance
the trusted floor externally as appropriate. Never use old manifests
below a newly advanced floor in the active policy directory. Rotation of
manifest directories/floor, signed bridge checkpoints at least every 256
commits, explicit total bundle byte budget and independent authority
publication remain operator responsibilities in manual signing mode (the separate automatic authority below automates bounded bridge selection and publication). Do not delete historical
pins or abandon stage files automatically. This is not a replication
consensus protocol or certificate/key-revocation authority.

Working interfaces: `pq_identity::OwnerSigningKey::sign_replica_target`,
`verify_replica_target`, `pitr::inspect_replica`,
`server::publish_replica_target`, `ReplicaFollowPolicy`, and
`ReplicaFollower::step` (native Rust). Actual process test
`tools/qa/replica_follow_e2e.py` and focused `tests/replica_follow.rs`.

#### Bundle / replica format and validation

No native .atomdb version, header, COW page, checkpoint or existing archive
segment format is changed. Transfer format `ATPSHIP1` has fixed 256-byte
header: magic (8), predecessor flag (1) and reserved zeros (7), segment
count (u64 BE), first generation (u64 BE), predecessor checkpoint (112,
or all zeros if bootstrap), terminal checkpoint (112). Followed by exactly
count frames: u64 BE byte length and the full existing ATPITR01/02
encrypted segment bytes. Header fields are bounded, canonical and
compared to externally supplied trusted pins; segment contents, identities,
metadata, exact prior digest chain, frame lengths and terminal digest are
cryptographically authenticated. The outer header is not separately
authenticated by a new cryptographic primitive; changing it cannot
change the independently pinned and fully authenticated chain.
Both old and new archive versions can be shipped; mixed versions within
a stream are rejected by normal archive validation.

The recipient uses a private real directory with exclusive archive lock.
For a bootstrap it enrolls a special authenticated role marker named
`REPLICA.MARKER` before publishing the base. The marker contains
`ATREPL01`, a fresh random 192-bit nonce, the exact archive base
checkpoint and an authenticated empty XChaCha20-Poly1305 tag over the
complete preceding header. It is bound to the independent archive key,
base generation and native database/archive identity, private
single-link, no-clobber, and directory-synced. Existing primary archives
cannot be treated as replica destinations. Ordinary primary writer
attachment explicitly denies marked replicas, including when an operator
holds source credentials. Inspection and recovery verify the marker
against the real base. Old archive readers fail closed on the new marker
file. A hostile OS owner able to remove the marker or replace binaries
is outside this sidecar protection; do not claim malicious-operator
or filesystem rollback immunity. Rotation and backup semantics of the
existing primary and replica are unchanged.

Source export authenticates the whole available chain, exact selected
target and previous pin, checks copy digest while streaming, and seals
a new output with no-clobber + fsync. Incoming ciphertext is streamed in
1 MiB buffer into private staged per-segment files, checked lengths and
AEAD, cross-segment transitions and final independently pinned digest.
The entire incoming suffix is verified before publishing any authoritative
segment (the new private directory/lock and staging may exist on failure).
Never overwrite an existing bundle/segment. Publication is immutable,
no-clobber and directory-synced segment by segment; final archive
inspection authenticates the complete new head.

#### Automatic independently verifying authority (Unix, strict PQ)

The source's existing opt-in `--replica-pull` named full AUTH3 admin also
accepts the bounded DISCOVER request (frame 27). It supplies the caller's
exact predecessor, and the source under the native owner lock checks it
against the authenticated current/historical checkpoint and returns either
the same head, the latest committed head, or an exact 256-segment bridge.
Malformed requests, identity/fork/rollback mismatches, unauthorized
accounts, and discovery while a transfer is active are rejected; the
latter cancels that spool. No source authority private key is involved.

The separate authority device must already have its **own** enrolled
verification archive bootstrapped with the independently trusted floor.
Use the same archive authentication key locally on that device (it is
never transmitted by the protocol), an independently provisioned TLS CA,
hostname, leaf pin and database identity, a separate AUTH3 login signing
key, and a private authority signing key distinct from login. This is
not the follower's archive and not the primary's live archive. Provision
the authority public key and trusted floor to each follower independently.
The authority private key must not be copied to the source or followers.
The source and authority may be operated on different hosts; the verified
process tests use separate processes on one Linux host.

```sh
# Trusted bootstrap of the authority's private verification archive:
atomdb-server --strict-pq-certs --key-login DB_ID LOGIN_PRIVATE_DER \
  client-pitr-pull HOST:PORT HOST CA_PEM AUTH3_ADMIN PASSWORD_FILE \
  TLS_LEAF_BLAKE2B512_HEX - TRUSTED_FLOOR AUTHORITY_ARCHIVE ARCHIVE_KEY_FILE MAX_BYTES

# Authority only; signed manifest directory already exists and is private.
atomdb-server --strict-pq-certs --key-login DB_ID LOGIN_PRIVATE_DER \
  client-pitr-authority HOST:PORT HOST CA_PEM AUTH3_ADMIN PASSWORD_FILE \
  TLS_LEAF_BLAKE2B512_HEX POLICY_HEX AUTHORITY_PRIVATE_DER TRUSTED_FLOOR \
  PRIVATE_MANIFEST_DIR AUTHORITY_ARCHIVE ARCHIVE_KEY_FILE MAX_BYTES POLL_SECONDS MAX_POLLS
```

The authority authenticates its own complete archive and existing signed
history at open; each discovered candidate is **not** a trusted pin.
Before accepting advancement it checks the prior exact local head,
downloads the bounded encrypted suffix over strict PQ TLS, verifies the
native archive authentication chain and exact proposed terminal checkpoint
with its local key, and rechecks the full resulting authenticated archive
and historical pins before atomically signing/publishing the target.
Idle polls report last signed head and discover state without repeatedly
scanning the full local archive. A changed external manifest history, or
external archive advancement detected before transfer, fails closed.
The authority automatically publishes an already authenticated local prefix
left durable but unsigned by interruption, at restart or after a transient
failure; this must remain within the existing signed bridge bound. It
never overwrites signed manifests or signs an unauthenticated remote head.
A busy source spool is retryable only for the explicit empty BUSY response
to BEGIN, before any transfer begins. Other format, authentication,
revocation, and integrity failures stop. Bounded transient I/O gets at most
three consecutive retries. Poll interval 15–3600 seconds (default server
AUTH3 rate gate is 5 attempts/minute; choose a longer interval if many
clients share an IP); 0 polls continuous, otherwise max 1,000,000.
Manifest directory retains 1024 entries maximum, no automatic pruning.

This is verified native physical replication with a trusted signer and
independent archive copy, not proof of a malicious authorized primary's
logical correctness. An attacker with the native archive authentication
key can forge a new branch; external trust anchors and key custody remain
required, and independently retained floors must be advanced by the
operator. No distributed quorum, automatic promotion, partition
rebalancing, self-authorized node enrolment, or automatic cross-host
delivery of signed artifacts is implied. Securely deliver the immutable
signed manifest files to each follower (or mount a separately authorized
private shared directory); do not grant the source control of the signer
or its verification archive. No network or data-size benchmark is
claimed for this new control path.

#### Crash and resumption

A process/IO failure after authenticated marker publication or during
segment publication can leave a private empty enrolled directory or a
valid contiguous prefix. It cannot silently acknowledge an unverified
tail. If base is absent, retry the exact same bootstrap; existing marker
must match authenticated base. If base is visible, authenticate the
available prefix with `pitr-inspect` against at least the last independent
trusted pin; retain the exact verified head separately and request the
remaining suffix from that checkpoint. Never replay over or delete
committed replica segments. A malformed package prior to publishing
never changes authoritative history. Unpublished crash-stage files are
bounded and remain visible for explicit operator review; do not delete
data or automatically use them as authoritative. If a trusted newer
minimum is not present, verification refuses rather than hiding rollback.

#### Evidence and production gates

See `TEST_REPORT_DISTRIBUTED.md` for real tests, native CLI
and strict-PQ server process integration, and 10M exact replica restore.
No claim of tested multi-host WAN transport, autonomous cross-host signed manifest delivery,
online follower reading, promotion, synchronous RPO-zero guarantees,
quorum consensus, authenticated leader election, multi-shard transaction
protocol, Windows directory durability or hardware power-loss certification.


---

<a id="doc-signed-static-topology"></a>
## Signed Static Topology

### Signed static native raw partition ownership (experimental)

The existing raw Rust router has an opt-in, authenticated static RF=1
topology. This is not replication, quorum consensus, dynamic membership,
leader election, sharded relational SQL, distributed transactions, online
migration, failover or automatic rebalancing. No change to the native data
file format or package version is made.

#### Trust and file format

`src/topology.rs` defines a canonical binary `ATOTOP01` artifact:
8-byte magic, 32-byte nonzero cluster identifier, big-endian u64 nonzero
epoch and u32 partition count (1–1024), followed by sorted 96-byte partition
assignments (inclusive u64 first/last key, 16-byte nonzero unique native
database identity, 64-byte unique BLAKE2b-512 DER TLS leaf digest).
Assignments must cover the entire unsigned keyspace exactly, including
u64::MAX. An ML-DSA-65 signature covers the canonical body under the
distinct topology signature domain in `src/pq_identity.rs`.
Operators independently configure the topology authority public key,
cluster, epoch, and exact signed-artifact BLAKE2b-512 digest. The digest
must not be accepted merely because it came with the untrusted manifest.
This prevents a signed same-epoch fork from replacing the specifically
pinned artifact; there is no dynamic consensus or automatic epoch update.

On Unix, `topology-enroll` requires exclusive native access to a private
single-link encrypted raw database, confirms its actual authenticated
native identity and proves there are no existing out-of-range records.
Enrollment does not rewrite database bytes. It publishes a private,
authenticated permanent sidecar named `<canonical-db>.wal.shard-association`
using the native DEK's authenticated journal framing, a fresh nonce,
readback verification, non-overwriting publication and directory sync.
Ordinary current native opens and recovery/rotation paths refuse an
associated source. No automatic detach, reassign or compatible PITR or
managed-DEK combination exists yet. Do not delete, move, rename or copy
the association independently of the source. A hostile OS owner who
deletes/moves files, changes binaries, or controls the database key is
outside this guard's threat model. Older releases do not honor this new
sidecar. This is not immutable-storage enforcement or remote attestation.
A filesystem rollback of the source is not prevented by the sidecar;
it binds ownership, not the latest data generation.

`Server::bind_partition` owns the only opened native handle and requires
strict PQ certificate policy and AUTH3 account keys pinned to its native
identity. It checks the exact leaf pin from the loaded TLS certificate,
and rejects out-of-range GET/PUT/DELETE before storage or write intent.
After authentication, `TOPOLOGY_BINDING` returns a public self-report of
the exact configured cluster/epoch/digest/assignment. The signed router
requires exact match before CRUD; a standalone endpoint with matching
certificate and identity but no enrollment cannot serve a signed route.
The ordinary legacy router remains available for old deployments.
The authenticated peer's report is not independent proof of its software.

#### Real CLI integration

Build the Rust CLI, server, and client example:

```sh
cargo build --locked --release --features server-pq --bins --example distributed_client
```

Provision separate encrypted raw DBs, independent per-node account key
material, and strict ML-DSA-65 TLS cert chains. See
`tools/qa/topology_cli_e2e.py` for complete disposable loopback provisioning.

Prepare a text map (one space-separated line per partition):
`FIRST LAST DATABASE_ID_HEX LEAF_DER_BLAKE2B512_HEX`.
The IDs come from `atomdb-server identity-raw DB PW_FILE` **before**
enrollment. Generate an independent authority key; keep its private key
offline with restrictive permissions.

```sh
atomdb-server topology-sign authority.der "$CLUSTER" 1 assignments.txt topology.bin
atomdb-server topology-enroll left.atomdb left.pw topology.bin authority.pub "$CLUSTER" 1 "$DIGEST"
atomdb-server topology-inspect left.atomdb left.pw topology.bin authority.pub "$CLUSTER" 1 "$DIGEST"
atomdb-server serve left.atomdb left.pw left.users left.pem left.key left.audit 127.0.0.1:7040 --strict-pq-certs --require-owner-keys --partition-topology topology.bin authority.pub "$CLUSTER" 1 "$DIGEST"
```

Repeat enrollment and serve for each node (with its own certificate/account).
Use the exact independently saved digest emitted by topology-sign.
The Rust example accepts an optional prefix before its existing arguments:

```sh
distributed_client --signed-topology topology.bin authority.pub "$CLUSTER" 1 "$DIGEST" 9 left.conf right.conf put 9 value.bin
distributed_client --signed-topology topology.bin authority.pub "$CLUSTER" 1 "$DIGEST" 9 left.conf right.conf get 9
```

For arbitrary partition count, use `Topology`, `VerifiedTopology::verify`,
`ShardMap::new` and `Router::new_with_topology` in Rust, keeping explicit
per-shard credentials and local CA/address config. Existing raw client
operation semantics apply: no fallback, no mutation retry after an
uncertain response, and no cross-partition transaction.

#### Verification and hardening gates

`cargo test --locked --release --features server-pq --test topology -- --test-threads=1`
exercises canonical independent pins, invalid maps, tamper, wrong identity,
out-of-range existing rows, durable association, strict real TLS clients,
direct bypass denial, routed Unicode/binary data, restart, and rejection
of a correctly authenticated but unenrolled standalone server.
The CLI fixture is a separate integration exercise.
Current association creation uses atomic publication. A subsequent
release-mode process-abort fixture verified three boundaries (before marker
publication, after visibility, after directory sync), source byte equality,
ordinary-open rejection after publication, dedicated verification and safe
retry before publication. Hardware power-loss and filesystem-specific
durability remain unverified. Windows and Android ownership
runtime are not yet implemented; the portable topology verifier is
feature-gated, and protecting sidecar files on each platform remains work.
Replication, distributed recovery, consensus and distributed transactions
remain future dependencies. Not a production-ready distributed DB.


---

<a id="doc-snapshot-isolation"></a>
## Snapshot Isolation

### In-process shared COW snapshot isolation (ATOM DB 0.4.0)

Real independent raw/relational storage snapshot API. No format change or
new storage engine. Existing copy-on-write commit preserves pages from
every already committed root; immutable snapshots capture the committed
catalog/root, generation and page boundary, not a whole in-memory database.

#### Rust API

    use atomdb::{Db, snapshot::SharedDb};
    let db = SharedDb::new(Db::create("new.atomdb", 4096)?)?;
    db.put(1, b"before")?;
    let snapshot = db.snapshot()?;
    db.write(|tx| { tx.put(1, b"after")?; Ok(()) })?;
    assert_eq!(snapshot.get(1)?.unwrap(), b"before");
    assert_eq!(db.get(1)?.unwrap(), b"after");

SharedDb consumes Db and owns Arc<Mutex<Db>>. SharedRelDb consumes RelDb.
Clone the owner to share among threads. Snapshot captures metadata at an
already committed generation, clones an Arc to keep the exclusive OS lock
and backing alive until all owners/snapshots are dropped. No writable
replacement of the underlying file while snapshots live. Old values remain
visible following subsequent writes/deletes; relational snapshot captures
catalog/schema/secondary index metadata and values. Raw full u64 keys
retained. Healthy source headers required, fail on poisoned/invalid state.

- SharedDb.write closure receives one existing Tx, serializes writer through
  commit. Successful closure commits; error drops transaction (rollback).
  Writer can read own uncommitted changes via Tx APIs. Concurrent calls from
  separate threads serialize, so read-modify-write within a transaction does
  not lose updates. No uncommitted writes published to snapshots.
- SharedRelDb.write receives RelTx. SharedRelDb.sql and prepared use existing
  atomic SQL scripts and typed parameter statements under exclusive mutex.
  Callback error before transaction resolution cancels; final commit/rollback
  notification outcome ignored because already resolved. Do not wait for
  another shared-store operation during callbacks under lock.
- RawSnapshot.get and RelSnapshot.get are repeatable reads of captured root.
  RawSnapshot.scan and RelSnapshot.scan use bounded batches (<=256 rows and
  <=16 MiB total raw value bytes per batch; core may temporarily allocate
  one additional value plus bounded traversal/cache). User callbacks run
  after releasing owner lock, so another thread or callback itself can
  commit without blocking the remaining old rows. No unbounded result list.
  Each subsequent batch seeks strictly past prior last ID, handles u64::MAX
  without wrapping, false callback cooperatively stops. Each reader owns
  its bounded batch; no global aggregate memory quota yet.
- RelSnapshot.lookup_unique, scan_posting_range and scan_text_eq use captured
  table, catalog and index roots. Existing numeric and text equality semantics
  apply. Indexed scan is bounded streaming but callback holds the owner lock
  for that operation (writer will wait). Unlike table/raw scan, these callbacks
  cannot interleave writers; do not re-enter shared stores in them.
- Lock-held callback reentry is rejected on current thread, including another
  SharedDb/SharedRelDb, to prevent self/cross-owner lock-cycle deadlocks.
  Across threads, operations serialize by mutex. Panicked writer poisons
  owner; fail closed, drop all clones and reopen previous durable state.
- Anchor capture/verify exposed as serialized per-call operations. They do not
  provide automatic cross-system external trust advance; application must
  coordinate policy so no other writer can intervene while trusted checkpoint
  being advanced. See SECURITY_DETAILS.md.

#### Guarantees and limitations

This implements in-process immutable read snapshots across serialized
committed writer transactions, with actual concurrent client threads and
writer interleaving during batched scans. It does NOT claim simultaneous
physical file I/O, lock-free readers, independent parallel writers,
multi-process shared reads, general SQL MVCC transaction manager or a
network/distributed isolation protocol. Existing file handle and physical
cache/I/O are mutex serialized; long operations may hold the lock.
A read-only snapshot is not an independently writable transaction; no
write-skew conflict detection is needed because write closures serialize.

Already committed pages never reused in place in the current COW format.
Retention is lightweight metadata plus owning Arc; old pages stay in file
even after snapshot drop. No background reclamation, oldest-reader horizon
tracking, vacuum or online in-place compaction in this slice. Existing
non-destructive copy-compaction creates independent file and is not made
available through SharedDb wrappers. Reopening original database releases
lock only after all Arc owners drop. No long-lived snapshot restart after
process exit; only current committed state or explicit existing recovery
mechanism persists. No new WAL, savepoints, deadlock detector, full SQL
isolation levels, native ABI/Dart/JNI snapshot API or server.

See TEST_REPORT_DISTRIBUTED.md for actual threaded tests and synthetic
encrypted benchmark with old/new exact values.

## Authenticated raw-batch membership and quorum-only native application

The independently signed `ATELECT2` membership artifact selects a strict
canonical raw PUT/DELETE payload policy. V1 `ATELECT1` remains byte-compatible
for opaque encrypted log entries and is not native-applicable. The exact
independently pinned membership signature and magic prevent policy downgrade.
Raw membership starts at empty native log genesis. The elected proposer and
every follower validate the raw batch before accepting it, including on
authenticated journal replay; a valid signature alone does not bypass the
payload format.

On Unix with `pq-identity` (or `server-pq`), use
`atomdb::replicated_apply::{Mutation, encode_batch, ReplicatedRawDb}`.
Raw batches are bounded at 4096 strictly ascending unique nonzero u64 keys
and 1 MiB total bytes. PUT is deterministic upsert, DELETE is deterministic
idempotent deletion. All mutations and the exact applied term/index/digest
are published in a single native COW commit in a dedicated encrypted mode-3
file. Key 0 is reserved for the authenticated membership/node marker. Normal
raw/relational API opens and prior-engine writes fail closed; this is a
narrow native writer fence, not a writable leader lease. Access requires
an exclusive authenticated ElectionNode and exact committed prefix; no
ordinary mutable Db handle is exposed.

Create a fresh raw-policy membership using `membership-sign-raw` with the
same arguments as `membership-sign`. Enable log at empty genesis on every
node, elect, and replicate using encoded raw batches. For each stopped node
with its independently trusted floor, use:

```text
atomdb-election node-raw-create COMMON OLD_FLOOR DB PASSWORD_FILE KEY_FILE_OR_NONE PAGE_SIZE
atomdb-election node-raw-apply COMMON OLD_FLOOR DB PASSWORD_FILE KEY_FILE_OR_NONE MAX_ENTRIES
atomdb-election node-raw-check COMMON OLD_FLOOR DB PASSWORD_FILE KEY_FILE_OR_NONE KEY EXPECTED_FILE_OR_ABSENT
```

Password and optional 32-byte external key are protected input files; use
literal `none` for no external key and `absent` for expected missing record.
Apply is bounded at 4096 entries per invocation and never overwrites a
different file. Actual durable applied and committed indices are distinct.
Restart reads the exact stored marker, verifies it against the authenticated
log, and applies only its next committed successor. If a native encrypted
header is torn, ordinary open remains fail-closed; replay the authenticated
complete committed log into a new replica file, retaining the damaged source.
No arbitrary historical-log transfer, online automatic native application,
SQL write protocol, general leader lease, native mode-3 rotation/backup/
compaction/PITR, or hardware power-loss certification yet.

## Exact committed historical catch-up and older accepted suffix repair

A node that retained a majority proof for a particular committed index can
retrieve its exact original signed election/entry and proof from the
authenticated encrypted journal using `ElectionNode::committed_artifact`.
Another node can install that one verified exact committed successor via
`install_committed_entry`, atomically publishing the entry, proof and
updated committed position as one encrypted immutable historical event.
A previously accepted matching entry keeps its identity. A newer local term
and durable vote are preserved when installing older *committed* history;
a current-term write lease is not created.

If the local accepted suffix is divergent, replacement is permitted only
for the exact successor to the identical local committed prefix, with a
distinct majority commit proof in a term strictly higher than **every**
discarded accepted entry, and no committed proof in that suffix. Logical
entry lookup changes; all original authenticated journal records and old
external floor history remain immutable. Same/newer-term conflicts and
committed-prefix conflicts fail closed. No arbitrary truncation or
unproved replacement is available.

Trusted operator push via existing strict-PQ listener:

```text
catchup<TAB>PEER_NODE_HEX<TAB>START_INDEX<TAB>MAX_COUNT
```

Maximum 64 sequential exact historical entries per command. Independent
peer leaf pin before payload, bounded encrypted TLS frame, exact
node-specific signed commit receipt only after native journal and separate
floor persistence. The source can be a committed follower; no current
leader or write authorization is necessary to transfer proven data.
Report confirmed receipts and next index, retry first unconfirmed index.
Missing predecessor or missing exact retained per-index proof fails closed.
An older API may commit a prefix using only a later exact proof; this
exact-index catch-up does not fill that proof gap. Native raw mode 3 can
apply the recovered committed prefix through its existing quorum-only API.
Automatic peer discovery, background catch-up, inherited prior-term
uncommitted leader-tail resolution, heartbeat, online native apply,
distributed SQL writable promotion and general failover remain separate.

## မြန်မာလို အနှစ်ချုပ်

Node များအကြား data ကို pinned strict-PQ TLS၊ signed membership၊ durable term/vote နှင့် encrypted log/majority proof ဖြင့် စီမံသည်။ Quorum မပြည့်လျှင် accepted ဖြစ်နိုင်သော်လည်း committed မဖြစ်ပါ။ Dedicated encrypted mode3 တွင် အတည်ပြုပြီးသော raw data သာ native database ထဲ ရေးနိုင်သည်။ Exact historical proof ဖြင့် commit history ကို ပြန်ပို့နိုင်ပြီး ပိုဟောင်းသည့် အတည်မပြုရသေးသော conflicting suffix ကိုသာ ပြင်ခွင့်ရှိသည်။ အတည်ပြုပြီးသား history ကို မဖျက်ပါ။ အလိုအလျောက် failover၊ heartbeat နှင့် distributed SQL အပြည့်အစုံကို မကြေညာသေးပါ။

## Online native raw application on the strict-PQ listener

A separately initialized encrypted native mode-3 raw-policy replica may be
attached to the Unix election/log listener with
`ElectionNetwork::attach_native_raw` before serving. Trusted CLI:

```text
atomdb-election node-serve-raw COMMON OLD_FLOOR ENDPOINTS ENDPOINTS_PIN TLS_CERT TLS_KEY FLOOR_DIR TIMEOUT_MS MAX_CONNECTIONS DB PASSWORD_FILE KEY_FILE_OR_NONE [--allow-remote]
```

The attached file must be outside the election and floor directories and
match the authenticated node/membership. Startup replays the verified
committed prefix before readiness, without silently regenerating a damaged
database. After each durable committed log publication and floor retention,
the native raw state machine automatically applies the next committed
entries atomically. Minority/uncommitted writes never become visible.
Historical committed catch-up/repair also advances the native marker.
The signed network commit receipt still acknowledges only the durable LOG,
not remote native application. Local status separately exposes
`native_healthy` and `native_last_verified_applied_index`; an apply/read
integrity failure blocks new local proposals and native reads, and requires
recovery without silently discarding committed data.

Trusted stdin `native-check<TAB>KEY<TAB>EXPECTED_FILE_OR_ABSENT` compares
the precise local committed/applied value and reports the captured applied
index without printing plaintext. This is not a global quorum-linearizable
read or a general user-facing SQL writer. Server owner uses their own local
files and pinned endpoints; no ATOM owner-server relay.

မြန်မာလို — raw-policy node server လည်ပတ်နေစဉ် quorum နှင့် အတည်ပြုပြီးသော
data ကို native encrypted database ထဲ အလိုအလျောက်သွင်းသည်။ Server ပြန်ဖွင့်သည့်အခါ
commit ပြီးသော်လည်း apply မလုပ်ရသေးသော data ကို အရင်ပြန်သွင်းပြီးမှ ready ဖြစ်သည်။
Local native အသုံးပြုနိုင်ခြင်းနှင့် log commit တို့ကို status တွင် သီးခြားပြသည်။
အတည်မပြုရသေးသည့် data ကို မဖတ်နိုင်ပါ။ Remote SQL transaction/leader lease
အပြည့်အစုံကို မသတ်မှတ်သေးပါ။

## မြန်မာဘာသာဖြင့် distributed၊ replication နှင့် transaction အကြောင်း အသေးစိတ်

### Distributed range routing
Raw u64 key range ကို shard များကြား မထပ်ဘဲ ခွဲပေးနိုင်သည်။ ဥပမာ A node မှ id 0–9၊ B node မှ 10–u64::MAX ကို ထိန်းနိုင်သည်။ Client သည် သက်ဆိုင်ရာ range မည်သည့် node သို့သွားရမည်ကို topology မှ ရွေးပြီး TLS endpoint ကို တိုက်ရိုက်ချိတ်သည်။ Node တစ်ခုချင်းစီသည် ကိုယ်ပိုင် native file နှင့် credential ပိုင်ရမည်။ Server-side signed topology ownership မသုံးလျှင် client-side map တစ်ခုတည်းက direct request များကို မတားနိုင်ကြောင်း သတိပြုပါ။ Range routing သည် replication/failover/transaction အပြည့်အစုံ မဟုတ်ပါ။

### Snapshot isolation
Commit ပြီး generation တစ်ခု၏ root ကို snapshot အဖြစ် စွဲထားနိုင်သဖြင့် နောက် writer commit များကြောင့် reader အဟောင်း၏ ရလဒ် မပြောင်းပါ။ Writer များသည် physical publication ကို serial ထိန်းချုပ်ထားသည်။ Version garbage collection နှင့် arbitrary concurrent isolation levels မပြည့်စုံသေးပါ။

### Point MVCC
သတ်မှတ် primary key များကို transaction အတွင်း ဖတ်၊ ပြင်ထားသော exact state ကို track လုပ်သည်။ အခြား writer က သက်ဆိုင်ရာ state ပြောင်းထားပါက stale transaction ကို commit ခွင့်မပေးဘဲ conflict ပြန်သည်။ သီးခြား key များအတွက် မလိုအပ်သည့် conflict လျော့နိုင်သည်။ Range/general SQL predicate အကုန်ကို မကာကွယ်သေးသောကြောင့် API အမျိုးအစားအလိုက် documented isolation ကိုသာ ယူပါ။ Rust-specific API ဖြစ်သည်။

### Range MVCC
Primary key interval ကို ဖတ်ရာတွင် ရလဒ်အပြင် interval အတွင်း phantom insert/delete သို့မဟုတ် update များကို commit မတိုင်မီ ပြန်စစ်နိုင်သည်။ Tracking memory ကန့်သတ်ထားသဖြင့် range အလွန်ကြီးလျှင် controlled error ပြန်နိုင်သည်။ Arbitrary secondary-index predicates၊ joins နှင့် distributed transaction များကို အပြည့်အဝ serializable ဟု မယူဆရပါ။

### Physical PITR archive
Encrypted base snapshot နှင့် commit generation အလိုက် ပြောင်းသည့် physical COW pages ကို authenticated archive အဖြစ် သိမ်းထားနိုင်သည်။ Restore တင်ရာတွင် independent trusted checkpoint၊ archive key နှင့် ရွေးချယ်လိုသော generation ကို ပေးပြီး output database အသစ် ထုတ်သည်။ မူရင်း DB ကို overwrite မလုပ်ပါ။ Native physical archive သည် arbitrary SQL statements ကို replay လုပ်သည့် logical WAL နှင့် မတူပါ။

### Recorded-time PITR
Generation များတွင် nondecreasing recorded Unix milliseconds ချိတ်ထားပြီး ရွေးထားသော recorded time အထိ native recover လုပ်နိုင်သည်။ ဒါဟာ server မှ အသံသွင်းထားသော clock observation ဖြစ်သည်၊ trusted external time proof မဟုတ်ပါ။ Clock မှားနိုင်သဖြင့် target generation/commit receipt အတည်ပြုချက်နှင့် တွဲစစ်ပါ။ Backup retention policy ကို ပိုင်ရှင်သတ်မှတ်ရသည်။

### Incremental replica shipping
Primary database မှ authenticated archive segment များကို replica သို့ အဆင့်လိုက် ပို့နိုင်သည်။ Replica သည် ယခင် head နှင့် independently trusted target pin တူညီမှ လက်ခံသည်။ Native replica ကို ပြန်ဖွင့်ပြီး authenticate/integrity စစ်နိုင်သည်။ Strict-PQ self-hosted follower က native file ကို သီးခြား pull လုပ်ပြီး signed target ကို အတည်ပြုနိုင်သည်။ Replica copy ရှိရုံဖြင့် automatic writable failover မဟုတ်ပါ။

### Signed static topology
Cluster identity၊ epoch၊ node public keys နှင့် range ownership ကို signed manifest ဖြင့် pin လုပ်ထားသည်။ Node သည် ကိုယ်ပိုင် range မှလွဲ၍ native raw write ကို မလက်ခံနိုင်စေရန် စစ်သည်။ Membership ပြောင်းခြင်း၊ rebalancing နှင့် sharding policy ပြောင်းခြင်းကို လက်ရှိ static mode က အလိုအလျောက် မလုပ်ပေးပါ။

### Durable election နှင့် replicated log
Fixed membership node များသည် ML-DSA signed vote/majority certificate ဖြင့် term အလိုက် leader ရွေးချယ်နိုင်သည်။ Log entry သည် index၊ term နှင့် predecessor digest ချိတ်ထားပြီး encrypted journal တွင် မှတ်တမ်းတင်သည်။ Peer သည် strict-PQ connection မှ identity၊ entry နှင့် certification စစ်ပြီး durable floor တင်ထားမှ ACK ပြန်မည်။ Minority ACK ကို established quorum commit ဟု မယူဆရပါ။ Leader certificate ရှိရုံဖြင့် arbitrary read lease မရပါ။ Native raw mode3 သည် majority committed batch များကို application marker အရ အတိအကျပြန်လုပ်နိုင်ပြီး restart တွင် duplicate write မလုပ်ရန် fence ကို သိမ်းထားသည်။

### Historical catch-up နှင့် online application
နေရာလွတ်သွားသော follower အတွက် အစဉ်လိုက် committed prefix နှင့် သက်ဆိုင်ရာ proof များ လိုသည်။ အဟောင်း uncommitted suffix ကို စည်းမျဉ်းအရသာ ပြင်နိုင်သည်။ Committed history ကို မတော်တဆ truncate မလုပ်ရပါ။ Online listener သည် durable quorum record အတည်ပြုပြီးမှ ကိုယ်ပိုင် native mode3 ဖိုင်သို့ apply လုပ်နိုင်သည်။ Native applied index နှင့် committed log index သည် သီးသန့်အခြေအနေများဖြစ်ပြီး application failure ကို success ဟု မပြရပါ။ Actual သုံး-node test များ၏ command နှင့် test reports ကို ကြည့်ပါ။ လက်ရှိ scope သည် raw batch ဖြစ်၍ general replicated SQL၊ distributed atomic transaction၊ linearizable read လုံးဝအပြည့်အစုံ မဟုတ်ပါ။

## Inherited prefix, covered history and opt-in automatic election — current checkpoint

A current-term leader whose election certificate fixes an earlier accepted tail may adopt original signed entries by authenticating the ancestor chain to the certified retained last position. The new leader does not re-sign the earlier leader's immutable entry or pretend adoption receipts are original append ACKs. A current-term `ATDBNOP1` barrier is committed by distinct durable majority ACK; covered historical entries can then be installed using the exact later majority proof plus bounded ancestry. The native application understands the no-op barrier and updates its marker atomically without inserting a bogus row.

Signed heartbeat uses the current election certificate, term, sequence and random binding nonce; follower replies bind the exact node and committed position. Floor is persisted before receipt. Repeated/stale contact is rejected. Heartbeat is evidence of current contact, **not a read/write lease**. A new write still requires an exact current durable elected self-vote and majority appended/committed proof.

`node-serve-raw-auto` adds the automatic supervised election/contact loop to the existing native raw listener. Default heartbeat 600ms, randomized election timeout 2400–4200ms. The loop resolves inherited tails, resumes exact current-term pending entry, and catches up peers whose independently reported positions are an exact local committed prefix. It never truncates committed history, never reports a leader ready solely because of a certificate without majority contact, and steps down on loss of contact. `auto-status` and `auto-replicate<TAB>PAYLOAD_FILE` remain trusted local operator commands. No public user API in this checkpoint; use independently enrolled nodes and exact private state/floor/native files per the existing commands. Test: `python tools/qa/automatic_election_network_e2e.py`.

မြန်မာလို — Node အဟောင်းက pending ဖြစ်နေသော log များကို leader အသစ်က ရှင်းရာတွင် original signed entry ကို ပြန်လဲရေးခြင်းမပြုဘဲ majority election certificate နဲ့ ancestry ကို အတိအကျစစ်၍ ထိန်းထားသည်။ Majority barrier commit ပြီးမှ historical covered prefix ကို missing follower ဆီ ပို့နိုင်သည်။ Heartbeat reply ကို term/sequence/node identity နှင့် ချိတ်၍ replay ခံရလျှင် ပယ်သည်။ Heartbeat အောင်ရုံဖြင့် write မတင်ဘဲ write တိုင်း quorum အတည်ပြုချက် လိုသည်။ Leader မရှိတော့လျှင် randomized timeout ဖြင့် leader အသစ်ရွေး၊ committed prefix ပြန်ဖြည့်ပြီး native apply marker ကို update လုပ်နိုင်သည်။ Raw fixed membership workload သုံးခု သီးခြား process တွင် အမှန်တကယ် စမ်းထားသည်။ General SQL protocol၊ cross-shard transactions၊ dynamic membership နှင့် linearizable read မပါသေးပါ။

### Verified authenticated raw client and multi-request relational snapshots
A separate quorum raw TLS endpoint performs strict-PQ AUTH3, exact membership and endpoint leaf pin checks, and role enforcement. Conditional writes bind the exact predecessor and immutable user-scoped nonce, and retry resolution verifies exact commit identity. A three-process test executed leader kill, new leader write, returning replica and retry of an overwritten value without applying it twice. Local committed reads are not linearizable; distributed SQL remains separate.
The relational connection supports a bounded read snapshot across requests, query cancellation and table/FK dependency checks before the final atomic batch. It implements table-granularity optimistic conflict detection, not general fine-grained predicate MVCC with retained staged writes across network requests. Strict-PQ Python/C ABI actual test passed disjoint table commit, stable old read, conflicting final commit, explicit rollback and reader ACL.
မြန်မာ။ Raw quorum client ကို node သုံးခုဖြင့် စမ်းရာတွင် leader ပိတ်သွားပြီး leader အသစ်ဖြင့် data ဆက်ရေးနိုင်သည်။ အရင် write token ကို ပြန်ပို့ရာတွင် data နှစ်ခါမရေးဘဲ မူလ commit ရလဒ်ကို ပြန်ပေးသည်။ SQL snapshot က table ပြောင်းလဲသွားလျှင် conflict ကို စစ်ပြီး အမှားဖြစ်လျှင် မရေးပါ။ Distributed SQL အပြည့်အစုံဟု မဆိုလိုပါ။
