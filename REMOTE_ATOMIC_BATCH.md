# Atomic prepared remote batches and optimistic local snapshot writes

## Implemented surfaces

- Distinct TLS command 17 (command 16 retains the prior single-statement policy). Up to 256 nonempty parsed statements within the existing 1 MiB SQL, 1024 parameter and 16 MiB frame limits, cumulative work/deadline/row/byte budgets, one single native relational transaction. Bindings are typed token values; semicolons inside SQL strings are not separators.
- All statements and table dependencies are authorized before execution, including foreign-key dependencies and both tables in joined queries. DDL and transaction control tokens remain denied. In command 17 scoped analytics, sort/DISTINCT, MATCH, AND, join and EXPLAIN ANALYZE are permitted after full table-ID authorization; legacy command 16 retains its prior restrictions.
- On a semantic error or result/work/deadline budget breach, no commit is published. Delivery during execution is provisional; wait for final success. Disconnect/callback cancellation can race committed publication; never automatically retry a write of uncertain outcome.
- For a journal-enabled server the whole batch commits through existing authenticated COW intent journal; no transaction or lock spans requests. It is not general interactive session transactions, long-running server-owned savepoints or full logical WAL.
- RawSnapshot and RelSnapshot expose `commit_if_current`: obtain snapshot, read/compute outside the writer lock, validate exact database generation and commit under lock. Conflict returns `Ok(None)` and never executes the callback; caller must take a fresh snapshot and recompute. This conservatively detects every intervening committed modification including disjoint tables, preventing write skew, phantoms and lost updates. Existing readers retain old committed versions. No parallel physical writers, per-record conflict resolution or background version GC; journaled relational writes retain existing journal ordering.

## Developer integration

Rust: `RelClient::execute_batch(sql, params, max_rows, max_bytes, visit)`.
C: `atomdb_remote_batch` (see include/atomdb.h). A library missing the symbol is not compatible with this feature. Python:
```python
from atomdb import connect_remote, Unsigned
# Provision your trusted TLS certificate, server account and per-account key
# separately. Variables below refer to the developer's own credentials.
with connect_remote(address, hostname, ca_file, username, password,
                    db_identity=database_id, private_key_der=key_der,
                    require_pq_cert=True) as db:
    rows = []
    db.execute_batch(
        "INSERT INTO items VALUES(?,?); SELECT label FROM items WHERE id=?",
        (Unsigned(1), "မင်္ဂလာပါ", Unsigned(1)), rows.append)
    print(rows)  # only consume as committed after successful return
```
Other language batch convenience wrappers remain pending; existing single statement SDK calls are unchanged.

## Source and tests

`src/sql.rs`, `src/remote_sql.rs`, `src/server.rs`, `src/snapshot.rs`, `src/ffi.rs`, `include/atomdb.h`, `sdk/python/atomdb.py`. Integration tests: `tests/relational_tls_server.rs`, `tests/snapshot.rs`, and `tools/qa/sdk_remote_e2e.py`. See REPOSITORY_AUDIT.md for actually executed test results and verified artifacts.
