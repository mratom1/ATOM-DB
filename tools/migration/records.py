"""Bounded, explicit-schema CSV/JSONL/JSON array/Parquet import/export for native ATOM DB.

Only base ABI types are supported. Import creates a verified NEW database;
export creates a verified NEW plaintext data file. Neither replaces files.
"""
from __future__ import annotations

import argparse
import base64
import binascii
import csv
import getpass
import hashlib
import io
import json
import math
import os
from pathlib import Path
import re
import stat
import struct
import sys
import tempfile
import threading
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "sdk/python"))
from atomdb import Database, Unsigned

IDENT = re.compile(r"[a-z_][a-z0-9_]{0,62}")
TYPES = {"INTEGER", "UNSIGNED", "REAL", "BOOLEAN", "TEXT", "BLOB"}
SIGNED = re.compile(r"-?(?:0|[1-9][0-9]*)")
UNSIGNED = re.compile(r"0|[1-9][0-9]*")
REAL = re.compile(r"[+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?")
MAX_SCHEMA = 256 * 1024
MAX_RECORD = 16 * 1024 * 1024  # encoded CSV logical record / JSONL line
MAX_VALUE_BYTES = 8 * 1024 * 1024  # decoded total row budget
MAX_BATCH_BYTES = 2 * 1024 * 1024
MAX_BATCH_ROWS = 1024
CSV_LOCK = threading.RLock()

class Cancelled(RuntimeError):
    pass

def _object(pairs):
    out = {}
    for k, v in pairs:
        if k in out:
            raise ValueError("duplicate JSON property")
        out[k] = v
    return out

def _bad_constant(_):
    raise ValueError("nonfinite JSON number")

def _json(text):
    return json.loads(text, object_pairs_hook=_object, parse_constant=_bad_constant)

def _ident(name):
    if not isinstance(name, str) or not IDENT.fullmatch(name):
        raise ValueError("identifiers must be lowercase ASCII SQL identifiers (1-63 characters)")
    return name

def _regular(path):
    path = Path(path).resolve(strict=True)
    if not stat.S_ISREG(path.stat().st_mode):
        raise ValueError("input must be a regular file")
    return path

def _destination(path):
    path = Path(path).absolute()
    if path.exists() or path.is_symlink():
        raise FileExistsError(path)
    return path.parent.resolve(strict=True) / path.name

def load_schema(path):
    with _regular(path).open("rb") as f:
        data = f.read(MAX_SCHEMA + 1)
    if len(data) > MAX_SCHEMA:
        raise ValueError("schema exceeds byte bound")
    return validate_schema(_json(data.decode("utf-8")))

def validate_schema(spec):
    # Reject unknown fields instead of silently ignoring mapping instructions.
    if not isinstance(spec, dict) or set(spec) - {"table", "columns", "indexes"} or not {"table", "columns"} <= set(spec):
        raise ValueError("schema requires table, columns and optional indexes")
    table = _ident(spec["table"])
    cols = spec["columns"]
    if not isinstance(cols, list) or not 2 <= len(cols) <= 257:
        raise ValueError("schema needs id plus 1..256 columns")
    clean = []
    for c in cols:
        if not isinstance(c, dict) or set(c) != {"name", "type", "nullable"}:
            raise ValueError("each column requires name, type and nullable")
        name = _ident(c["name"])
        ty = c["type"]
        if not isinstance(ty, str) or ty not in TYPES or type(c["nullable"]) is not bool:
            raise ValueError("unsupported column type or nullability")
        clean.append({"name": name, "type": ty, "nullable": c["nullable"]})
    if clean[0] != {"name": "id", "type": "UNSIGNED", "nullable": False}:
        raise ValueError("first column must be id UNSIGNED NOT NULL primary key")
    if len({c["name"] for c in clean}) != len(clean):
        raise ValueError("duplicate column name")
    coltypes = {c["name"]: c["type"] for c in clean}
    indexes = spec.get("indexes", [])
    if not isinstance(indexes, list) or len(indexes) > 256:
        raise ValueError("invalid index list")
    parsed = []
    names = set()
    indexed_columns = set()
    for i in indexes:
        if not isinstance(i, dict) or set(i) != {"name", "column", "unique"}:
            raise ValueError("index requires name, column and unique")
        name = _ident(i["name"])
        col = _ident(i["column"])
        if name in names or col in indexed_columns or col == "id" or coltypes.get(col) not in {"TEXT", "INTEGER", "UNSIGNED"} or type(i["unique"]) is not bool:
            raise ValueError("unsupported or duplicate index mapping")
        names.add(name)
        indexed_columns.add(col)
        parsed.append({"name": name, "column": col, "unique": i["unique"]})
    return {"table": table, "columns": clean, "indexes": parsed}

