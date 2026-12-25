# SQL analytics checkpoint (ATOM DB 0.4.0)

Actual single-table aggregate execution in the independent embedded engine, with existing prepared parameters and persistence. No change to storage format. Existing COUNT(*) with no WHERE remains catalog row-count fast path. Other aggregate scans consume streaming rows, reuse the existing primary/numeric/text index planner when suitable, and do not materialize the whole table.

Examples:

```sql
SELECT COUNT(*), COUNT(amount), SUM(amount), AVG(amount), MIN(amount), MAX(amount) FROM sales;
SELECT department, COUNT(*), SUM(amount) FROM sales WHERE amount >= 0
  GROUP BY department HAVING SUM(amount) > 10 ORDER BY department ASC LIMIT 50;
EXPLAIN SELECT department, SUM(amount) FROM sales WHERE amount >= 0 GROUP BY department;
```

COUNT(*) counts all matching rows; COUNT(column) counts non-null values. SUM/AVG/MIN/MAX skip NULL and produce NULL when no non-null value exists. A global aggregate on no matching rows returns one result row (unless LIMIT 0 or HAVING excludes it). GROUP BY on no rows yields no groups. Grouped NULLs form a single group. GROUP BY is one scalar column, exact typed equality; text and blob are binary/UTF-8 byte ordered, not language collation. Finite real values compare numerically, including signed zero equality. MIN/MAX supports the same typed ordering. SUM/AVG are numeric only. Integer sums are accumulated with signed/unsigned 128-bit checked arithmetic and SUM rejects results exceeding the declared 64-bit output type. AVG returns floating point; real summation is finite f64 arithmetic and approximate, not exact decimal. Overflow errors are explicit rather than silent wrap/saturation. No custom SQL engine dependency.

HAVING accepts only a projected expression (group column or exact aggregate expression) and comparison (=, <, <=, >, >=) with a typed literal or prepared value. The aggregate output is filtered after full reduction. Explicit ORDER BY is supported on the group column ASC/DESC; ordinary SELECT keeps prior id ASC behavior. LIMIT applies to emitted groups, after HAVING and order. No alias, multi-column group, DISTINCT, JOIN, general ORDER BY, arbitrary nested expression or external spill in this checkpoint. GROUP BY without an aggregate is explicitly rejected.

Memory: global aggregate keeps one state vector. Grouped queries use a BTreeMap, bounded to 32 MiB conservative accounting of group blocks, vectors and retained text/blob payloads; maximum 65,536 group entries, 32 projected expressions, 1 MiB each retained group key/extremum. The byte limit can stop earlier than the group limit. A row is still subject to existing core maximum value size, plus bounded output/transient allocations; the accounting is not a hard total process RAM ceiling. No plaintext disk staging or spill; oversized state fails the entire atomic script explicitly. Emitted results are provisional until final transaction event.

EXPLAIN exposes actual selected input path and STREAMING AGGREGATE or BOUNDED B-TREE GROUP AGGREGATE. The new analytical AST is deliberately denied on the remote TLS surface until its authorization boundary and execution deadlines are independently verified for remote use. The existing remote ordinary SELECT (including COUNT(*) fast path) remains available. No claims of production OLAP/parallel execution/distributed analytics.
