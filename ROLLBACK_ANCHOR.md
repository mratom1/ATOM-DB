# Externally trusted exact encrypted rollback checkpoints

ATOM DB 0.4.0, opt-in Rust and CLI checkpoint functionality. No change to
native v1/v2, ATOMENC1 or existing catalog formats. Ordinary encrypted
open remains strict authenticated-header open; it cannot authenticate
freshness against a whole-file or same-location authenticated replay by
itself. An external trusted checkpoint adds freshness for an exact state.

## Threat model and guarantees

The caller independently stores the latest accepted checkpoint token in a
trusted non-rollbackable location, e.g. access-controlled external service
with its own durable monotonic policy, trusted secure storage, or an
independently controlled backup retained outside the attacker's reach.
The engine does not implement or attest to such storage. A token is public,
not secret or signed; the authorization is the external location, not the
token format. Saving it next to the DB and allowing an attacker to replace
both defeats this feature. If the attacker can modify caller process memory,
credentials, native code or the trusted external token, this does not help.

A trusted token identifies one exact **encrypted** committed snapshot,
including both physical authenticated header frames and every committed
ciphertext frame (including obsolete committed pages). Verification rejects
whole-file rollback, valid encrypted same-location old-frame replay,
same-length substitution, other database identity, different generation,
truncation and altered committed ciphertext. Uncommitted trailing physical
frames are excluded; crash-before-commit does not itself invalidate the
last committed checkpoint. The digest covers bytes, not simply plaintext
logical records; it detects even otherwise valid older ciphertext frames.
Verification also runs the existing full integrity check, including
relational schema/index consistency. No plaintext staging, no custom crypto,
no destructive password counters. Standard RustCrypto BLAKE2b-512 already
pinned in the core. Raw and relational only; plaintext format rejected.

Threat model: offline file tampering while no trusted DB process holds
its lock. The normal exclusive file lock protects cooperating processes
(and platform-specific mandatory Windows lock semantics). This is not a
sandbox or proof against concurrent hostile writes by a process ignoring
advisory locking. The application must always use anchored open for
trusted DB operations; no hidden marker forces that policy for clients
that intentionally call ordinary unanchored APIs.

## Token format (112 bytes)

All numeric fields little-endian:
- 8-byte magic ATANCH01.
- 16-byte random authenticated encrypted envelope file identity.
- u32 native database mode (raw 1 / relational 2), u32 page size.
- u64 generation, u64 exact committed physical ciphertext length.
- 64-byte BLAKE2b-512 digest of domain separator "ATOM DB trusted exact
  ciphertext checkpoint v1" plus zero byte, first 48 token bytes, and
  exact physical ciphertext prefix from offset zero to committed length.
- Hex representation 224 ASCII characters; parser accepts upper/lowercase
  and outer whitespace, bounds checkpoint file to 226 bytes.

The physical boundary is envelope 4096 plus two 4136-byte encrypted
superblocks plus (page size + 40) times authenticated committed page count.
The digest reads in a 1 MiB buffer, not the entire prefix in RAM. Capture
and verify are O(committed physical bytes) plus semantic integrity check.
This is a full checkpoint scan, not constant-time or an incremental Merkle
tree. Appropriate at selected trusted checkpoints, not on every interactive
lookup or billion-record commit without measured budget.

## Rust API

Raw:
    let anchor = db.capture_rollback_anchor()?;
    let bytes = anchor.to_bytes(); // store in independent trusted store
    let expected = atomdb::rollback_anchor::RollbackAnchor::from_bytes(&bytes)?;
    let mut db = Db::open_encrypted_anchored(path, password, optional_key, &expected)?;

Relational: same methods on RelDb. For an already locked handle,
verify_rollback_anchor(&expected) verifies exact current state.
No fallback, no missing token default, no automatic anchor issuance on open.

**Safe advancement protocol:** obtain expected token from trusted store;
open/verify exact anchor with same exclusive database handle; perform intended
transaction(s); after successful commit capture new anchor on that still-locked
handle; durably replace trusted token under caller's monotonic authorization/
compare-and-swap policy; only then acknowledge checkpoint to downstream
application. A crash after DB commit but before external trust advance
leaves old anchor stale and anchored open fails closed. The engine cannot
atomically commit to an arbitrary external store in this scope; there is no
automatic recovery/advancement or claim of crash-proof service availability.
Use the application's separately authorized recovery protocol; never blindly
regenerate anchor from an unverified file solely because of mismatch.
Unanchored strict API still available for explicit manual recovery/inspection,
but must not be used to bypass the trust policy.

Backup/restore, non-destructive compaction and rekey produce a fresh encrypted
file identity. Verify source anchor prior to migration, compare all rows via
existing checked copy operations, then capture and independently authorize
new destination anchor, keep source untouched. Original token must not
authenticate destination. Destructive rollback to older generation requires
explicit recovery and independent trust policy, not automatic anchor refresh.

## CLI

With exact password file and optional key file prefix:
    atomdb --encrypted PASSWORD_FILE anchor-capture FILE.atomdb
    atomdb --encrypted PASSWORD_FILE anchor-verify FILE.atomdb TRUSTED_HEX_FILE
    atomdb --encrypted PASSWORD_FILE rel-anchor-capture FILE.atomdb
    atomdb --encrypted PASSWORD_FILE rel-anchor-verify FILE.atomdb TRUSTED_HEX_FILE

Capture prints hex only; caller is responsible for storage externally.
Verify rejects missing, invalid, stale, foreign or altered token. These
standalone CLI checks are not protection of subsequent separate CLI
mutations against a race; Rust anchored open retains exclusive handle for
the safe advancement protocol. No C/Dart/JNI anchored SDK binding yet.

Future: trusted external service integration, atomic checkpoint advancement
protocol across systems, incremental authenticated Merkle proofs to reduce
I/O, network authentication, concurrency/MVCC and independent security review.
See ROLLBACK_ANCHOR_TEST_REPORT.md for actual regression and benchmark.