def _base64(value):
    if type(value) is not str:
        raise ValueError("BLOB must be a base64 string")
    try:
        data = base64.b64decode(value, validate=True)
    except (ValueError, binascii.Error) as e:
        raise ValueError("invalid base64 BLOB") from e
    if base64.b64encode(data).decode("ascii") != value:
        raise ValueError("noncanonical base64 BLOB")
    return data

def _convert(value, col, fmt):
    ty = col["type"]
    if fmt == "csv":
        if value == r"\N":
            value = None
        elif ty == "TEXT":
            if value.startswith("\\"):
                if not value.startswith("\\\\"):
                    raise ValueError("leading backslash in CSV TEXT must be escaped")
                value = value[1:]
        elif ty in ("INTEGER", "UNSIGNED"):
            pattern = SIGNED if ty == "INTEGER" else UNSIGNED
            if len(value) > 20 or not pattern.fullmatch(value):
                raise ValueError("invalid integer field")
            value = int(value)
        elif ty == "REAL":
            if len(value) > 128 or not REAL.fullmatch(value):
                raise ValueError("invalid real field")
            value = float(value)
        elif ty == "BOOLEAN":
            if value not in ("true", "false"):
                raise ValueError("Boolean CSV values are true or false")
            value = value == "true"
    if value is None:
        if not col["nullable"]:
            raise ValueError("NULL in nonnullable column")
        return None
    if ty == "INTEGER":
        if type(value) is not int or not -(2**63) <= value < 2**63:
            raise ValueError("invalid signed 64-bit integer")
    elif ty == "UNSIGNED":
        if type(value) is not int or not 0 <= value < 2**64:
            raise ValueError("invalid unsigned 64-bit integer")
        value = Unsigned(value)
    elif ty == "REAL":
        if type(value) not in (float, int):
            raise ValueError("invalid real number")
        try:
            converted = float(value)
        except OverflowError as e:
            raise ValueError("nonfinite real") from e
        if not math.isfinite(converted) or (type(value) is int and converted != value):
            raise ValueError("nonfinite or lossy integer-to-real conversion")
        value = converted
    elif ty == "BOOLEAN":
        if type(value) is not bool:
            raise ValueError("invalid Boolean")
    elif ty == "TEXT":
        if type(value) is not str:
            raise ValueError("invalid text")
        value.encode("utf-8", errors="strict")  # reject lone surrogate escapes
    elif ty == "BLOB":
        if fmt == "parquet":
            if type(value) is not bytes:
                raise ValueError("Parquet BLOB must be binary")
        else:
            value = _base64(value)
    return value

def _row_bytes(row):
    return sum(len(x.encode("utf-8")) if isinstance(x, str) else len(x) if isinstance(x, bytes) else 16 for x in row)

def _row(values, columns, fmt):
    if len(values) != len(columns):
        raise ValueError("field count does not match schema")
    out = tuple(_convert(v, c, fmt) for v, c in zip(values, columns))
    if _row_bytes(out) > MAX_VALUE_BYTES:
        raise ValueError("decoded row exceeds 8 MiB budget")
    return out

def _exact(a, b):
    return len(a) == len(b) and all(type(x) is type(y) and
        (struct.pack(">d", x) == struct.pack(">d", y) if isinstance(x, float) else x == y)
        for x, y in zip(a, b))

class Lines:
    """Raw-byte bounded input; also hashes exact file bytes incrementally."""
    def __init__(self, f):
        self.f = f
        self.digest = hashlib.sha256()
        self.line_number = 0
        self.consumed = 0
    def __iter__(self):
        return self
    def __next__(self):
        remaining = MAX_RECORD - self.consumed
        data = self.f.readline(remaining + 1)
        if not data:
            raise StopIteration
        self.line_number += 1
        if len(data) > remaining:
            raise ValueError(f"encoded record exceeds 16 MiB near line {self.line_number}")
        self.consumed += len(data)
        self.digest.update(data)
        return data.decode("utf-8", errors="strict")
    def reset(self):
        self.consumed = 0

