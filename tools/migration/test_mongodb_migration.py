"""Native exact-BSON migration regression; real source tests opt in by DSN.

Set ATOMDB_MONGODB_TEST_DSN to a disposable local MongoDB 5+ replica set.
Tests create uniquely named fixture databases and remove only those fixtures.
"""
import datetime
import os
import tempfile
import unittest
import uuid
from pathlib import Path

from bson import BSON, Binary, Decimal128, Int64, ObjectId, Timestamp, MinKey, MaxKey, Regex
from bson.raw_bson import RawBSONDocument
from pymongo import MongoClient

from mongodb_to_atomdb import (
    Database, Unsigned, RAW, INLINE, _bson_id_element, _id_hash, _verify_rows,
    plan, migrate, read_document, read_by_exact_bson_id, _transport_tls
)

LIBRARY = os.getenv('ATOMDB_NATIVE_LIBRARY')
DSN = os.getenv('ATOMDB_MONGODB_TEST_DSN')
PASSWORD = b'test-only'


def example_documents():
    return [
        {'_id': ObjectId('123456789012345678901234'),
         'name': 'မြန်မာစာ', 'array': [None, True, {'nested': Int64(2**60)}],
         'amount': Decimal128('123456789012345678901234567890.12'),
         'binary': Binary(b'\x00\xff', 128), 'regex': Regex('a.*b', 'i'),
         'timestamp': Timestamp(1234, 9),
         'date': datetime.datetime(1969, 12, 31, 23, 59, 59, tzinfo=datetime.timezone.utc)},
        {'_id': 'မြန်မာ', 'long': Int64(1), 'normal': 1, 'double': 1.0},
        {'_id': {'sub': Int64(3), 'name': 'ကြယ်'}, 'min': MinKey(), 'max': MaxKey()},
        {'_id': 99, 'blob': Binary(b'z'*(INLINE+123))},
    ]


class BsonCodecTests(unittest.TestCase):
    def test_id_raw_bytes(self):
        values = [ObjectId(), 'မြန်မာ', Binary(b'\x00\xfe', 128), Int64(1), 1,
                  1.0, None, True, Decimal128('1.23'), {'a': Int64(8), 'b': 'မြန်မာ'},
                  datetime.datetime(1970, 1, 1), Timestamp(123, 4), MinKey(), MaxKey()]
        digests = set()
        for value in values:
            raw = BSON.encode({'_id': value})
            self.assertEqual(_bson_id_element(raw), raw[4:-1])
            self.assertNotIn(_id_hash(raw), digests)
            digests.add(_id_hash(raw))
        with self.assertRaises(ValueError): _bson_id_element(BSON.encode({'x': 1}))
        with self.assertRaises(ValueError): _bson_id_element(BSON.encode({'_id': [1, 2]}))
        raw = BSON.encode({'_id': 1})
        with self.assertRaises(ValueError): _bson_id_element(raw[:-1])
        with self.assertRaises(ValueError): _bson_id_element(b'\x0a\x00\x00\x00\x10_id\x00\x00')

    def test_verified_tls_and_explicit_loopback_policy(self):
        self.assertTrue(_transport_tls('mongodb://example.com/db'))
        self.assertTrue(_transport_tls('mongodb+srv://example.com/db'))
        for uri in (
            'mongodb://example.com/db?tls=false',
            'mongodb://example.com/db?tlsAllowInvalidCertificates=true',
            'mongodb://example.com/db?tlsAllowInvalidHostnames=true',
            'mongodb://example.com/db?tlsInsecure=true',
            'mongodb://example.com/db?tls=true;tlsInsecure=true',
            'mongodb://example.com/db?ssl=false&tls=true',
            'mongodb://127.0.0.1:27017/db?tls=false&directConnection=true',
        ):
            with self.assertRaises(ValueError):
                _transport_tls(uri)
        self.assertFalse(_transport_tls('mongodb://127.0.0.1:27017/db?tls=false&directConnection=true', True))
        with self.assertRaises(ValueError):
            _transport_tls('mongodb://example.com/db?tls=false&directConnection=true', True)
        with self.assertRaises(ValueError):
            _transport_tls('mongodb://127.0.0.1:27017/db?tls=false', True)

    @unittest.skipUnless(LIBRARY, 'set matching native ATOMDB_NATIVE_LIBRARY')
    def test_exact_native_bson_head_tail_and_id_lookup(self):
        raws = [BSON.encode(doc) for doc in example_documents()]
        main = [(Unsigned(i), _id_hash(raw), Unsigned(len(raw)), raw[:INLINE])
                for i, raw in enumerate(raws, 1)]
        tails = [(Unsigned(i), raw[INLINE:]) for i, raw in enumerate(raws, 1) if len(raw) > INLINE]
        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp)/'mongo.atomdb'
            with Database(LIBRARY, dest, create=True, password=PASSWORD) as d:
                d.execute('CREATE TABLE docs(id UNSIGNED PRIMARY KEY,source_id_hash TEXT NOT NULL,bson_size UNSIGNED NOT NULL,bson_head BLOB NOT NULL)')
                d.execute('CREATE TABLE docs_tail(id UNSIGNED PRIMARY KEY,bson_tail BLOB NOT NULL)')
                self.assertEqual(d.bulk_insert_sorted('docs', iter(main), typed=True), 4)
                self.assertEqual(d.bulk_insert_sorted('docs_tail', iter(tails), typed=True), 1)
                d.execute('CREATE UNIQUE INDEX ix_docs ON docs(source_id_hash)')
                self.assertEqual(d.check(), (2, 5))
            with Database(LIBRARY, dest, password=PASSWORD) as d:
                self.assertEqual(_verify_rows(d, 'docs', iter(main)), 4)
                self.assertEqual(_verify_rows(d, 'docs_tail', iter(tails)), 1)
                for i, (doc, raw) in enumerate(zip(example_documents(), raws), 1):
                    self.assertEqual(read_document(d, 'docs', i), raw)
                    self.assertEqual(read_by_exact_bson_id(d, 'docs', BSON.encode({'_id': doc['_id']})), raw)
                self.assertIsNone(read_by_exact_bson_id(d, 'docs', BSON.encode({'_id': 'missing'})))


