# Signed static native raw partition ownership (experimental)

The existing raw Rust router has an opt-in, authenticated static RF=1
topology. This is not replication, quorum consensus, dynamic membership,
leader election, sharded relational SQL, distributed transactions, online
migration, failover or automatic rebalancing. No change to the native data
file format or package version is made.

## Trust and file format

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

## Real CLI integration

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

## Verification and hardening gates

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
