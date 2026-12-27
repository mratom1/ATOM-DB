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

## Multi-engine matrix (development benchmark, isolated disposable environment only)
Same logical primary key + 64-byte zero-padded payload, 10,000 seeded point queries, exact full scan. Build the native example with `cargo build --release --locked --example packed_raw_bench`. The comparative C and Python harnesses are in `matrix/`. Use a private disposable Linux machine; never run against a production database or a shared directory. The script creates new temporary data directories, starts localhost-only disposable servers, stops them and removes only its temporary data. Debian packages may be extracted to a local prefix following the distro package repository (signed metadata), or equivalent installed binaries may be used by editing the harness paths. The run shown used Debian trixie releases SQLite 3.46.1, LMDB 0.9.31, RocksDB 9.10, PostgreSQL 17.12, MariaDB 11.8.9, Oracle MySQL 8.4.13, MongoDB 7.0.14, DuckDB 2.0.1. MongoDB 8 failed CPU topology startup in this VM. Use official archives and verify published signatures/checksums for vendor binaries; install Python packages into an isolated prefix.

Compile harnesses with native development headers and link libraries:
```sh
# Set PREFIX to an extracted Debian prefix and TOOLS to this matrix directory.
gcc -O3 "$TOOLS/sqlite_exact.c" -Wl,-l:libsqlite3.so.0 -o "$TOOLS/sqlite_exact"
gcc -O3 -I"$PREFIX/usr/include" "$TOOLS/lmdb_bench.c" -L"$PREFIX/usr/lib/x86_64-linux-gnu" -llmdb -o "$TOOLS/lmdb_bench"
gcc -O3 -I"$PREFIX/usr/include" "$TOOLS/rocks_bench.c" -L"$PREFIX/usr/lib/x86_64-linux-gnu" -lrocksdb -Wl,-rpath-link,"$PREFIX/usr/lib/x86_64-linux-gnu" -o "$TOOLS/rocks_bench"
gcc -O3 -I"$PREFIX/usr/include/postgresql" "$TOOLS/postgres_bench.c" -Wl,-l:libpq.so.5 -o "$TOOLS/postgres_bench"
gcc -O3 -I"$PREFIX/usr/include/mariadb" "$TOOLS/maria_bench.c" -Wl,-l:libmariadb.so.3 -o "$TOOLS/maria_bench"
python3 -m pip install --target "$TOOLS/py" pymongo==4.20.3 duckdb==2.0.1
ATOMDB_MATRIX_ROOT="$PWD" ATOMDB_DEB_PREFIX="$PREFIX" ATOMDB_MATRIX_TOOLS="$TOOLS" bash "$TOOLS/run_matrix.sh" 1000000 all
```
The script expects extracted official MongoDB under `$TOOLS/mongo7/`, MySQL under `$TOOLS/mysql/` (including compatible libaio in prefix), and sufficient free disk. It is not a mandatory engine dependency or installer. Pick a single engine instead of `all` for focused reruns. All comparison results are workload-specific, with different storage accounting and client paths; review BENCHMARKS.md before drawing conclusions. 

မြန်မာ။ ဒီ matrix သည် ATOM DB တည်ဆောက်ရန် dependency မဟုတ်ပါ။ သီးခြား benchmark သာဖြစ်သည်။ Production database၊ အခြား user data မပါသော test computer တွင်သာ run ရန်၊ engine တိုင်း၏ durability ကို ဖွင့်ထားရန်နှင့် source/log များအတိုင်း သက်ဆိုင်ရာ version၊ configuration၊ storage အရွယ်အစားနှင့် cache အချက်များကို မှတ်တမ်းတင်ရန်လိုသည်။
