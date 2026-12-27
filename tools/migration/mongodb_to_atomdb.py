"""Discover ordinary MongoDB collections and migrate losslessly to native ATOM DB.

The source must be an identified MongoDB 5+ replica set. All document reads,
including verification, use one server snapshot session. Raw BSON is preserved
byte-for-byte (including BSON types, field order and the original _id). Native
ATOM DB provides synthetic unsigned IDs plus an exact BSON-ID digest index.
MongoDB query/update semantics, validators, secondary indexes, views, triggers,
TTL, shard configuration and server semantics are not emulated. Mapped migration
must therefore be explicitly approved; it is not an application cutover.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import ipaddress
import os
import re
import struct
import tempfile
import time
from pathlib import Path
from urllib.parse import parse_qsl

from pymongo import MongoClient
from pymongo.read_preferences import ReadPreference
from pymongo.errors import ConfigurationError, InvalidURI
from pymongo.uri_parser import parse_uri
from bson import json_util
from bson.codec_options import CodecOptions
from bson.raw_bson import RawBSONDocument

from sqlite_to_atomdb import Database, Unsigned, exact_rows

# A MongoDB document can be exactly 16 MiB. Native row payload is slightly
# smaller; split large values into two bounded rows without dropping bytes.
MAX_BSON = 16 * 1024 * 1024
INLINE = 8 * 1024 * 1024
RAW = CodecOptions(document_class=RawBSONDocument)
RESERVED_DATABASES = {'admin', 'config', 'local'}


def _transport_tls(dsn, allow_plaintext_loopback=False):
    """Reject insecure URI options before opening a source connection."""
    if not isinstance(dsn, str) or not dsn.startswith(('mongodb://', 'mongodb+srv://')):
        raise ValueError('invalid MongoDB source URI')
    # Inspect query options before DNS/SRV lookup or opening a connection.
    query = dsn.partition('?')[2].replace(';', '&')
    options = {}
    for key, value in parse_qsl(query, keep_blank_values=True):
        k = key.lower()
        if k in options and options[k] != value.lower():
            raise ValueError('conflicting MongoDB URI option')
        options[k] = value.lower()
    insecure = {'tlsinsecure', 'tlsallowinvalidcertificates', 'tlsallowinvalidhostnames',
                'tlsdisableocspendpointcheck', 'tlsdisablecertificaterevocationcheck'}
    if any(options.get(k, 'false') != 'false' for k in insecure):
        raise ValueError('insecure MongoDB TLS option rejected')
    if 'tls' in options and 'ssl' in options and options['tls'] != options['ssl']:
        raise ValueError('conflicting MongoDB TLS options')
    tls = options.get('tls', options.get('ssl', 'true'))
    if tls not in ('true', 'false'):
        raise ValueError('invalid MongoDB TLS mode')
    if tls == 'true':
        return True
    if not allow_plaintext_loopback or not dsn.startswith('mongodb://'):
        raise ValueError('MongoDB requires verified TLS; plaintext remote source rejected')
    try:
        parsed = parse_uri(dsn)
        hosts = parsed['nodelist']
        loopback = len(hosts) == 1 and ipaddress.ip_address(hosts[0][0]).is_loopback
        direct = parsed['options'].get('directConnection', False) is True
    except Exception:
        raise ValueError('invalid plaintext MongoDB loopback URI') from None
    if not loopback or not direct:
        raise ValueError('plaintext MongoDB fixture requires a literal loopback IP and directConnection=true')
    return False


def connect(dsn, *, allow_plaintext_loopback=False):
    """Verified TLS required; only explicit literal-loopback fixtures opt out."""
    tls = _transport_tls(dsn, allow_plaintext_loopback)
    kwargs = {'serverSelectionTimeoutMS': 10000, 'read_preference': ReadPreference.PRIMARY, 'tls': tls}
    if tls:
        kwargs.update(tlsAllowInvalidCertificates=False, tlsAllowInvalidHostnames=False)
    try:
        return MongoClient(dsn, **kwargs)
    except (ConfigurationError, InvalidURI, ValueError) as exc:
        raise ValueError('invalid MongoDB connection or TLS configuration (' + type(exc).__name__ + ')') from None


def _database(client, database=None):
    db = client.get_database(database) if database is not None else client.get_default_database()
    if db.name in RESERVED_DATABASES:
        raise ValueError('internal MongoDB databases are not migration sources')
    return db


def _json(value):
    return json.loads(json_util.dumps(value, json_options=json_util.CANONICAL_JSON_OPTIONS))


def _source_catalog(db):
    """Preserve catalog metadata and source identity without reading records."""
    catalog = []
    for obj in sorted(db.list_collections(), key=lambda x: x['name']):
        info = {'collection': obj, 'indexes': []}
        if obj.get('type') != 'view':
            info['indexes'] = sorted(db[obj['name']].list_indexes(), key=lambda x: x['name'])
        catalog.append(info)
    return catalog


def _target_name(source, used):
    stem = re.sub(r'[^a-z0-9_]', '_', source.lower())[:37]
    base = 'mongo_' + stem + '_' + hashlib.sha256(source.encode('utf8')).hexdigest()[:12]
    target = base
    counter = 1
    while target in used or target + '_tail' in used:
        target = base + '_' + str(counter)
        counter += 1
    used.update([target, target + '_tail'])
    return target


def plan(client, database=None):
    db = _database(client, database)
    hello = client.admin.command('hello')
    # Snapshot semantics need a server that supports logical sessions and
    # the MongoDB 5.0 snapshot-read protocol (wire version 13).
    snapshot_supported = bool(hello.get('setName')) and hello.get('msg') != 'isdbgrid' and (
        hello.get('maxWireVersion', 0) >= 13 and hello.get('logicalSessionTimeoutMinutes') is not None)
    catalog = _source_catalog(db)
    used = set()
    report = {
        'source_engine': 'mongodb',
        'database': db.name,
        'mode': 'mapped_bson',
        'snapshot_supported': snapshot_supported,
        'mapping_contract': 'Exact raw BSON bytes with native synthetic IDs; not MongoDB query or write semantics.',
        'application_cutover_verified': False,
        'schema_compatible_subset': False,
        'tables': [],
        'other_objects': [],
        'issues': [],
        'catalog': _json(catalog),
    }
    def issue(name, reason, *, blocking=False):
        report['issues'].append({'object': name, 'reason': reason, 'blocking': blocking})
    issue(db.name, 'MongoDB document/query semantics are not native relational SQL; explicit mapped migration required.')
    if not snapshot_supported:
        issue(db.name, 'MongoDB 5+ replica set snapshot reads required; standalone and sharded sources are not supported.', blocking=True)
    for info in catalog:
        obj = info['collection']
        name, kind = obj['name'], obj.get('type', 'collection')
        opts = obj.get('options', {})
        if kind == 'view' or name == 'system.views':
            report['other_objects'].append({'source': name, 'type': 'view' if kind == 'view' else 'internal_view_catalog', 'status': 'not_recreated'})
            issue(name, 'View definition reported; not recreated or materialized.')
            continue
        if kind != 'collection' or name.startswith('system.') or opts.get('capped') or opts.get('timeseries') or opts.get('clusteredIndex'):
            report['other_objects'].append({'source': name, 'type': kind, 'status': 'blocked'})
            issue(name, 'Physical collection kind/options are not supported by the exact snapshot migration.', blocking=True)
            continue
        indexes = info['indexes']
        id_index = next((x for x in indexes if x['name'] == '_id_' and list(x['key'].items()) == [('_id', 1)]), None)
        if id_index is None or obj.get('info', {}).get('uuid') is None:
            issue(name, 'Missing standard unique _id index or collection identity; cannot prove deterministic verification.', blocking=True)
            continue
        if any(x.get('buildUUID') for x in indexes):
            issue(name, 'Index build in progress; retry with stable catalog.', blocking=True)
        target = _target_name(name, used)
        table = {'source': name, 'target': target, 'overflow_table': target + '_tail',
                 'id_mapping': 'synthetic unsigned ordinal + indexed SHA-256 of exact BSON _id element',
                 'columns': ['id UNSIGNED PRIMARY KEY', 'source_id_hash TEXT NOT NULL',
                             'bson_size UNSIGNED NOT NULL', 'bson_head BLOB NOT NULL'],
                 'overflow_columns': ['id UNSIGNED PRIMARY KEY', 'bson_tail BLOB NOT NULL'],
                 'indexes': [], 'source_options': _json(opts)}
        if opts:
            issue(name, 'Collection options (including validation/collation if present) reported; native document validation not recreated.')
        for idx in indexes:
            status = 'mapped_exact_bson_id_lookup' if idx['name'] == '_id_' else 'not_recreated'
            table['indexes'].append({'name': idx['name'], 'status': status, 'definition': _json(idx)})
            if status == 'not_recreated':
                issue(name + '.' + idx['name'], 'MongoDB secondary index semantics not recreated.')
        report['tables'].append(table)
    if not report['tables']:
        issue(db.name, 'No supported ordinary collections discovered.', blocking=True)
    return report


def _bson_id_element(raw):
    """Extract first _id element, never convert via Python/JSON numeric values.

    Ordinary MongoDB documents returned without projections have _id first.
    Fail closed on malformed lengths, unexpected first field, or unsupported type.
    The remaining raw document is retained byte-for-byte.
    """
    if not isinstance(raw, bytes) or not 10 <= len(raw) <= MAX_BSON:
        raise ValueError('invalid BSON document byte length')
    if struct.unpack_from('<i', raw)[0] != len(raw) or raw[-1] != 0:
        raise ValueError('invalid BSON framing')
    type_code = raw[4]
    if raw[5:9] != b'_id\x00':
        raise ValueError('standard MongoDB document missing first _id element')
    start = 9
    end_limit = len(raw) - 1
    def i32(pos):
        if pos + 4 > end_limit:
            raise ValueError('truncated BSON _id length')
        n, = struct.unpack_from('<i', raw, pos)
        if n < 0:
            raise ValueError('negative BSON _id length')
        return n
    # Fixed size: double, ObjectId, bool, date, null, int32, timestamp,
    # int64, decimal128, MinKey and MaxKey.
    fixed = {1: 8, 7: 12, 8: 1, 9: 8, 10: 0, 16: 4, 17: 8, 18: 8, 19: 16, 127: 0, 255: 0}
    if type_code in fixed:
        end = start + fixed[type_code]
        if type_code == 8 and (end > end_limit or raw[start] not in (0, 1)):
            raise ValueError('invalid BSON bool _id')
    elif type_code in (2, 13, 14):  # string/JavaScript code/symbol
        size = i32(start)
        end = start + 4 + size
        if size < 1 or end > end_limit or raw[end-1] != 0:
            raise ValueError('invalid BSON string _id')
    elif type_code in (3, 15):  # embedded document/code with scope, length includes prefix
        size = i32(start)
        end = start + size
        if size < (5 if type_code == 3 else 14):
            raise ValueError('invalid BSON embedded _id')
        if type_code == 3 and (end > end_limit or raw[end-1] != 0):
            raise ValueError('invalid BSON embedded _id framing')
    elif type_code == 5:  # binary + subtype
        size = i32(start)
        end = start + 5 + size
    elif type_code == 12:  # DBPointer: string + ObjectId
        size = i32(start)
        end = start + 4 + size + 12
        if size < 1 or end > end_limit or raw[end-13] != 0:
            raise ValueError('invalid BSON DBPointer _id')
    else:
        raise ValueError('unsupported BSON _id type (array/regex/undefined/unknown)')
    if end > end_limit:
        raise ValueError('truncated BSON _id element')
    return raw[4:end]


def _id_hash(raw):
    return hashlib.sha256(_bson_id_element(raw)).hexdigest()


def _raw_rows(db, table, session):
    col = db.get_collection(table['source'], codec_options=RAW)
    # Same ordering on every pass; the ordinary _id index is unique within
    # a replica set collection. The collection's default collation is retained.
    cursor = col.find({}, session=session, batch_size=128).sort('_id', 1).hint('_id_')
    try:
        for i, doc in enumerate(cursor, 1):
            raw = doc.raw
            # Validate lengths/ID before sending to native library.
            digest = _id_hash(raw)
            yield i, digest, raw
    finally:
        cursor.close()


def _main_rows(db, table, session, overflow_count=None):
    for i, digest, raw in _raw_rows(db, table, session):
        if overflow_count is not None and len(raw) > INLINE:
            overflow_count[0] += 1
        yield (Unsigned(i), digest, Unsigned(len(raw)), raw[:INLINE])


def _tail_rows(db, table, session):
    for i, _, raw in _raw_rows(db, table, session):
        if len(raw) > INLINE:
            yield (Unsigned(i), raw[INLINE:])


def _verify_rows(db, table_name, expected):
    iterator = iter(expected)
    n = 0
    def check(row):
        nonlocal n
        want = next(iterator, None)
        if want is None or not exact_rows([tuple(row)], [want]):
            raise ValueError('exact BSON row verification failed')
        n += 1
    db.each_typed('SELECT * FROM ' + table_name + ' ORDER BY id', (), check)
    if next(iterator, None) is not None:
        raise ValueError('missing migrated BSON rows')
    return n


def read_document(db, table, native_id):
    """Recover exact original BSON bytes by native synthetic ID."""
    if not re.fullmatch(r'[a-z_][a-z0-9_]{0,57}', table):
        raise ValueError('invalid migration table name')
    row = db.get(table, native_id)
    if row is None:
        return None
    tail = db.get(table + '_tail', native_id)
    raw = row[3] + (tail[1] if tail is not None else b'')
    if len(raw) != row[2] or _id_hash(raw) != row[1]:
        raise ValueError('invalid stored MongoDB document mapping')
    return raw


def read_by_exact_bson_id(db, table, bson_id_document):
    """Lookup by a BSON document with first _id field; exact BSON bytes only."""
    # Use native text equality index; verify raw key on retrieval (fail on
    # impossible-in-practice hash collision rather than returning wrong data).
    if not re.fullmatch(r'[a-z_][a-z0-9_]{0,57}', table):
        raise ValueError('invalid migration table name')
    key = _bson_id_element(bson_id_document)
    rows = []
    db.each_typed('SELECT id FROM ' + table + ' WHERE source_id_hash = ?',
                  (hashlib.sha256(key).hexdigest(),), rows.append)
    if not rows:
        return None
    if len(rows) != 1:
        raise ValueError('nonunique exact BSON ID digest')
    raw = read_document(db, table, rows[0][0])
    if raw is None or _bson_id_element(raw) != key:
        raise ValueError('BSON ID digest collision or stale mapping')
    return raw


def migrate(dsn, destination, library, password, *, database=None, allow_mapped=False, allow_plaintext_loopback=False, progress=print):
    """Read and verify one stable snapshot; publish encrypted file without overwrite."""
    destination = Path(destination).absolute()
    if destination.exists() or destination.is_symlink():
        raise FileExistsError(destination)
    if not password:
        raise ValueError('encrypted destination password required')
    parent = destination.parent.resolve(strict=True)
    start = time.monotonic()
    with connect(dsn, allow_plaintext_loopback=allow_plaintext_loopback) as client:
        source = _database(client, database)
        report = plan(client, source.name)
        if any(x['blocking'] for x in report['issues']):
            raise ValueError('source catalog/snapshot unsupported; inspect migration plan')
        if not allow_mapped:
            raise ValueError('MongoDB requires explicit mapped migration; inspect plan first')
        records = overflow_records = 0
        with client.start_session(snapshot=True) as session, tempfile.TemporaryDirectory(prefix='.atomdb-mongo-', dir=parent) as tmp:
            stage = Path(tmp) / 'verified.atomdb'
            with Database(library, stage, create=True, password=password) as native:
                for t in report['tables']:
                    name = t['target']
                    tail_name = t['overflow_table']
                    native.execute('CREATE TABLE ' + name + ' (' + ','.join(t['columns']) + ')')
                    native.execute('CREATE TABLE ' + tail_name + ' (' + ','.join(t['overflow_columns']) + ')')
                    large = [0]
                    n = native.bulk_insert_sorted(name, _main_rows(source, t, session, large), typed=True)
                    # Verify every document fits in at most two bounded rows.
                    ntail = native.bulk_insert_sorted(tail_name, _tail_rows(source, t, session), typed=True) if large[0] else 0
                    if ntail != large[0]:
                        raise ValueError('BSON overflow row count mismatch')
                    # Unique digest index catches accidental duplicate exact IDs
                    # and refuses publication on a digest collision.
                    native.execute('CREATE UNIQUE INDEX ix_' + name + ' ON ' + name + '(source_id_hash)')
                    records += n
                    overflow_records += ntail
                    t.update(records=n, overflow_records=ntail)
                    progress(name + ': copied ' + str(n) + ' BSON documents')
                if native.check() != (len(report['tables'])*2, records+overflow_records):
                    raise ValueError('native BSON integrity count mismatch')
            with Database(library, stage, password=password) as native:
                for t in report['tables']:
                    if _verify_rows(native, t['target'], _main_rows(source, t, session)) != t['records']:
                        raise ValueError('reopened BSON document count mismatch')
                    if _verify_rows(native, t['overflow_table'], (_tail_rows(source, t, session) if t['overflow_records'] else ())) != t['overflow_records']:
                        raise ValueError('reopened BSON overflow count mismatch')
                    progress(t['target'] + ': every BSON byte verified after reopen')
                if native.check() != (len(report['tables'])*2, records+overflow_records):
                    raise ValueError('reopened BSON integrity count mismatch')
            # DDL/catalog access is not part of MongoDB snapshot read concern.
            # Compare source identities and catalog before publication. Require
            # the user to quiesce source DDL for the migration, independently.
            if json.dumps(_json(_source_catalog(source)), ensure_ascii=False) != json.dumps(report['catalog'], ensure_ascii=False):
                raise ValueError('source catalog changed; retry with stable schema')
            with stage.open('r+b') as f:
                os.fsync(f.fileno())
            os.link(stage, destination)
            if os.name == 'posix':
                fd = os.open(parent, os.O_RDONLY | os.O_DIRECTORY)
                try:
                    os.fsync(fd)
                finally:
                    os.close(fd)
        report.update(records=records, overflow_records=overflow_records,
                      native_rows=records+overflow_records, native_tables=len(report['tables'])*2,
                      bytes=destination.stat().st_size, seconds=time.monotonic()-start,
                      exact_rows_verified=True, source_catalog_verified=True,
                      schema_ddl_quiescence_required=True)
        return report


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--dsn-env', default='ATOMDB_MONGODB_DSN')
    p.add_argument('--database')
    p.add_argument('--plan', action='store_true')
    p.add_argument('--allow-mapped', action='store_true')
    p.add_argument('--allow-plaintext-loopback', action='store_true', help='only disposable literal-loopback directConnection fixtures')
    p.add_argument('--destination')
    p.add_argument('--library')
    p.add_argument('--password-file')
    p.add_argument('--report')
    a = p.parse_args()
    dsn = os.getenv(a.dsn_env)
    if not dsn:
        p.error('source DSN environment variable required')
    if a.plan:
        with connect(dsn, allow_plaintext_loopback=a.allow_plaintext_loopback) as client:
            print(json.dumps(plan(client, a.database), indent=2))
        return
    if not (a.destination and a.password_file and a.report):
        p.error('destination, password-file and report required')
    report = Path(a.report)
    if report.exists() or report.is_symlink():
        raise FileExistsError(report)
    result = migrate(dsn, a.destination, a.library, Path(a.password_file).read_bytes(),
                     database=a.database, allow_mapped=a.allow_mapped, allow_plaintext_loopback=a.allow_plaintext_loopback)
    with report.open('x', encoding='utf8') as f:
        json.dump(result, f, indent=2)
    print('Verified BSON migration: ' + str(result['records']) + ' documents')


if __name__ == '__main__':
    main()
