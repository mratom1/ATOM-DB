# Numeric UNIQUE covering index (ATOM DB 0.4.0)

Actual index-only embedded projection for a single numeric INTEGER/UNSIGNED UNIQUE key. INCLUDE 1–8 existing non-key columns of all current scalar types, canonical ordered unique positions. ATCAT008 descriptor only for tables with at least one covering index; old ATCAT002–007 remain readable if no new descriptor, old binaries cannot be used as writers for ATCAT008. Product version remains unreleased 0.4.0.

```sql
CREATE UNIQUE INDEX ix_cover ON dictionary(number) INCLUDE(word,meaning);
SELECT id, number, word, meaning FROM dictionary WHERE number=?;
EXPLAIN SELECT word FROM dictionary WHERE number=1;
```

The persistent B+ numeric key leaf stores full u64 row ID plus strict typed encoded INCLUDE values. Bounded payload 64 KiB; explicit rejection before publication if value too large, including DML when key is non-null. NULL key remains unindexed. Explicit lookup projection bounded 1 MiB including duplicate columns. UPDATE of included columns even when key unchanged rewrites index payload atomically; key update/delete/insert maintain uniqueness, same COW catalog/table/index commit, failed write rolls back. Existing full numeric unique index on same column may coexist; exact included definition duplicate rejected. Full integrity check decodes payload and compares every reachable covering index entry byte-for-byte to exact source row values. Encrypted backup/restore, non-destructive compaction and selected-generation recovery preserve included metadata and data. Ordinary single-index legacy lookup APIs never interpret covering payload as plain ID.

Planner selects only for ordinary equality on one numeric covering key, when every projected field is implicit primary id, the indexed key, or included field; one key yields at most one row. The actual execution reads only the persistent index tree and catalog/schema, not the table-row tree. Column types and payload are checked; projected values from exact equality key and included data. Uncovered projection, compound filter, range, join/aggregate/sort, no proof, or unsupported form uses prior regular index/table scan. EXPLAIN labels COVERING UNIQUE B+ INDEX-ONLY EQUALITY LOOKUP. This deliberately trusts stored index data at read time (index-only behavior): plaintext CRC is not cryptographic authentication, and semantic corruption with valid CRC requires full integrity check. Encrypted AEAD and existing externally trusted rollback anchor protect within documented threat model. No hidden cross-table lookups.

Existing authorized relational TLS ordinary equality may use covering plan after actual table-ID ACL; remote DDL/new compound/analytics AST remains denied. No nonunique covering, covering partial combination, text/composite covering, ordered range covering, generalized cost optimizer, schema alteration migration (beyond preserved old catalog reader/explicit drop), production claim or new platform runtime guarantees.
