# Persistent conditional numeric B+ indexes (0.4.0)

Actual partial single-column INTEGER/UNSIGNED UNIQUE or nonunique B+ index with one exact non-NULL typed equality predicate on an existing table column. Predicate can be signed/unsigned/finite real, Boolean, TEXT or BLOB. Real signed zero canonicalized; exact UTF-8 and binary predicates, no normalization. Predicate encoded with existing typed row codec, bounded to 4096 bytes. Persisted catalog ATCAT007 only where at least one partial descriptor exists, with validated predicate column/type/canonical payload and descriptor uniqueness. Older ATCAT002–006 tables remain readable unchanged if no partial index. No old writer should write an ATCAT007 file.

```sql
CREATE UNIQUE INDEX ix_active_number ON orders(number) WHERE active=true;
CREATE INDEX ix_region ON orders(number) WHERE region='မြန်မာ';
SELECT id FROM orders WHERE number=? AND active=?;
EXPLAIN SELECT id FROM orders WHERE number=7 AND active=true;
```

Only rows satisfying exact equality predicate and non-null numeric key enter index. UNIQUE applies only to eligible subset; duplicates outside subset allowed. UPDATE of predicate/key can enter or leave partial index; index/catalog/table COW atomic. Eligibility is checked in all integrity and named lookup paths, valid-CRC misdirected ineligible members rejected. Full single-column numeric index may coexist with partial on the same column, and different exact predicates may coexist; exact same column/predicate definition not duplicated. Existing generic legacy lookup_unique/range/scan APIs never silently use partial. Named scan_partial_eq explicitly scans the eligible subset.

Planner requires exact typed equality predicate as a conjunct with equality on indexed column; either order and residual predicates supported. For predicate and key same column, one exact predicate can prove both. Without proof, never uses partial: full index or scan. Bound values use same typed comparer. No inferred inequalities or general theorem prover, no partial range selection, no OR/multi-condition index predicate, no partial composite/text index in this checkpoint. New compound AND remote AST remains denied; already permitted single-table scalar equality may use the partial plan only when proof exists, tested ACL behavior. No remote index DDL.

Rebuild/drop, reopen, full integrity, encrypted backup/restore, verified offline compaction and selected-generation recovery preserve predicates and exact rows. Failed conditional uniqueness mutation rolls back. No version bump or external DB engine. No broad optimizer/production claims.
