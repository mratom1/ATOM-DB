# Opt-in durable automatic primary IDs (development)

```sql
CREATE TABLE messages(id UNSIGNED PRIMARY KEY AUTOINCREMENT, body TEXT NOT NULL);
INSERT INTO messages(body) VALUES('First'),('Second');
INSERT INTO messages VALUES(DEFAULT,'Third');
```

New tables opt in through `AUTOINCREMENT` (also `AUTO_INCREMENT`) after the
mandatory primary ID declaration. Older and ordinary tables require explicit
IDs; their storage metadata remains unchanged. Generated IDs begin at 1, use
u64 checked addition, and exceed every committed previously assigned ID in that
table. Explicit inserts of unoccupied IDs are permitted and increase the
high-water mark if higher; explicit IDs are not claimed to be permanently
reserved. Generated IDs are not reused after deletion or compaction. Failed
transactions don't commit allocations; an ID from a rolled-back transaction
can be assigned again. Explicit NULL for the ID is rejected; use DEFAULT or
omit it in a column list on an auto table. u64::MAX exhausts automatic
allocation without overflow. No SQL RETURNING / sequence reset presently.

Catalog wrapper ATCAT013 contains u32 LE byte length, existing complete table
descriptor (including indexes, constraints, foreign keys, retired names), then
u64 LE high-water. Non-auto tables use older descriptor unchanged. No recursive
wrapper. A malformed lower-than-row-count watermark fails validation; lookup
checks the bounded B+ range above the watermark to prevent generation with
inconsistent metadata. Row decode/full integrity also rejects an existing row
above the watermark. Copy, encryption, backup/restore, compaction, snapshots,
rename and schema changes retain committed sequence in that snapshot.
Older engines fail closed on the unfamiliar catalog descriptor.

Rust API:
- `create_table_with_options(..., true)` opts in.
- `RelTx::insert_auto(table, Vec<Option<Value>>)` returns the in-transaction ID
  (commit is still required); values omit/default through existing semantics.
- `RelTx::bulk_insert_auto_sorted(table, iterator of Result<Vec<Value>>)` is a
  dense, bounded streaming batch into an empty, nonindexed row tree, using the
  prior high-water even after all rows deleted. Standard constraints/FK apply;
  the transaction fails atomically on any invalid value or exhausted ID.
- Explicit `insert`, `insert_many`, `bulk_insert_sorted` on auto tables retain
  maximum assigned ID, including native non-SQL callers. Indexed tables use
  ordinary insert-many path, not an unsupported bulk-indexed tree build.

C, Dart, Java and remote clients use the same supported SQL features; do not
assume a returned ID event on INSERT. The existing event reports affected rows.
