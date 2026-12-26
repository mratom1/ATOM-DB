# Encrypted relational commit-intent journal (development)

This is an opt-in authenticated COW commit publication journal for relational databases, extending the previously verified raw intent journal. It is not a general logical WAL, MVCC garbage collection, group commit or point-in-time recovery log.

For each mutating transaction on an opted-in handle: flush staged copy-on-write pages, sync ciphertext, build an authenticated encrypted intent binding the old/new superblocks and exact appended ciphertext digest, persist it exclusively in the database directory and sync that directory, write and sync the new authenticated superblock, then clear the committed sidecar and sync its directory. Read-only/no-op commits do not create an intent. Failed SQL scripts and explicit rollbacks publish no new header. New database identity/mode and generation are verified; raw/relational intent cannot be interchanged. An abandoned intent blocks ordinary open; no silent in-place repair, rollback, or dumping partial records.

## Usage

Unix directory durability and single-link guard are mandatory; other platforms fail explicitly before creating a journaled database. Use trusted destination directory and sufficient disk. A mode flag is per opened handle, not a permanent file-format change. Existing encrypted relational .atomdb files remain compatible.

```sh
atomdb --encrypted password-file rel-journal-create data.atomdb
atomdb --encrypted password-file rel-journal-sql data.atomdb "CREATE TABLE items(id UNSIGNED PRIMARY KEY, label TEXT); INSERT INTO items VALUES(1,'ok');"
atomdb --encrypted password-file rel-journal-sql-file data.atomdb script.sql
# If an interrupted commit left a pending authenticated intent:
atomdb --encrypted password-file rel-journal-inspect data.atomdb
atomdb --encrypted password-file rel-journal-recover data.atomdb NEW.atomdb INTENDED_GENERATION new-password-file
```

Rust: RelDb::create_encrypted_journaled or open_encrypted_journaled. C ABI flag ATOMDB_JOURNALED=8 requires encrypted relational mode; Python Database(..., journaled=True, password=...). For a dedicated relational server: `serve-rel ... --rel-journal` on Unix; use `--require-owner-keys` in strict owner mode. These options are independently explicit. Recovery copies to a new file with new credentials, preserves all logical rows, table identities/catalog history/constraints/index mappings; new encrypted physical database identity means credentials and owner-key store must be intentionally re-enrolled. No destructive source changes. Recovery verifies the entire intended relational DB and exactly compares the recovered data; errors fail closed.

Limitations: cooperative trusted local OS/file directory, no aliases, no rollback protection without independently trusted anchor, no hardware power-cut proof; crash subprocess tests are not a power-loss certification. WAL/MVCC work still includes portable directory sync ordering, general WAL/checkpoints, online reclaim, multi-writer transaction semantics, distributed consensus. Windows/Android/macOS runtime not asserted by Linux results.
