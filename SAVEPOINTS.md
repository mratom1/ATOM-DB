# Nested relational savepoints (development)

Within one bounded local atomic SQL script, or one Rust RelTx, savepoints preserve relational catalog metadata and immutable COW roots without publishing a committed header. SQL syntax:

```sql
BEGIN;
INSERT INTO items(id,v) VALUES (1,'keep');
SAVEPOINT optional;
INSERT INTO items(id,v) VALUES (2,'discard');
ROLLBACK TO SAVEPOINT optional;
RELEASE SAVEPOINT optional;
COMMIT;
```

The named checkpoint stays valid after ROLLBACK TO; younger nested checkpoints are discarded. RELEASE removes the named checkpoint and younger checkpoints. Repeated names shadow earlier ones. Limit 64 active savepoints; identifier validation matches schema identifiers. Direct Rust methods: RelTx::savepoint, rollback_to_savepoint, release_savepoint. SQL transaction controls only allowed inside one explicit BEGIN ... COMMIT/ROLLBACK script; they are not allowed as prepared one-statement commands, remote SQL across connections, or a standalone script. The overall script stays atomic; any engine error still aborts the entire transaction, not an implicit recovery to a savepoint. Savepoints permit deliberate partial rollback of successful operations. This restriction avoids reviving poisoned/error transactions.

Internally, staged pages materialize at each checkpoint, saved root metadata (including catalog history/auto-ID state) remains immutable, rollback discards younger metadata and staged pages and resets the private allocation frontier. COW committed pages are untouched; physical uncommitted tail may remain (encrypted under selected file mode), reused IDs receive new AEAD nonces. Committing a journaled relational transaction still authenticates the final intended extent and superblock, not discarded logical state. No reclaim/GC or durable logical undo history implied. No cross-session multi-writer savepoint semantics.
