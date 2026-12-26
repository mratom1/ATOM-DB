# Authenticated recorded-time physical PITR (Unix, development checkpoint)

ATOM DB's native physical COW redo archive now also supports recovery selected
by an authenticated recorded Unix time in milliseconds. It is not a general
logical SQL WAL, continuously shipped backup, or an independently certified
time source.

## Format and backwards compatibility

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

## Clock semantics and selection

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

## CLI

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

## Native Rust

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

## Remaining gates

No automatic in-place replay or source mutation; no independent external
time authority, automatic checkpoint advancement, archive retention, online
rotation/rollover, distributed archive shipping, Windows directory durability,
or global transaction clock. Source marker cannot protect against a hostile
OS owner ignoring or deleting sidecar. Hardware power-loss validation,
logical WAL and full MVCC/version reclamation, replication/consensus, broader
language SDK time API bindings and all-platform runtime remain incomplete.
