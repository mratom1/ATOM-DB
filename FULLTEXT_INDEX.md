# Persistent full-text exact token index

ATOM DB 0.4.0 implements a bounded, transactional, inverted token index for a single nullable TEXT column.

```sql
CREATE TABLE documents(id UNSIGNED PRIMARY KEY, body TEXT);
INSERT INTO documents VALUES (1,'မြန်မာ စကားလုံး၊ Hello hello'),(2,'မြန်မာစာ');
CREATE FULLTEXT INDEX ix_words ON documents(body);
SELECT id FROM documents WHERE body MATCH 'မြန်မာ';
EXPLAIN SELECT id FROM documents WHERE body MATCH 'မြန်မာ';
```

This returns only row 1. MATCH searches exactly one normalized token, not a substring. Prepared MATCH accepts a bound TEXT scalar. An unindexed MATCH performs an equivalent table scan. A separate ordinary exact-text index on the same column is supported and selected independently for equality. Flat conjunctions use the supported planner and residual predicates; aggregation and external sort operate on the matching rows.

Tokenization splits at whitespace, ASCII punctuation, and the enumerated common Unicode punctuation in src/fulltext.rs (including Myanmar punctuation U+104A and U+104B). Rust Unicode lowercase conversion is applied to each character. Combining marks, Myanmar text and UTF-8 are preserved. No NFC normalization, full Unicode casefold, linguistic segmentation, stemming, fuzzy search, prefix/substring search, ranking or phrase-search guarantee. Continuous Myanmar prose without delimiters can remain one token. NULL contributes no tokens. A repeated token contributes one membership per row.

Bounds: source text at most 1 MiB, distinct tokens per row at most 1024, normalized token at most 256 UTF-8 bytes, query input at most 1024 bytes and exactly one token occurrence. Invalid indexed rows reject the transaction and never publish partial results. Unindexed MATCH reports the same tokenization limit error on evaluated rows. Limits are explicit rather than silent truncation.

Each normalized token routes through domain-separated BLAKE2b-512 truncated to a u64 key; the routing key is not the token identity. The persisted B+ root maps keys to singleton row IDs or independently bounded u64 posting B+ trees. Multiple tokens of one row with the same routing hash create one route membership; every candidate row is checked against its actual normalized token set. Equality is collision-safe. Metadata counts are route memberships and distinct hash buckets, not unique linguistic token counts. Sorted hash builds reuse authenticated encrypted temporary runs and bounded 1024-element chunks. No plaintext spill. Mutation changes route memberships atomically with the row, including same-route token changes; REINDEX and integrity validation recompute mappings.

Catalog descriptor ATCAT009 adds full-text key kind 3, no partial predicate, uniqueness, included payload or more than one column. Existing catalogs remain readable; pre-ATCAT009 readers reject the new descriptor and must not be used to write it. Explicit DROP removes the descriptor and index, not table rows. Encrypted compaction/backup/restore and explicit selected-generation recovery preserve full-text indexes through existing verified mechanisms.

Remote MATCH and CREATE FULLTEXT INDEX are deliberately denied at the secure server boundary; use embedded SQL or the native Rust API `RelDb::scan_fulltext_match` with a streaming callback. An early-stopped cursor does not prove all index mappings; full integrity check remains necessary. Raw files may use ordinary CRC integrity; for hostile storage use the authenticated encrypted format and independently trusted rollback anchor.