# Parquet's external decoder manages its own memory; these are explicit
# trusted-input metadata, row-group and post-decode bounds, not a sandbox
# or a guarantee about allocations made by a hostile compressed file.
PARQUET_GROUP_BYTES = 64 * 1024 * 1024
PARQUET_FOOTER_BYTES = 16 * 1024 * 1024
PARQUET_BATCH_ROWS = 256

def _arrow():
    try:
        import pyarrow as pa
        import pyarrow.parquet as pq
    except ImportError as e:
        raise RuntimeError("Parquet support requires optional pyarrow") from e
    return pa, pq

def _arrow_schema(columns):
    pa, _ = _arrow()
    types = {"INTEGER": pa.int64(), "UNSIGNED": pa.uint64(), "REAL": pa.float64(),
             "BOOLEAN": pa.bool_(), "TEXT": pa.string(), "BLOB": pa.binary()}
    return pa.schema([pa.field(c["name"], types[c["type"]], nullable=c["nullable"]) for c in columns])

def _file_digest(raw):
    raw.seek(0)
    h = hashlib.sha256()
    while True:
        b = raw.read(1024 * 1024)
        if not b:
            break
        h.update(b)
    raw.seek(0)
    return h

class ParquetInput:
    def __init__(self, f):
        self.f = f
        f.seek(0, os.SEEK_END)
        length = f.tell()
        if length < 12:
            raise ValueError("truncated Parquet file")
        f.seek(length - 8)
        footer = f.read(8)
        size = int.from_bytes(footer[:4], "little")
        if footer[4:] != b"PAR1" or size > PARQUET_FOOTER_BYTES or size > length - 12:
            raise ValueError("Parquet footer length or format outside bounds")
        f.seek(0)
        if f.read(4) != b"PAR1":
            raise ValueError("missing Parquet header")
        self.digest = _file_digest(f)
    def rows(self, columns):
        _, pq = _arrow()
        pf = pq.ParquetFile(self.f, memory_map=False, pre_buffer=False,
                            thrift_string_size_limit=PARQUET_FOOTER_BYTES,
                            thrift_container_size_limit=1_000_000,
                            page_checksum_verification=True, arrow_extensions_enabled=False)
        try:
            if not pf.schema_arrow.equals(_arrow_schema(columns), check_metadata=False):
                raise ValueError("Parquet schema must exactly match scalar manifest types, field order and nullability")
            meta = pf.metadata
            if meta.num_columns != len(columns) or meta.num_row_groups > 1_000_000:
                raise ValueError("Parquet metadata column/group bounds")
            expected = meta.num_rows
            seen = 0
            for i in range(meta.num_row_groups):
                group = meta.row_group(i)
                if group.num_rows > 1_000_000 or group.total_byte_size > PARQUET_GROUP_BYTES:
                    raise ValueError("Parquet row group exceeds declared resource budget")
                uncompressed = sum(group.column(j).total_uncompressed_size for j in range(group.num_columns))
                if uncompressed < 0 or uncompressed > PARQUET_GROUP_BYTES or any(group.column(j).total_uncompressed_size < 0 for j in range(group.num_columns)):
                    raise ValueError("Parquet column sizes outside bound")
                for batch in pf.iter_batches(batch_size=PARQUET_BATCH_ROWS, row_groups=[i], use_threads=False):
                    if batch.num_rows > PARQUET_BATCH_ROWS or batch.nbytes > PARQUET_GROUP_BYTES:
                        raise ValueError("decoded Parquet batch exceeds budget")
                    # Convert one row at a time rather than materializing all
                    # Python objects for the record batch.
                    for j in range(batch.num_rows):
                        yield _row([batch.column(k)[j].as_py() for k in range(batch.num_columns)], columns, "parquet")
                        seen += 1
            if seen != expected:
                raise ValueError("Parquet metadata row count differs from decoded data")
        finally:
            pf.close()
        if _file_digest(self.f).digest() != self.digest.digest():
            raise ValueError("Parquet file changed while reading")

