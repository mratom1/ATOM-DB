"""Fail closed on missing, duplicate or incorrect exact-verification receipts."""
import json
import math
import sys

EXPECTED = {
    "atom": {"packed", "raw"},
    "sqlite": {"sqlite"},
    "lmdb": {"LMDB"},
    "rocks": {"RocksDB uncompressed", "RocksDB Snappy"},
    "postgres": {"PostgreSQL 17.12"},
    "maria": {"MariaDB 11.8.9 InnoDB"},
    "mysql": {"MySQL 8.4.13 InnoDB"},
    "mongo": {"MongoDB 7.0.14 WiredTiger Snappy"},
    "duck": {"DuckDB 2.0.1"},
}


def validate(engine, n, lines):
    seen = set()
    for line in lines:
        line = line.strip()
        if not line:
            continue
        if line.startswith("{"):
            row = json.loads(line)
            # Ancillary file/directory accounting is not a verification receipt.
            if "records" not in row and "exact_verified" not in row and "verified_records" not in row:
                if not any(k.startswith("physical_") for k in row):
                    raise ValueError("unexpected ancillary JSON")
                continue
            identity = "sqlite" if "sqlite_version" in row else row["engine"]
            size = row.get("data_bytes", row.get("file_bytes"))
            elapsed = row.get("insert_s", row.get("insert_seconds"))
            verified = row.get("exact_verified", row.get("verified_records"))
            records = row["records"]
        elif line.startswith("mode="):
            row = dict(v.split("=", 1) for v in line.split())
            identity = row["mode"]
            size, elapsed, verified, records = int(row["bytes"]), float(row["insert_s"]), int(row["exact_verified"]), int(row["records"])
        else:
            raise ValueError(f"unexpected stdout: {line[:120]}")
        if identity not in EXPECTED[engine] or identity in seen:
            raise ValueError(f"unexpected or duplicate receipt: {identity}")
        if verified != n or records != n or not isinstance(size, (float, int)) or size <= 0:
            raise ValueError("incorrect exact count or file size")
        if not isinstance(elapsed, (float, int)) or not math.isfinite(elapsed) or elapsed < 0:
            raise ValueError("invalid timing")
        seen.add(identity)
    if seen != EXPECTED[engine]:
        raise ValueError(f"missing receipts: {EXPECTED[engine] - seen}")


if __name__ == "__main__":
    try:
        with open(sys.argv[3], encoding="utf-8") as f:
            validate(sys.argv[1], int(sys.argv[2]), f)
    except (ValueError, KeyError, TypeError, OSError, IndexError) as e:
        print(f"receipt validation failed: {e}", file=sys.stderr)
        sys.exit(1)
