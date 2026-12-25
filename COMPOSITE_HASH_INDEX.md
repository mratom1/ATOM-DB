# Persistent composite hash equality indexes (ATOM DB 0.4.0)

New catalog descriptor ATCAT006 only for tables containing composite indexes. Raw v1, relational v2 and old ATCAT002–005 tables remain readable and unchanged when no composite index exists; older readers reject unknown ATCAT006 metadata when checked or accessed, and must not be used to write composite-bearing databases even if initial file open succeeds. The product version remains unreleased 0.4.0. Each descriptor records ordered 2–8 distinct existing column positions; implicit primary id is not a composite component in this checkpoint. Other single-column indexes may coexist with the same leading component. Exact ordered component lists may not be duplicated. All existing scalar data types supported: signed/unsigned, finite real (signed zero canonicalized), Boolean, UTF-8 TEXT and binary BLOB. NULL in any component excludes the row from the index; SQL equality with NULL is not true. Composite UNIQUE therefore permits multiple rows containing NULL. No locale collation or Unicode normalization.

```sql
CREATE INDEX ix_word_n ON dictionary(word,n);
CREATE UNIQUE INDEX ix_pair ON dictionary(language,word);
SELECT id FROM dictionary WHERE n = ? AND word = ?;
EXPLAIN SELECT id FROM dictionary WHERE n=7 AND word='မြန်မာ';
REINDEX ix_word_n;
DROP INDEX ix_word_n;
```

Independent persistent B+ routing tree uses standard BLAKE2b with domain-separated length-delimited typed tuple encoding and a 64-bit physical routing key; identical strings concatenated differently do not produce ambiguous tuple encoding. Hash is for lookup, not encryption or uniqueness proof. Singleton bucket stores full u64 row ID; duplicates or collisions use separate persistent B+ posting roots, no giant posting list. Actual stored row tuple is verified exactly for every match; UNIQUE checks exact typed component equality even under forced routing collision. If an update changes tuple but not route hash, uniqueness is checked and row membership remains correct. Catalog distinct_values counts physical hash buckets, not exact distinct tuples under collision. No ordered composite ranges, left-prefix index usage, covering or partial index in this checkpoint.

WHERE supports a flat conjunction of up to 16 existing scalar predicates in ordinary embedded SELECT/COUNT/analytics/sort. Planner requires equality on every indexed component, chooses longest complete composite descriptor, preserves residual predicate validation and evaluation, or falls back to actual single-column index/scan. Predicates can appear in any order; component order is persistent. No OR, arbitrary expression or compound UPDATE/DELETE filter support. New AND AST deliberately denied in remote TLS SELECT/EXPLAIN until explicitly authorized. The native Rust RelDb/RelTx scan_composite_eq API takes an index name and typed ordered tuple, rejects wrong arity/type or key byte budget and streams matches.

All row/catalog/index mutations publish in the same COW commit. Create/drop/rebuild, exact integrity checker, existing encrypted full backups/restore, verified offline compaction and selected-generation recovery retain descriptor and postings; source never overwritten by those operations. No independent production safety audit. Build overhead remains an engineering concern: randomized hash keys can cause substantial COW amplification, measured in exact benchmark. No general optimizer, ordered text composite, full-text/vector, distributed index, SQL full compliance or new platform runtime claim.