@unittest.skipUnless(DSN and LIBRARY, 'set disposable replica-set ATOMDB_MONGODB_TEST_DSN and native library')
class RealMongoMigrationTests(unittest.TestCase):
    def setUp(self):
        self.client = MongoClient(DSN, serverSelectionTimeoutMS=10000)
        self.name = 'atomdb_test_' + uuid.uuid4().hex
        self.db = self.client[self.name]
        self.tmp = tempfile.TemporaryDirectory()
        self.dest = Path(self.tmp.name) / 'result.atomdb'
        self.addCleanup(self.tmp.cleanup)
        self.addCleanup(self.client.close)
        # Only the generated fixture database is removed.
        self.addCleanup(self.client.drop_database, self.name)

    def test_catalog_raw_bson_exact_and_source_untouched(self):
        col = self.db.create_collection('Items', validator={'$jsonSchema': {'bsonType': 'object'}})
        col.insert_many(example_documents())
        col.create_index('name', unique=False, name='by_name')
        self.db.create_collection('empty')
        self.db.create_collection('item_view', viewOn='Items', pipeline=[])
        rawcol = self.db.get_collection('Items', codec_options=RAW)
        originals = [x.raw for x in rawcol.find().sort('_id', 1)]
        report = plan(self.client, self.name)
        self.assertTrue(report['snapshot_supported'])
        self.assertEqual(len(report['tables']), 2)
        self.assertFalse(report['schema_compatible_subset'])
        self.assertTrue(any(o['source'] == 'item_view' for o in report['other_objects']))
        items = next(x for x in report['tables'] if x['source'] == 'Items')
        self.assertIn('validator', items['source_options'])
        self.assertEqual(next(x for x in items['indexes'] if x['name'] == 'by_name')['status'], 'not_recreated')
        with self.assertRaisesRegex(ValueError, 'explicit mapped'):
            migrate(DSN, self.dest, LIBRARY, PASSWORD, database=self.name, allow_plaintext_loopback=True, progress=lambda _: None)
        self.assertFalse(self.dest.exists())
        result = migrate(DSN, self.dest, LIBRARY, PASSWORD, database=self.name,
                         allow_mapped=True, allow_plaintext_loopback=True, progress=lambda _: None)
        self.assertTrue(result['exact_rows_verified'])
        self.assertTrue(result['source_catalog_verified'])
        self.assertFalse(result['application_cutover_verified'])
        self.assertEqual(result['records'], 4)
        self.assertEqual(result['overflow_records'], 1)
        self.assertEqual(result['native_tables'], 4)
        self.assertEqual([x.raw for x in rawcol.find().sort('_id', 1)], originals)
        target = next(x['target'] for x in result['tables'] if x['source'] == 'Items')
        with Database(LIBRARY, self.dest, password=PASSWORD) as native:
            self.assertEqual(native.check(), (4, 5))
            self.assertEqual([read_document(native, target, i) for i in range(1, 5)], originals)
            for raw in originals:
                self.assertEqual(read_by_exact_bson_id(native, target, raw), raw)
        with self.assertRaises(FileExistsError):
            migrate(DSN, self.dest, LIBRARY, PASSWORD, database=self.name, allow_mapped=True, allow_plaintext_loopback=True,
                    progress=lambda _: None)

    def test_same_snapshot_during_external_source_mutation(self):
        self.db.records.insert_many([{'_id': 1, 'x': 'old'}, {'_id': 2, 'x': 'steady'}])
        rawcol = self.db.get_collection('records', codec_options=RAW)
        originals = [x.raw for x in rawcol.find().sort('_id', 1)]
        mutated = False
        def progress(message):
            nonlocal mutated
            if 'copied' in message and not mutated:
                # Independent fixture writer; importer itself remains read-only.
                self.db.records.update_one({'_id': 1}, {'$set': {'x': 'new'}})
                self.db.records.insert_one({'_id': 3, 'x': 'added after snapshot'})
                mutated = True
        result = migrate(DSN, self.dest, LIBRARY, PASSWORD, database=self.name,
                         allow_mapped=True, allow_plaintext_loopback=True, progress=progress)
        self.assertTrue(mutated)
        self.assertEqual(result['records'], 2)
        self.assertEqual(self.db.records.count_documents({}), 3)
        target = result['tables'][0]['target']
        with Database(LIBRARY, self.dest, password=PASSWORD) as d:
            self.assertEqual([read_document(d, target, i) for i in (1, 2)], originals)
            self.assertIsNone(read_document(d, target, 3))

    def test_unsupported_physical_collection_blocks_publication(self):
        self.db.create_collection('capped', capped=True, size=1024*1024)
        self.db.capped.insert_one({'_id': 1})
        self.db.normal.insert_one({'_id': 1})
        report = plan(self.client, self.name)
        self.assertTrue(any(x['blocking'] for x in report['issues']))
        with self.assertRaisesRegex(ValueError, 'catalog/snapshot unsupported'):
            migrate(DSN, self.dest, LIBRARY, PASSWORD, database=self.name,
                    allow_mapped=True, allow_plaintext_loopback=True, progress=lambda _: None)
        self.assertFalse(self.dest.exists())


if __name__ == '__main__':
    unittest.main()
