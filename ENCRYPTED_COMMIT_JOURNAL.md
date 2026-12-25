# Optional encrypted COW commit-intent journal (raw, Unix first)

ATOM DB 0.4.0 remains independent page-based COW engine. Native v1/v2 and
ATOMENC1 unchanged. This is a genuine authenticated write-ahead redo
**commit intent for publishing a COW superblock**, not a full record-level
WAL, point-in-time transaction history, multi-node log or checkpoint
service. Ordinary COW durability already works without a separate
journal. The opt-in path records the intended new committed metadata
before superblock publication, enabling explicit recovery even if the
publication is interrupted. Raw encrypted database only; relational
journaled transactions, Windows journal writing, SDK bindings and
automatic in-place replay are not implemented.

## Write ordering and guarantees

JournalDb::create/open uses the existing exclusive OS lock and rejects
hard-linked DB files (Unix). Canonical DB path plus ".wal" is the sidecar.
Directory must be independently trusted and support fsync; no alias,
untrusted directory, simultaneous external rename or hardlink changes
allowed. The engine uses the same encrypted data file and COW pages.

1. Transaction closure stages pages; on error/drop, no intent or superblock
   publication. Successful closure flushes staged new encrypted pages.
2. Existing sync_data makes appended page bytes and required file size
   metadata durable, before commit intent. No log required for legacy COW.
3. Compute standard BLAKE2b-512 digest over exact newly appended ciphertext
   frames, bounded 1 MiB buffer; authenticate prior and proposed native
   metadata, database identity, page size, same mode, next generation.
4. Encrypt the fixed-size intent using existing XChaCha20-Poly1305 file
   cipher, distinct journal AAD domain and fresh random 192-bit nonce.
   Write only ciphertext to exclusive temp file in same directory, sync_all,
   re-read exact bytes and authenticate, persist_noclobber sidecar, fsync
   parent directory. No in-place or overwritten pending journal. New raw
   database directory entry also synced before JournalDb::create returns.
5. Publish alternating encrypted superblock with new random nonce, sync_all.
6. Only after successful sync_all, remove this transaction's sidecar and
   fsync parent again; then report commit success. If any persistence step
   fails after transaction entered commit, poison owner, close/reopen or
   explicit recovery. No success acknowledgment with failed sync.

Crash before durable intent: old committed snapshot remains; uncommitted
tail not published, may leave encrypted temporary file. Crash after
intent before valid new header: explicit journal recovery can use
authenticated intended metadata and verified appended bytes. Crash after
header sync before sidecar cleanup: pending intent still present, existing
latest header is recognized as already committed. In either pending case
ordinary encrypted open fails closed (including native FFI callers), and
explicit journal inspection/recovery is required. An interrupted caller
may not have received success but durable intent can represent a valid
intended transaction; operator explicitly selects intended generation.

Raw and relational legacy **ordinary** encrypted create/open check canonical
sidecar path and reject any pending file. No sidecar is created for normal
commits. No persistent on-disk flag mandates journal per transaction;
JournalDb API selects it for each write. On non-Unix opt-in writer refuses
before creating or opening database because parent directory fsync semantics
have not been verified. Legacy ordinary engine path remains available.
Existing read-only header inspection reports pending_journal; explicit
selected-header recovery remains non-destructive and warns possible loss of
a newer intended commit, even if pending journal itself is damaged.

## Journal format

Fixed 8,328 bytes, no application record plaintext:
- 32-byte public AAD header: "ATOMJNL1" magic, 16-byte authenticated file
  identity, u32 mode, u32 page size.
- 24-byte fresh random nonce.
- 8,256-byte encrypted body: exact native previous and next logical
  4,096-byte headers, then 64-byte BLAKE2b-512 appended ciphertext digest.
- 16-byte authentication tag.

Digest domain "ATOM DB journal appended ciphertext v1" plus zero byte,
AAD header, previous and next logical encoded metadata, exact physical
frame byte range between previous and intended committed page boundaries.
The file cipher uses same standard AEAD key with distinct AAD and independent
random XChaCha nonce per journal. No custom cryptographic primitive; no
password/key material stored in sidecar. The authenticated envelope and
header mode/identity constrain to source. Intent cannot authenticate
different database identity or stale newer-generation source. Replaced
valid old ciphertext frame in newly appended range is detected.

Threat model offline mutation of DB and log while no trusted cooperating
process holds lock. This is not a sandbox against hostile native process,
untrusted parent directory or key compromise; no guaranteed freshness if
attacker restores whole previous DB or deletes sidecar and rolls back data.
Digest covers newly appended frames, not all previously committed frames.
Use independently trusted external exact rollback anchor where freshness
is required. An anchor from before a journaled commit may be stale or
invalid following header publication; no automated cross-system advancement
or combined atomic external anchor protocol provided.

## Explicit non-destructive recovery

Inspect source (read-only exclusive lock) and sidecar, verify format,
authentication, identity, predecessor and intended generation transition,
available page boundary, exact newly appended ciphertext digest. At least
one authenticated exact previous superblock required, and highest valid
superblock must equal predecessor or intended metadata. Reject stale/
foreign/malformed/tampered/length-mismatch journal, unexpected generation,
or missing predecessor. Full intended reachable raw integrity check required.

Recovery takes **explicit** intended generation and NEW destination path
with fresh password and optional key. Opens source read-only, validates
journal, compacts logical intended snapshot to fresh encrypted staging,
reopens and byte-compares every raw record, publishes only non-overwriting
destination. Does not repair, delete, truncate or rewrite source or sidecar.
Original source remains blocked while pending. The operator can adopt
verified NEW file using independent migration workflow; no automatic
original-path replacement or clearing uncertain pending journal.
If journal cannot validate, existing explicit selected-header recovery to
NEW file can salvage authenticated older header, with warning possible
loss of later intended commit.

## Rust / CLI

    use atomdb::journal::JournalDb;
    let mut db = JournalDb::create(path, 4096, password, key)?;
    db.write(|tx| { tx.put(1, b"one")?; Ok(()) })?;

CLI with password file prefix and optional key file:
    atomdb --encrypted PASSWORD_FILE journal-create FILE.atomdb [PAGE_SIZE]
    atomdb --encrypted PASSWORD_FILE journal-put FILE.atomdb KEY UTF8_VALUE
    atomdb --encrypted PASSWORD_FILE journal-delete FILE.atomdb KEY
    atomdb --encrypted PASSWORD_FILE journal-inspect FILE.atomdb
    atomdb --encrypted PASSWORD_FILE journal-recover FILE.atomdb NEW.atomdb GENERATION DEST_PASSWORD_FILE [DEST_KEY_FILE]

No plaintext staging, no destructive auto replay. See
ENCRYPTED_COMMIT_JOURNAL_TEST_REPORT.md for actual process-crash, tamper,
torn-header, valid frame replay and performance evidence. Actual physical
power-cut durability and platform filesystem guarantees not established;
test host uses process abort and real sync calls on tmpfs.
