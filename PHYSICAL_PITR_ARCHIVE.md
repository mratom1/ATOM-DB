# Authenticated physical COW redo archive, generation and recorded-time recovery (development)

ATOM DB can opt into a persistent encrypted **physical page redo archive** for selected-generation recovery and authenticated recorded-time selection in new v2 archives. This is not a SQL/logical statement WAL, an externally trusted wall-clock PITR service, a binary replication protocol, or a replacement for the existing native encrypted commit-intent journal. The archive stores exact independent native COW pages and metadata under a separate key; a recovered branch requires neither the original database file nor its original password. Existing native ATOMENC1/ATOMENC2 formats are unchanged.

## Rust integration and lifecycle (Unix)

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

## Recover independently from the archive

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

## On-disk format and authentication

Private archive directory:
- `PITR.LOCK` exclusive advisory lock.
- `base.pitr` contains all logical native pages in the committed prefix at initialization.
- Immutable `generation-NNNNNNNNNNNNNNNNNNNN.pitr` files, one for every subsequent committed COW generation, each storing only the newly appended native pages.
- Private unpublished temporary files with reserved prefix `.atom-pitr-stage-`, never authoritative (bounded at 1,024; no automatic destructive cleanup).

Each bounded 208-byte public header includes magic/version, base/delta role, authenticated recorded time (new archive format only), random archive identity, original native encrypted DB identity, random 128-bit nonce prefix, previous full segment's BLAKE2b-512 ciphertext digest, exact prior/new portable native metadata (mode, native generation, page size, root, page count, record count). Native row data are not public. Each page stream is chunked at 1 MiB, encrypted and authenticated using independent XChaCha20-Poly1305 with nonce prefix plus 64-bit chunk index; AAD binds the entire header, chunk index, size and final marker. A mandatory authenticated empty final chunk commits exact length, including empty bases or page-free transitions. The full ciphertext/header/tag digest is computed and verified. Chain verification requires contiguous generations, matching prior/new metadata, fixed archive and source identities and correct preceding exact digest. Unexpected files, malformed metadata/chunk lengths, gaps, authentication failures, replayed or substituted segments and trailing bytes reject the chain. At most 1,000,000 segments are supported per archive, including the base; fail closed on bound exhaustion rather than skip a generation. Payload streaming and readback use bounded buffers, not RAM proportional to total database size.

The public `PitrCheckpoint` contains archive identity, source DB identity, native generation and exact BLAKE2b-512 segment digest. Its fixed representation is 112 bytes via `to_bytes()` and `from_bytes()`. Parsing alone does not establish trust. Pass an independently retained minimum checkpoint to inspection, reattachment and recovery; its exact generation and authenticated digest must be present in the verified chain. A newer chain containing that ancestor is accepted; old suffix rollback or same-generation divergent branches are rejected. Advance the external checkpoint after each successful commit through independent trusted monotonic policy. No automatic external checkpoint service is provided. Without an independently advanced checkpoint, an intact earlier archived chain can still authenticate if the suffix is rolled back; do not claim adversarial rollback immunity.

## Commit and crash ordering

For native COW mutation with an attached archive:

1. Materialize appended native pages and sync source data.
2. Publish and directory-sync the existing source native encrypted commit-intent sidecar (`.wal`), covering prior/new metadata and exact appended source ciphertext.
3. Read/authenticate newly appended **logical native pages**; encrypt an immutable archive segment under the independent archive key, sync staging, readback-authenticate its exact bytes, no-clobber publish and directory sync.
4. Only after archive durability, publish and sync the alternating native source superblock. Clear the already-committed source intent and sync its directory.
5. Then return commit success and the updated archive checkpoint.

Recovery destinations (including canonical aliases) must be outside the protected archive directory. The durable archive record is a physical redo decision. If a process/IO failure occurs after its publication but before source header acknowledgement, the operation is outcome-uncertain to the caller. The current native handle remains poisoned and source `.wal` blocks normal reopen; archive inspection/recovery can yield the intended generation to a **new** protected branch. If the process dies after publishing the source intent but before publishing the archive record, the intended transaction is not in the archive: its latest archived generation remains prior, while read-only native journal inspection may diagnose the intended source state. Native journal recovery is deliberately denied for the marked source; the archive is the authoritative recoverable redo decision. No automatic replay, source truncation/repair, or silent choice of prior/new generation. A visible valid archive segment after interrupted publication is reauthenticated and directory-synced on inspection before being considered authoritative. If a record is lost due hardware failure and the trusted external checkpoint is newer, recovery rejects.

## Remaining limits

Physical COW page images, not logical SQL WAL. New v2 archives support authenticated system-clock observations for time selection; legacy v1 archives retain generation-only recovery. Recorded-time selection is bounded by the archived observation interval and does not guarantee an exact externally trusted commit time. Includes obsolete COW pages in base/deltas; no automatic compaction, retention/pruning, archive key rotation, online rollover across managed DEK cutover, automated synchronous replication/consensus, or external durable checkpoint service. Keep archive key and exact trusted anchor backed up securely; removing either may make recovery impossible. Large streams require disk space and the source DB lock during attachment/compare. Unix file/advisory locks and directory durability required; Windows durability and arbitrary network filesystem behavior unverified. Actual process-exit and injected publication-failure tests do not certify hardware power-loss semantics or independent production security. No claim of billion-record performance without measured tests.

Source: `src/pitr.rs` (format/crypto/chain/replay), `src/lib.rs` (COW commit hook), `src/journal.rs` (journaled raw attachment), private recovery/rotation initializers (archive-free read-only snapshots). Integration and fault tests: `tests/pitr.rs`, `pitr::tests::real_pitr_crash_and_uncertain_archive_publication_recovery`, standalone `examples/pitr_bench.rs`.

See [RECORDED_TIME_PITR.md](RECORDED_TIME_PITR.md) for the v2 archive extension, clock semantics, compatibility, CLI, and evidence.

## Authenticated incremental replica archive shipping

Native Unix primary archives now export bounded encrypted bundles to an
independent enrolled read-only replica archive, authenticated against exact
trusted predecessor/target checkpoints. Live trusted-local server export,
independent restore and crash-prefix resumption supported; see
[REPLICA_ARCHIVE_SHIPPING.md](REPLICA_ARCHIVE_SHIPPING.md). Strict-PQ explicit network pull and independently signed-target automatic follower are implemented. Automatic separate verifying authority publication now requires native chain verification before signing; cross-host signed artifact delivery and external floor trust remain operator-controlled; this replica path alone supplies no election, replicated-log consensus or writable promotion. No full distributed production claim.
