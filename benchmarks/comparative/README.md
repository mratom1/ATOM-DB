# SQLite direct comparison (independent benchmark only)
SQLite is used only as a comparator, never linked into ATOM DB. C harness uses SQLite's native C API, prepared statements, INTEGER PRIMARY KEY and 64-byte BLOB (8-byte key LE + zeros). Same sorted keys, seeded xorshift sequence, 10,000 random point queries, 4096-byte pages, one transaction and durability enabled (DELETE rollback journal, synchronous FULL). Cache budget 8 MiB versus ATOM DB 0.1.0's current lack of an explicit page cache. Both use OS cache; cold-cache not measured. SQLite COUNT + PRAGMA integrity_check; ATOM DB checks reachable structural integrity and counts. SQLite SQL statement work and ATOM DB direct storage API differ, so these are matched synthetic workloads, not proof of superiority in general.

Reproduce on Linux with system libsqlite3 installed:
```
cc -O3 -Wall -Wextra sqlite_compare.c /usr/lib/x86_64-linux-gnu/libsqlite3.so.0 -o sqlite_compare
# Use NEW file; retire only disposable synthetic test data yourself.
./sqlite_compare test.sqlite3 100000 10000
```
Run each size on same hardware separately. No PostgreSQL or MongoDB benchmark yet: their servers are not installed on this environment. No estimates presented as measured results.

## မြန်မာလို အနှစ်ချုပ်

တူညီသော hardware၊ record size၊ durability နှင့် indexing အောက်တွင် database များကို နှိုင်းယှဉ်ပါ။ Command/config ကို ပြန်စမ်းနိုင်အောင် ထိန်းပါ။
