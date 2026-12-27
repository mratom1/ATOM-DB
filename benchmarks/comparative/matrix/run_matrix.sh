#!/usr/bin/env bash
set -euo pipefail
root="${ATOMDB_MATRIX_ROOT:-$PWD}"
cd "$root"
N="${1:-1000000}"
ENGINE="${2:-all}"
P="${ATOMDB_DEB_PREFIX:-$root/apt-local/prefix}"; export LD_LIBRARY_PATH="$P/usr/lib/x86_64-linux-gnu"
PG="$P/usr/lib/postgresql/17/bin"; M="$P/usr/sbin/mariadbd"; C="$P/usr/bin/mariadb"
T="${ATOMDB_MATRIX_TOOLS:-$(cd "$(dirname "$0")" && pwd)}"
B="${ATOMDB_MATRIX_TEMP:-$root/bench-temp}"
mkdir -p "$B"
d=""
cleanup(){ if [[ -n "${d:-}" && "$d" == "$B/"* ]];then rm -rf "$d";fi; }
trap cleanup EXIT
newdir(){ cleanup; d=$(mktemp -d "$B/${1}.XXXXXX"); }
run(){
 case "$1" in
 atom)
   newdir atom
   "${ATOMDB_RAW_BENCH:-$root/target/release/examples/packed_raw_bench}" "$N" "$d" packed
   "${ATOMDB_RAW_BENCH:-$root/target/release/examples/packed_raw_bench}" "$N" "$d" raw
   ;;
 sqlite)
   newdir sqlite
   "$T/sqlite_exact" "$d/kv.sqlite" "$N" 10000
   ;;
 lmdb)
   newdir lmdb
   "$T/lmdb_bench" "$d" "$N" 0
   ;;
 rocks)
   newdir rocks
   "$T/rocks_bench" "$d/uncompressed" "$N" 0 0
   "$T/rocks_bench" "$d/snappy" "$N" 0 1
   ;;
 postgres)
   newdir pg; mkdir "$d/data"
   "$PG/initdb" -D "$d/data" -L "$P/usr/share/postgresql/17" --locale=C --encoding=UTF8 --auth=trust --no-instructions > "$d/init.log" 2>&1
   "$PG/pg_ctl" -D "$d/data" -l "$d/server.log" -o "-c listen_addresses=127.0.0.1 -c port=55432 -c unix_socket_directories='' -c max_connections=10 -c shared_buffers=8MB -c fsync=on -c synchronous_commit=on -c full_page_writes=on" -w start >&2
   if "$T/postgres_bench" "host=127.0.0.1 port=55432 dbname=postgres user=agent" "$N" 0; then status=0; else status=$?; fi
   "$PG/pg_ctl" -D "$d/data" -m fast -w stop >&2
   printf '{"engine":"PostgreSQL 17.12","physical_cluster_bytes":%s}\n' "$(du -sb "$d/data" | cut -f1)"
   (( status==0 ))
   ;;
 maria)
   newdir maria; mkdir "$d/data"
   "$P/usr/bin/mariadb-install-db" --no-defaults --basedir="$P/usr" --datadir="$d/data" --auth-root-authentication-method=normal --skip-test-db --user=agent > "$d/init.log" 2>&1
   "$M" --no-defaults --basedir="$P/usr" --datadir="$d/data" --bind-address=127.0.0.1 --port=53306 --socket='' --pid-file="$d/data/pid" --innodb-buffer-pool-size=32M --innodb-flush-log-at-trx-commit=1 --local-infile=1 --skip-log-bin --log-error="$d/server.log" >&2 &
   pid=$!
   for i in $(seq 1 60); do "$C" --no-defaults -h 127.0.0.1 -P 53306 -u root --protocol=tcp -e 'SELECT 1' >/dev/null 2>&1 && break; sleep .5; done
   "$C" --no-defaults -h 127.0.0.1 -P 53306 -u root --protocol=tcp -e 'CREATE DATABASE bench;' >&2 || { kill -TERM "$pid" 2>/dev/null || true; wait "$pid" || true; return 1; }
   if "$T/maria_bench" 53306 "$d/input.tsv" "$N" 0; then status=0; else status=$?; fi
   kill -TERM "$pid" 2>/dev/null || true; wait "$pid" || true
   printf '{"engine":"MariaDB 11.8.9 InnoDB","physical_ibd_bytes":%s,"physical_db_directory_bytes":%s}\n' "$(stat -c %s "$d/data/bench/kv.ibd")" "$(du -sb "$d/data"|cut -f1)"
   (( status==0 ))
   ;;
 mysql)
   newdir mysql; mkdir "$d/data"
   m=$(find "$T/mysql" -name mysqld -type f|head -1); base=$(dirname "$(dirname "$m")"); cli="$base/bin/mysql"
   "$m" --no-defaults --initialize-insecure --basedir="$base" --datadir="$d/data" > "$d/init.log" 2>&1
   "$m" --no-defaults --basedir="$base" --datadir="$d/data" --bind-address=127.0.0.1 --port=53307 --socket='' --mysqlx=OFF --innodb-buffer-pool-size=32M --innodb-flush-log-at-trx-commit=1 --local-infile=ON --skip-log-bin --pid-file="$d/data/pid" --log-error="$d/server.log" >&2 &
   pid=$!
   for i in $(seq 1 60); do "$cli" --no-defaults -h 127.0.0.1 -P 53307 -u root --protocol=tcp -e 'SELECT 1' >/dev/null 2>&1 && break; sleep .5; done
   "$cli" --no-defaults -h 127.0.0.1 -P 53307 -u root --protocol=tcp -e 'CREATE DATABASE bench; SELECT VERSION();' >&2 || { kill -TERM "$pid" 2>/dev/null || true; wait "$pid" || true; return 1; }
   if BENCH_ENGINE="MySQL 8.4.13 InnoDB" "$T/maria_bench" 53307 "$d/input.tsv" "$N" 0; then status=0; else status=$?; fi
   kill -TERM "$pid" 2>/dev/null || true; wait "$pid" || true
   printf '{"engine":"MySQL 8.4.13 InnoDB","physical_ibd_bytes":%s,"physical_db_directory_bytes":%s}\n' "$(stat -c %s "$d/data/bench/kv.ibd")" "$(du -sb "$d/data"|cut -f1)"
   (( status==0 ))
   ;;
 duck)
   newdir duck
   PYTHONPATH="$T/py" python3 "$T/duck_bench.py" "$d/kv.duckdb" "$N" 0
   ;;
 mongo)
   newdir mongo; mkdir "$d/data"
   m=$(find "$T/mongo7" -name mongod -type f | head -1)
   "$m" --dbpath "$d/data" --bind_ip 127.0.0.1 --port 57017 --nounixsocket --wiredTigerCacheSizeGB 0.25 --logpath "$d/server.log" >&2 &
   pid=$!
   if PYTHONPATH="$T/py" python3 "$T/mongo_bench.py" 57017 "$N" 0; then status=0; else status=$?; fi
   kill -TERM "$pid" 2>/dev/null || true; wait "$pid" || true
   printf '{"engine":"MongoDB 7.0.14","physical_db_directory_bytes":%s}\n' "$(du -sb "$d/data"|cut -f1)"
   (( status==0 ))
   ;;
 *) return 1;;
 esac
 cleanup; d=""
}
if [[ "$ENGINE" == all ]]; then
 for engine in atom sqlite lmdb rocks postgres maria mysql mongo duck; do
   echo "=== $engine, $N records ===" >&2
   if run "$engine";then echo "PASS $engine" >&2;else echo "FAIL $engine" >&2;fi
 done
else run "$ENGINE";fi
