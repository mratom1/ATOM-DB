# Authenticated, incremental physical archive replica shipping (Unix)

ATOM DB can now ship immutable encrypted native PITR archive segments
from a live or closed primary and restore a separate replica without the
primary database file/password. This is **asynchronous physical archive replication**, including an explicit authenticated network pull and automatic independently signed-target follower. It is not autonomous continuous primary-side publication, leader election, quorum acknowledgement, read replica query
server, automatic failover, multi-primary or distributed consensus.

## Usage and trust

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

## Live primary export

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

## Strict PQ remote pull (explicit opt-in, Unix)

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

## Independently signed automatic follower (Unix, strict PQ)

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

## Bundle / replica format and validation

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

## Automatic independently verifying authority (Unix, strict PQ)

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

## Crash and resumption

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

## Evidence and production gates

See `REPLICA_ARCHIVE_SHIPPING_TEST_REPORT.md` for real tests, native CLI
and strict-PQ server process integration, and 10M exact replica restore.
No claim of tested multi-host WAN transport, autonomous cross-host signed manifest delivery,
online follower reading, promotion, synchronous RPO-zero guarantees,
quorum consensus, authenticated leader election, multi-shard transaction
protocol, Windows directory durability or hardware power-loss certification.
