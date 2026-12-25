# Bounded indexed INNER JOIN (0.4.0)

Actual embedded inner equi-join between two existing tables. The right side is the persistent unsigned primary ID; the left side must be INTEGER or UNSIGNED (including the implicit primary ID). Nonnegative signed keys compare exactly to unsigned primary IDs; negative and NULL keys do not match. Missing right rows do not match. Duplicate left references emit one row per matching left row. The right primary key is unique. Typed values and Unicode text are returned without conversion.

```sql
SELECT people.id, people.name, departments.name
FROM people INNER JOIN departments ON people.department_id = departments.id
WHERE departments.name = ? ORDER BY people.id ASC LIMIT ?;
EXPLAIN SELECT people.id, departments.name
FROM people JOIN departments ON departments.id = people.department_id;
```

Qualified projections required (or SELECT * expands both qualified column sets). Supports one qualified WHERE condition on either table using existing typed filter operators, and LIMIT; explicit ordering only left.id ASC. Prepared values remain typed data. Both ON orientations accepted. Unknown table/column, incompatible key type, unqualified projection, right nonprimary join key, aliases, self joins, more than two tables, LEFT/RIGHT/FULL/CROSS joins, aggregate joins, compound predicates and arbitrary ORDER BY are rejected. New AST is explicitly denied by remote TLS, including EXPLAIN, until both-table ACL and remote resource semantics are approved.

Execution uses bounded left B+ range batches of at most 256 rows and at most 16 MiB accounted batch storage (including conservative per-row overhead). On budget rollover the next scan resumes exactly at the deferred row's key, and u64 overflow is guarded. Right lookup is an actual B+ primary lookup for each uncached eligible key, not a full-table scan; unmatched results are skipped. The right table is immutable within the query; a query-local cache of exact rows and misses is bounded to 1,024 entries and 8 MiB conservative payload/overhead accounting. Oversize rows or entries beyond budget are not cached. Nothing is reused across transactions. A conservative 16 MiB projected-row allocation bound is checked before clones (including duplicate projected columns). One left input row exceeding batch budget is rejected; retained batch plus bounded query cache, transient row, one right row, output and existing engine cache imply this is not a hard process-memory maximum. No plaintext spill, no materialized join result. Results emitted incrementally and remain provisional until the atomic script's transaction event. Callback errors roll back writes in the script. No full SQL JOIN, arbitrary ordering, join optimizer, distributed join or cross-platform runtime claim.