class JsonArrayInput:
    """Top-level JSON array of manifest objects, streamed even for one huge line."""
    def __init__(self, f):
        self.f = f
        self.digest = hashlib.sha256()
    def bytes(self):
        while True:
            chunk = self.f.read(65536)
            if not chunk:
                break
            self.digest.update(chunk)
            yield from chunk
    def rows(self, columns):
        source = self.bytes()
        names = [c["name"] for c in columns]
        def nonspace():
            for b in source:
                if b not in b" \t\r\n":
                    return b
            return None
        if nonspace() != ord("["):
            raise ValueError("JSON import requires top-level array")
        first = nonspace()
        if first == ord("]"):
            if nonspace() is not None:
                raise ValueError("trailing JSON array bytes")
            return
        while True:
            if first != ord("{"):
                raise ValueError("JSON array item must be an object")
            buf = bytearray(b"{")
            stack = [ord("}")]
            string = False
            escape = False
            for b in source:
                if len(buf) >= MAX_RECORD:
                    raise ValueError("JSON array record exceeds 16 MiB")
                buf.append(b)
                if string:
                    if escape:
                        escape = False
                    elif b == ord("\\"):
                        escape = True
                    elif b == ord('"'):
                        string = False
                    continue
                if b == ord('"'):
                    string = True
                elif b in (ord("{"), ord("[")):
                    if len(stack) >= 64:
                        raise ValueError("JSON array record nesting bound")
                    stack.append(ord("}") if b == ord("{") else ord("]"))
                elif b in (ord("}"), ord("]")):
                    if not stack or b != stack.pop():
                        raise ValueError("mismatched JSON array record delimiters")
                    if not stack:
                        break
            if stack or string or escape:
                raise ValueError("truncated JSON array record")
            obj = _json(buf.decode("utf-8", errors="strict"))
            if not isinstance(obj, dict) or set(obj) != set(names):
                raise ValueError("JSON object keys must exactly match schema names")
            yield _row([obj[name] for name in names], columns, "json")
            sep = nonspace()
            if sep == ord("]"):
                if nonspace() is not None:
                    raise ValueError("trailing JSON array bytes")
                return
            if sep != ord(","):
                raise ValueError("invalid JSON array item separator")
            first = nonspace()

def _input(raw, fmt):
    return ParquetInput(raw) if fmt == "parquet" else JsonArrayInput(raw) if fmt == "json" else Lines(raw)

def _records(lines, columns, fmt):
    names = [c["name"] for c in columns]
    if fmt in ("json", "parquet"):
        yield from lines.rows(columns)
    elif fmt == "csv":
        with CSV_LOCK:
            limit = csv.field_size_limit(MAX_RECORD)
            try:
                reader = csv.reader(lines, strict=True)
                try:
                    if next(reader) != names:
                        raise ValueError("CSV header must exactly match ordered schema names")
                except StopIteration as e:
                    raise ValueError("CSV header required") from e
                except csv.Error as e:
                    raise ValueError("malformed CSV header") from e
                lines.reset()
                while True:
                    try:
                        vals = next(reader)
                    except StopIteration:
                        break
                    except csv.Error as e:
                        raise ValueError(f"malformed CSV near line {lines.line_number}") from e
                    try:
                        yield _row(vals, columns, fmt)
                    except (ValueError, UnicodeError) as e:
                        raise ValueError(f"invalid CSV record near line {lines.line_number}: {e}") from e
                    finally:
                        lines.reset()
            finally:
                csv.field_size_limit(limit)
    elif fmt == "jsonl":
        for line in lines:
            try:
                obj = _json(line)
                if not isinstance(obj, dict) or set(obj) != set(names):
                    raise ValueError("JSONL object keys must exactly match schema names")
                yield _row([obj[n] for n in names], columns, fmt)
            except (ValueError, UnicodeError, RecursionError) as e:
                raise ValueError(f"invalid JSONL line {lines.line_number}: {e}") from e
            finally:
                lines.reset()
    else:
        raise ValueError("format must be csv, jsonl, json or parquet")

def _cancel(cancel):
    if cancel is not None and cancel():
        raise Cancelled("record migration cancelled")

