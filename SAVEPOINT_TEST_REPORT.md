# Relational savepoint verification (development)
Linux x86_64, Rust 1.90 release, server-pq. Four focused native tests passed, zero failed:
- Nested SQL savepoints restore row/table catalog, index semantics and uncommitted automatic-ID allocator state; successful partial rollback may reuse IDs not committed, while committed ID policy is unchanged.
- Journaled deliberate rollback retains successful changes, while a duplicate key error still aborts the entire script; no sidecar remains after successful commit.
- Named shadowing and release, bounded 64-savepoint stack, 65th checkpoint causes full atomic script failure with committed generation unchanged.
- Direct Rust RelTx checkpoint and rollback of large encrypted overflow-page BLOB writes, then append replacement rows and reopen; exact bytes and native integrity check pass.
Also the real relational journal subprocess crash fixture now deliberately discards changes inside a savepoint before journaled transaction publication. Its final intended data, indexes, counts and new-file recovery are verified under crash-before-intent, after-intent and after-header states. No source overwrite. Scope is local bounded atomic transaction; no remote multi-statement session or recovery after semantic transaction error.

Full Linux release server-pq regression: 228 passed, zero failed, seven intentional crash-child helpers ignored. Classical server cargo check and five Python migration regression tests also passed.
