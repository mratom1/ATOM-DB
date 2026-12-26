# Immediate foreign key constraints (development checkpoint)

An unsigned, non-ID child column may reference the existing parent table's immutable unsigned primary ID. NULL is permitted only for nullable columns and bypasses the reference lookup. A default is materialized first and then validated. The engine checks direct Rust, dense/sparse SQL, prepared, native and authorized remote writes; the same transaction sees parent rows it already inserted. Parent deletion is restricted until every dependent row is removed or updated. A failing mutation poisons the transaction; no partially committed changes are published.

```sql
CREATE TABLE parent(id UNSIGNED PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE child(id UNSIGNED PRIMARY KEY, parent_id UNSIGNED REFERENCES parent(id) ON DELETE RESTRICT ON UPDATE RESTRICT);
INSERT INTO parent VALUES(1,'example');
INSERT INTO child VALUES(1,1);
```

The child table must reference an existing, different table; one foreign key per child column, no composite, self-references, cascades, deferred checks or ALTER/DROP TABLE. A full numeric single-column nonpartial/noncovering index can accelerate reverse checks; otherwise the engine walks child rows boundedly without materializing a full result. Index corruption is detected by integrity checking, not silently repaired.

## Catalog compatibility
ATCAT011 wraps the existing canonical catalog descriptor: eight-byte magic, u32 little-endian inner length, inner bytes, u16 forward count, then pairs (u16 child column, u64 parent table ID), then u32 reverse count and sorted u64 referencing table IDs. Both sides are marked, including parents with no forward edges, so legacy code cannot directly mutate an FK participant that appears earlier in the catalog. Nonparticipating table descriptors retain prior encodings. Child creation updates both edges atomically. Integrity checks validate bidirectional metadata and every referencing row. Existing pre-FK database files remain readable by the new engine; older engines cannot open affected descriptors and must not be used to modify FK databases. Backups, explicit recovery and compaction preserve metadata.

## Server authorization
In addition to normal write permission, insertion/update require read access to referenced parent tables, and deletion requires read access to referencing child tables. Dependencies are checked before execution; forbidden dependencies produce a generic denial independent of target-row existence. No remote DDL support is implied. See the actual regression/compatibility/benchmark report.

The numeric nonunique index builder now sorts bounded fixed-size numeric-key/row-ID pairs in the existing authenticated external sorter, then appends each posting tree and top-level tree once with bounded packed builders. The numeric on-disk descriptor is unchanged. Per bulk/verification operation, an immutable parent snapshot can memoize at most 4096 successful (child column, parent ID) pairs; no cache survives the operation, and misses always perform actual existence checks. These changes eliminate repeated COW build updates and repeated reference lookups for hot keys without weakening integrity. See [actual benchmark](FOREIGN_KEYS_TEST_REPORT.md).