def _chunks(rows, columns, cancel):
    batch = []
    size = 0
    max_rows = min(MAX_BATCH_ROWS, max(1, 40000 // (len(columns) + 1)))
    for row in rows:
        _cancel(cancel)
        n = _row_bytes(row)
        if batch and (len(batch) >= max_rows or size + n > MAX_BATCH_BYTES):
            yield batch
            batch = []
            size = 0
        batch.append(row)
        size += n
    if batch:
        yield batch

def _credentials(password, key, plaintext):
    if password is None:
        if not plaintext or key is not None:
            raise ValueError("explicit plaintext opt-out required; key file requires password")
    elif not isinstance(password, bytes) or not 1 <= len(password) <= 1024 or plaintext:
        raise ValueError("password must contain 1..1024 bytes; do not combine with plaintext")
    if key is not None and (not isinstance(key, bytes) or len(key) != 32):
        raise ValueError("key file must contain exactly 32 bytes")

def _publish(stage, destination):
    with stage.open("r+b") as f:
        os.fsync(f.fileno())
    # Atomic no-clobber publication; no fallback to a destructive replace.
    os.link(stage, destination)
    if os.name == "posix":
        fd = os.open(destination.parent, os.O_RDONLY | os.O_DIRECTORY)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)

def _verify_schema(db, spec, *, verify_indexes=False):
    cols = []
    db.each("DESCRIBE " + spec["table"], (), cols.append)
    expected = [(c["name"], c["type"], c["nullable"], i == 0) for i, c in enumerate(spec["columns"])]
    if [r[:4] for r in cols] != expected:
        raise ValueError("native table columns, types, or nullability do not match manifest")
    if verify_indexes:
        indexes = []
        db.each("SHOW INDEXES FROM " + spec["table"], (), indexes.append)
        got = sorted((r[0], r[2], r[3]) for r in indexes)
        expected_indexes = sorted((i["name"], i["column"], i["unique"]) for i in spec["indexes"])
        if got != expected_indexes:
            raise ValueError("native index metadata does not match manifest")

def import_records(source, destination, spec, fmt, library=None, *, password=None, key=None,
                   plaintext=False, progress=print, cancel=None):
    """Copy then reopen and exactly verify all records; publish only new file."""
    spec = validate_schema(spec)
    _credentials(password, key, plaintext)
    if fmt not in ("csv", "jsonl", "json", "parquet"):
        raise ValueError("format must be csv, jsonl, json or parquet")
    source = _regular(source)
    destination = _destination(destination)
    table = spec["table"]
    cols = spec["columns"]
    names = ",".join(c["name"] for c in cols)
    definition = "id UNSIGNED PRIMARY KEY," + ",".join(c["name"] + " " + c["type"] + ("" if c["nullable"] else " NOT NULL") for c in cols[1:])
    slot = "(" + ",".join("?" for _ in cols) + ")"
    count = 0
    ordered = True
    last = None
    with source.open("rb") as raw, tempfile.TemporaryDirectory(prefix=".atomdb-records-", dir=destination.parent) as tmp:
        stage = Path(tmp) / "verified.atomdb"
        lines = _input(raw, fmt)
        with Database(library, stage, create=True, password=password, key=key) as db:
            db.execute(f"CREATE TABLE {table} ({definition})")
            rows = _records(lines, cols, fmt)
            try:
                for batch in _chunks(rows, cols, cancel):
                    for row in batch:
                        if last is not None and row[0] <= last:
                            ordered = False
                        last = row[0]
                    db.execute(f"INSERT INTO {table} ({names}) VALUES " + ",".join([slot]*len(batch)), tuple(x for row in batch for x in row))
                    previous = count
                    count += len(batch)
                    if previous//16384 != count//16384:
                        progress(f"{table}: {count} records copied")
            finally:
                rows.close()
            for idx in spec["indexes"]:
                _cancel(cancel)
                db.execute(f"CREATE {'UNIQUE ' if idx['unique'] else ''}INDEX {idx['name']} ON {table}({idx['column']})")
        first_hash = lines.digest.hexdigest()
        raw.seek(0)
        lines = _input(raw, fmt)
        with Database(library, stage, password=password, key=key) as db:
            _verify_schema(db, spec, verify_indexes=True)
            verified = 0
            last = None
            rows = _records(lines, cols, fmt)
            try:
                for batch in _chunks(rows, cols, cancel):
                    if ordered:
                        # Exact streamed comparison; no result-list materialization.
                        i = 0
                        def compare(actual):
                            nonlocal i
                            if i >= len(batch) or not _exact(actual, batch[i]):
                                raise ValueError("native ordered row verification failed")
                            i += 1
                        query = f"SELECT {names} FROM {table}" + (" WHERE id > ?" if last is not None else "") + f" ORDER BY id LIMIT {len(batch)}"
                        db.each(query, () if last is None else (last,), compare)
                        if i != len(batch):
                            raise ValueError("native verification row count mismatch")
                        last = batch[-1][0]
                    else:
                        # Arbitrary input order: verify by immutable unsigned ID.
                        for expected in batch:
                            _cancel(cancel)
                            got = 0
                            def compare(actual):
                                nonlocal got
                                if got or not _exact(actual, expected):
                                    raise ValueError("native point row verification failed")
                                got += 1
                            db.each(f"SELECT {names} FROM {table} WHERE id=?", (expected[0],), compare)
                            if got != 1:
                                raise ValueError("native point row missing")
                    previous = verified
                    verified += len(batch)
                    if previous//16384 != verified//16384:
                        progress(f"{table}: {verified} records verified")
            finally:
                rows.close()
            if verified != count or first_hash != lines.digest.hexdigest():
                raise ValueError("source changed during import or verification count mismatch")
            _cancel(cancel)
            if db.check() != (1, count):
                raise ValueError("native database/index integrity totals differ")
        _cancel(cancel)
        if os.name == "posix":
            stage.chmod(0o600)
        _publish(stage, destination)
    return {"table": table, "records": count, "source_sha256": first_hash,
            "ordered_input": ordered, "bytes": destination.stat().st_size}

def _wire_value(value, col, fmt):
    if value is None:
        if not col["nullable"]:
            raise ValueError("native NULL violates manifest")
        return r"\N" if fmt == "csv" else None
    t = col["type"]
    required = {"INTEGER": int, "UNSIGNED": Unsigned, "REAL": float,
                "BOOLEAN": bool, "TEXT": str, "BLOB": bytes}[t]
    if type(value) is not required:
        raise ValueError("native value type differs from manifest")
    if t == "BLOB":
        return value if fmt == "parquet" else base64.b64encode(value).decode("ascii")
    if t == "REAL" and not math.isfinite(value):
        raise ValueError("native nonfinite real")
    if fmt in ("jsonl", "json", "parquet"):
        return value
    if t == "BOOLEAN":
        return "true" if value else "false"
    if t == "TEXT":
        return "\\" + value if value.startswith("\\") else value
    return str(value)

def export_records(source, destination, spec, fmt, library=None, *, password=None, key=None,
                   plaintext=False, allow_plaintext_export=False, progress=print, cancel=None):
    """Stream one explicit-schema table from native DB to a new plaintext file."""
    spec = validate_schema(spec)
    _credentials(password, key, plaintext)
    if not allow_plaintext_export:
        raise ValueError("export is plaintext; explicit allow_plaintext_export required")
    if fmt not in ("csv", "jsonl", "json", "parquet"):
        raise ValueError("format must be csv, jsonl, json or parquet")
    source = _regular(source)
    destination = _destination(destination)
    table = spec["table"]
    cols = spec["columns"]
    names = [c["name"] for c in cols]
    projection = ",".join(names)
    query = f"SELECT {projection} FROM {table} ORDER BY id"
    count = 0
    with Database(library, source, password=password, key=key) as db, tempfile.TemporaryDirectory(prefix=".atomdb-export-", dir=destination.parent) as tmp:
        stage = Path(tmp) / "verified.records"
        _verify_schema(db, spec)
        with os.fdopen(os.open(stage, os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0), 0o600), "wb") as out:
            def csv_record(values):
                buf = io.StringIO(newline="")
                csv.writer(buf, lineterminator="\r\n").writerow(values)
                return buf.getvalue()
            if fmt == "csv":
                out.write(csv_record(names).encode("utf-8"))
            elif fmt == "json":
                out.write(b"[\n")
            writer = None
            batch = []
            batch_bytes = 0
            if fmt == "parquet":
                pa, pq = _arrow()
                schema = _arrow_schema(cols)
                writer = pq.ParquetWriter(out, schema, compression="zstd",
                                          use_dictionary=False, write_page_checksum=True,
                                          write_batch_size=PARQUET_BATCH_ROWS)
            def flush():
                nonlocal batch, batch_bytes
                if not batch:
                    return
                arrays = [pa.array([r[i] for r in batch], type=schema.field(i).type) for i in range(len(cols))]
                writer.write_batch(pa.RecordBatch.from_arrays(arrays, schema=schema))
                batch=[];batch_bytes=0
            def write(row):
                nonlocal count, batch_bytes
                _cancel(cancel)
                if len(row) != len(cols) or _row_bytes(row) > MAX_VALUE_BYTES:
                    raise ValueError("native row exceeds exporter bounds")
                fields = [_wire_value(v, c, fmt) for v,c in zip(row,cols)]
                if fmt == "parquet":
                    n = _row_bytes(row)
                    if batch and (len(batch) >= PARQUET_BATCH_ROWS or batch_bytes+n > MAX_BATCH_BYTES):
                        flush()
                    batch.append(fields);batch_bytes+=n
                else:
                    text = csv_record(fields) if fmt == "csv" else json.dumps(dict(zip(names, fields)), ensure_ascii=False, allow_nan=False, separators=(",", ":")) + "\n"
                    data = text.encode("utf-8")
                    if len(data) > MAX_RECORD:
                        raise ValueError("export record exceeds encoded record bound")
                    if fmt == "json" and count:
                        out.write(b",\n")
                    out.write(data)
                count += 1
                if count % 16384 == 0:
                    progress(f"{table}: {count} records exported")
            try:
                db.each(query, (), write)
                if writer is not None:
                    flush()
                elif fmt == "json":
                    out.write(b"]\n")
            finally:
                if writer is not None:
                    writer.close()
            out.flush()
            os.fsync(out.fileno())
        with stage.open("rb") as raw:
            verified_lines = _input(raw, fmt)
            records = _records(verified_lines, cols, fmt)
            verified = 0
            def verify(actual):
                nonlocal verified
                _cancel(cancel)
                try:
                    expected = next(records)
                except StopIteration as e:
                    raise ValueError("export missing records") from e
                if not _exact(expected, actual):
                    raise ValueError("export roundtrip verification failed")
                verified += 1
            try:
                db.each(query, (), verify)
                if next(records, None) is not None or verified != count:
                    raise ValueError("export record count mismatch")
            finally:
                records.close()
            digest = verified_lines.digest.hexdigest()
        _cancel(cancel)
        _publish(stage, destination)
    return {"table": table, "records": count, "sha256": digest,
            "bytes": destination.stat().st_size}

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("operation", choices=("import", "export"))
    p.add_argument("format", choices=("csv", "jsonl", "json", "parquet"))
    p.add_argument("source")
    p.add_argument("destination")
    p.add_argument("--schema", required=True)
    p.add_argument("--library", help="native library path; otherwise use ATOMDB_NATIVE_LIBRARY or installed SDK")
    p.add_argument("--password-file", help="read exact password bytes from a protected file")
    p.add_argument("--key-file")
    p.add_argument("--plaintext", action="store_true", help="database is not encrypted")
    p.add_argument("--allow-plaintext-export", action="store_true")
    a = p.parse_args()
    if a.plaintext and (a.password_file or a.key_file):
        p.error("plaintext cannot be combined with credential files")
    key = None
    if a.key_file:
        with _regular(a.key_file).open("rb") as f:
            key = f.read(33)
    if a.plaintext:
        password = None
    elif a.password_file:
        with _regular(a.password_file).open("rb") as f:
            password = f.read(1025)
    else:
        password = getpass.getpass("ATOM DB password: ").encode("utf-8")
    try:
        start = time.monotonic()
        options = dict(password=password, key=key, plaintext=a.plaintext, progress=lambda msg: print(msg, file=sys.stderr))
        if a.operation == "export":
            options["allow_plaintext_export"] = a.allow_plaintext_export
            op = export_records
        else:
            op = import_records
        result = op(a.source, a.destination, load_schema(a.schema), a.format, a.library, **options)
        result["elapsed_s"] = round(time.monotonic() - start, 6)
        print(json.dumps(result, ensure_ascii=False))
    except (OSError, ValueError, RuntimeError, KeyboardInterrupt) as e:
        p.exit(1, f"migration failed: {e}\n")

if __name__ == "__main__":
    main()
