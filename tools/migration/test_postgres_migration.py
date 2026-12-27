"""Real PostgreSQL 15+ fixture tests; use only a disposable test database."""
import os, tempfile, unittest, uuid, decimal
from pathlib import Path
import psycopg
from psycopg import sql
from postgres_to_atomdb import connection_policy,connect,plan,migrate,Database,Unsigned,DateDays,TimeMicros,TimestampMicros,JsonText,AtomError
DSN=os.environ.get('ATOMDB_POSTGRES_TEST_DSN')
class ConnectionPolicy(unittest.TestCase):
    def test_remote_tls_required(self):
        with self.assertRaises(ValueError):connection_policy('postgresql://user@example.invalid/db?sslmode=prefer')
        with self.assertRaises(ValueError):connection_policy('postgresql://user@example.invalid/db?sslmode=require')
        self.assertEqual(connection_policy('postgresql://user@example.invalid/db?sslmode=verify-full'),{'gssencmode':'disable'})
        self.assertEqual(connection_policy('postgresql://user@127.0.0.1/db?sslmode=disable'),{})
@unittest.skipUnless(DSN,'set DSN for a disposable PostgreSQL 15+ test database')
class Migration(unittest.TestCase):
    def setUp(self):
        self.schema='atomqa_'+uuid.uuid4().hex[:12]
        self.tmp=tempfile.TemporaryDirectory();self.dest=Path(self.tmp.name)/'new.atomdb'
        self.conn=psycopg.connect(DSN,autocommit=True)
        self.conn.execute(sql.SQL('CREATE SCHEMA {}').format(sql.Identifier(self.schema)))
        self.conn.execute(sql.SQL('SET search_path TO {}').format(sql.Identifier(self.schema)))
        self.library=os.environ.get('ATOMDB_NATIVE_LIBRARY');self.pw=b'fixture-only-secret'
    def tearDown(self):
        self.conn.execute(sql.SQL('DROP SCHEMA {} CASCADE').format(sql.Identifier(self.schema)))
        self.conn.close();self.tmp.cleanup()
    def detect(self,profile=True):
        with connect(DSN) as c:return plan(c,self.schema,profile_values=profile)
    def run_migrate(self,allow=False):
        return migrate(DSN,self.dest,self.library,self.pw,allow_mapped=allow,progress=lambda _:None,schema=self.schema)
    def test_read_only_strict_fk_default_check(self):
        self.conn.execute("CREATE TABLE parent(id bigint PRIMARY KEY, qty integer NOT NULL DEFAULT 0 CHECK(qty>=0), title text DEFAULT 'မြန်မာ')")
        self.conn.execute("CREATE TABLE child(id bigint PRIMARY KEY, parent_id bigint NOT NULL REFERENCES parent(id) ON DELETE RESTRICT ON UPDATE RESTRICT)")
        self.conn.execute('CREATE INDEX child_parent ON child(parent_id)')
        self.conn.execute("INSERT INTO parent VALUES(1,3,'မြန်မာ'),(2,0,'test')")
        self.conn.execute("INSERT INTO child VALUES(1,1),(2,2)")
        r=self.detect();self.assertFalse(r['issues'],r['issues']);self.assertEqual([t['source'] for t in r['tables']],['parent','child'])
        with connect(DSN) as c:
            with self.assertRaises(psycopg.errors.ReadOnlySqlTransaction):c.execute(sql.SQL('DELETE FROM {}.parent').format(sql.Identifier(self.schema)))
        r=self.run_migrate();self.assertEqual(r['records'],4);self.assertTrue(r['exact_rows_verified'])
        with Database(self.library,self.dest,password=self.pw) as db:
            db.execute('INSERT INTO parent (id) VALUES (3)')
            self.assertEqual(db.get('parent',3),(Unsigned(3),0,'မြန်မာ'))
            for q in ('INSERT INTO parent VALUES (4,-1,\'bad\')','INSERT INTO child VALUES (3,42)','DELETE FROM parent WHERE id=1'):
                with self.assertRaises(AtomError):db.execute(q)
            self.assertEqual(db.check(),(2,5))
        self.assertEqual(self.conn.execute('SELECT count(*) FROM parent').fetchone()[0],2)
    def test_native_typed_stream(self):
        self.conn.execute('CREATE TABLE values_table(id bigint PRIMARY KEY, amount numeric, day date, clock time, stamp timestamptz, obj uuid, doc json, payload bytea)')
        self.conn.execute("INSERT INTO values_table VALUES(1,12345.000001,'1969-12-31','12:34:56.123456','1969-12-31 23:59:59.999999+00','53277aeb-8973-4018-853e-ca077b3d77b7','{ \"n\":12345678901234567890,\"x\":null }',decode('00ff','hex'))")
        r=self.run_migrate(True);self.assertEqual(r['records'],1);self.assertTrue(r['exact_rows_verified'])
        with Database(self.library,self.dest,password=self.pw) as db:
            self.assertEqual(db.get('values_table',1,typed=True),(Unsigned(1),decimal.Decimal('12345.000001'),DateDays(-1),TimeMicros(45296123456),TimestampMicros(-1),uuid.UUID('53277aeb-8973-4018-853e-ca077b3d77b7'),JsonText('{ "n":12345678901234567890,"x":null }'),b'\x00\xff'))
    def test_detect_projection_view_and_special_indexes(self):
        self.conn.execute('CREATE TABLE documents(key text PRIMARY KEY, room text NOT NULL, doc jsonb, score integer CHECK(score>=0))')
        self.conn.execute('CREATE INDEX doc_room ON documents(room)')
        self.conn.execute("CREATE INDEX doc_expr ON documents((doc->>'kind'))")
        self.conn.execute('CREATE INDEX doc_partial ON documents(score) WHERE score>1')
        self.conn.execute('CREATE INDEX doc_gin ON documents USING gin(doc)')
        self.conn.execute('CREATE VIEW doc_view AS SELECT key FROM documents')
        self.conn.execute("INSERT INTO documents VALUES('a','မြန်မာ','{\"kind\":\"x\"}',2),('b','room',jsonb_build_object('large',repeat('a',1049000)),0)")
        report=self.detect();t=report['tables'][0]
        self.assertFalse(t['native_id']);self.assertEqual(next(c['native'] for c in t['columns'] if c['source']=='doc'),'TEXT')
        self.assertEqual({i['name'] for i in t['indexes'] if i['status']=='not_recreated'},{'doc_expr','doc_partial','doc_gin'})
        self.assertTrue(report['other_objects'])
        with self.assertRaises(ValueError):self.run_migrate()
        self.assertFalse(self.dest.exists())
        r=self.run_migrate(True);self.assertEqual(r['records'],2)
        t=r['tables'][0];self.assertEqual(next(i['status'] for i in t['indexes'] if i['primary']),'created')
        self.assertEqual(next(o['status'] for o in t['constraints'] if o['kind']=='p'),'unique_equality_mapped')
        with Database(self.library,self.dest,password=self.pw) as db:
            with self.assertRaises(AtomError):db.execute("INSERT INTO documents VALUES(3,'a','room','{}',1)")
            with self.assertRaises(AtomError):db.execute("INSERT INTO documents VALUES(3,'c','room','{}',-1)")
            self.assertEqual(db.check(),(1,2))
    def test_partial_covering_and_default_fk_discovery(self):
        self.conn.execute('CREATE TABLE parent(id bigint PRIMARY KEY, label text)')
        self.conn.execute('CREATE TABLE t(id bigint PRIMARY KEY, parent_id bigint REFERENCES parent(id), n bigint NOT NULL, active boolean, label text)')
        self.conn.execute('CREATE UNIQUE INDEX ix_cover ON t(n) INCLUDE(label)')
        self.conn.execute('CREATE INDEX ix_part ON t(parent_id) WHERE active=true')
        self.conn.execute("INSERT INTO parent VALUES(1,'p')")
        self.conn.execute("INSERT INTO t VALUES(1,1,7,true,'yes'),(2,1,8,false,'no')")
        r=self.detect(); t=next(t for t in r['tables'] if t['source']=='t')
        self.assertEqual(next(i['predicate_sql'] for i in t['indexes'] if i['name']=='ix_part'),'active=true')
        self.assertEqual(next(i['include_columns'] for i in t['indexes'] if i['name']=='ix_cover'),['label'])
        self.assertIn('NO ACTION mapped',str(r['issues']))
        result=self.run_migrate(True);t=next(t for t in result['tables'] if t['source']=='t')
        self.assertEqual({i['status'] for i in t['indexes']},{'created','native_primary'})
        with Database(self.library,self.dest,password=self.pw) as db:
            self.assertEqual(db.query('SELECT id FROM t WHERE parent_id=1 AND active=true'),[(Unsigned(1),)])
            self.assertEqual(db.query('SELECT label FROM t WHERE n=7'),[('yes',)])
            with self.assertRaises(AtomError):db.execute('DELETE FROM parent WHERE id=1')
    def test_source_negative_pk_and_nonfinite_failure(self):
        self.conn.execute('CREATE TABLE neg(id bigint PRIMARY KEY, amount double precision)')
        self.conn.execute("INSERT INTO neg VALUES(-5,'Infinity')")
        r=self.detect();self.assertFalse(r['tables'][0]['native_id'])
        with self.assertRaises(ValueError):self.run_migrate(True)
        self.assertFalse(self.dest.exists())
        self.assertEqual(self.conn.execute('SELECT count(*) FROM neg').fetchone()[0],1)
    def test_oversized_source_preflight_refuses_publication(self):
        self.conn.execute('CREATE TABLE t(id bigint PRIMARY KEY, x text)')
        self.conn.execute("INSERT INTO t VALUES(1,repeat('x',17000000))")
        report=self.detect();self.assertTrue(report['tables'][0]['blocked_oversize_row'])
        with self.assertRaises(ValueError):self.run_migrate(True)
        self.assertFalse(self.dest.exists())
        self.assertEqual(self.conn.execute('SELECT length(x) FROM t').fetchone()[0],17000000)
    def test_destination_no_clobber(self):
        self.conn.execute('CREATE TABLE t(id bigint PRIMARY KEY,x text)')
        self.dest.write_bytes(b'original')
        with self.assertRaises(FileExistsError):self.run_migrate(True)
        self.assertEqual(self.dest.read_bytes(),b'original')
    def test_typed_bulk_rollback(self):
        with Database(self.library,self.dest,create=True,password=self.pw) as db:
            db.execute_typed('CREATE TABLE t(id UNSIGNED PRIMARY KEY,n DECIMAL,j JSON)')
            with self.assertRaises(AtomError):db.bulk_insert_sorted('t',[(1,decimal.Decimal('1.2'),JsonText('{}'))])
            self.assertEqual(db.check(),(1,0))
            with self.assertRaises(AtomError):db.bulk_insert_sorted('t',[(1,decimal.Decimal('1.2'),JsonText('{}')),(2,decimal.Decimal('1.3'),JsonText('bad'))],typed=True)
            self.assertEqual(db.check(),(1,0))
            self.assertEqual(db.bulk_insert_sorted('t',[(1,decimal.Decimal('1.2'),JsonText('{}'))],typed=True),1)
            self.assertEqual(db.get('t',1,typed=True),(Unsigned(1),decimal.Decimal('1.2'),JsonText('{}')))
if __name__=='__main__':unittest.main()
