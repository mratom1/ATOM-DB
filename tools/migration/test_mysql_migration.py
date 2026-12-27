"""Real MariaDB/MySQL integration fixtures. Set ATOMDB_MYSQL_TEST_DSN only to
a disposable empty migration_fixture database on a trusted loopback server."""
import decimal, os, tempfile, unittest, uuid
from pathlib import Path
from urllib.parse import unquote, urlsplit

import pymysql
from mysql_to_atomdb import connect, plan, migrate, table_ref, source_rows, Database, Unsigned, DateDays, TimeMicros, TimestampMicros, JsonText, AtomError

DSN=os.environ.get('ATOMDB_MYSQL_TEST_DSN')

@unittest.skipUnless(DSN,'set DSN for disposable empty migration_fixture database')
class Migration(unittest.TestCase):
    def setUp(self):
        uri=urlsplit(DSN)
        if uri.hostname not in ('localhost','127.0.0.1','::1') or uri.path!='/migration_fixture':
            self.fail('integration tests require explicitly named disposable loopback migration_fixture database')
        self.c=pymysql.connect(host=uri.hostname,port=uri.port or 3306,user=unquote(uri.username),password=unquote(uri.password or ''),database='migration_fixture',charset='utf8mb4',autocommit=True)
        with self.c.cursor() as cur:
            cur.execute('SHOW FULL TABLES')
            self.assertFalse(cur.fetchall(),'fixture database must be empty')
        self.cleanup=[]
        self.tmp=tempfile.TemporaryDirectory()
        self.dest=Path(self.tmp.name)/'new.atomdb'
        self.library=os.environ.get('ATOMDB_NATIVE_LIBRARY')
        self.pw=b'local-test-fixture-only'
    def tearDown(self):
        for q in reversed(self.cleanup):self.run_sql(q)
        self.c.close();self.tmp.cleanup()
    def run_sql(self,q,args=None):
        with self.c.cursor() as cur:
            cur.execute(q,args)
            return cur.fetchall() if cur.description else ()
    def create(self,name,ddl,kind='TABLE'):
        self.run_sql(ddl);self.cleanup.append('DROP '+kind+' `'+name+'`')
    def detect(self,profile=True):
        with connect(DSN) as c:return plan(c,profile_values=profile)
    def run_migrate(self,allow=False):
        return migrate(DSN,self.dest,self.library,self.pw,allow_mapped=allow,progress=lambda _:None)
    def test_strict_fk_default_check_and_readonly(self):
        self.create('parent','CREATE TABLE parent(id BIGINT UNSIGNED PRIMARY KEY, qty INT NOT NULL DEFAULT 0 CHECK(qty>=0)) ENGINE=InnoDB')
        self.create('child','CREATE TABLE child(id BIGINT UNSIGNED PRIMARY KEY, parent_id BIGINT UNSIGNED NOT NULL, CONSTRAINT child_fk FOREIGN KEY(parent_id) REFERENCES parent(id) ON DELETE RESTRICT ON UPDATE RESTRICT) ENGINE=InnoDB')
        self.run_sql('INSERT INTO parent VALUES (1,9),(2,0)')
        self.run_sql('INSERT INTO child VALUES (1,1),(2,2)')
        report=self.detect();self.assertFalse(report['issues'],report['issues'])
        self.assertEqual([t['source'] for t in report['tables']],['parent','child'])
        with connect(DSN) as c:
            with c.cursor() as cur:
                with self.assertRaises(pymysql.MySQLError):cur.execute('DELETE FROM parent WHERE id=2')
        r=self.run_migrate();self.assertEqual(r['records'],4);self.assertTrue(r['exact_rows_verified'])
        with Database(self.library,self.dest,password=self.pw) as db:
            db.execute('INSERT INTO parent (id) VALUES (3)')
            self.assertEqual(db.get('parent',3),(Unsigned(3),0))
            for q in ('INSERT INTO parent VALUES (4,-1)','INSERT INTO child VALUES (3,42)','DELETE FROM parent WHERE id=1'):
                with self.assertRaises(AtomError):db.execute(q)
            self.assertEqual(db.check(),(2,5))
        self.assertEqual(self.run_sql('SELECT COUNT(*) FROM parent')[0][0],2)
    def test_typed_exact_stream(self):
        maria='mariadb' in self.run_sql('SELECT VERSION()')[0][0].lower()
        fields='id BIGINT UNSIGNED PRIMARY KEY, amount DECIMAL(30,10), day DATE, clock TIME(6), stamp TIMESTAMP(6), doc JSON, payload BLOB, big BIGINT UNSIGNED'
        if maria:fields+=', u UUID'
        self.create('typed_values','CREATE TABLE typed_values('+fields+') ENGINE=InnoDB')
        doc='{ "n":12345678901234567890,"m":"မြန်မာ","n":1e0 }' if maria else '{"n":12345678901234567890,"m":"မြန်မာ"}'
        values=(1,decimal.Decimal('12345.000001'),'1969-12-31','12:34:56.123456','2026-12-27 00:00:00.123456',doc,b'\x00\xff',2**64-1)
        if maria:values+=('53277aeb-8973-4018-853e-ca077b3d77b7',)
        self.run_sql('INSERT INTO typed_values VALUES ('+','.join(['%s']*len(values))+')',values)
        r=self.run_migrate(True);self.assertEqual(r['records'],1)
        with Database(self.library,self.dest,password=self.pw) as db:
            got=db.get('typed_values',1,typed=True)
            self.assertEqual(got[0],Unsigned(1));self.assertEqual(got[1],decimal.Decimal('12345.000001'))
            self.assertEqual(got[2],DateDays(-1));self.assertEqual(got[3],TimeMicros(45296123456))
            self.assertIsInstance(got[4],TimestampMicros);self.assertIsInstance(got[5],JsonText)
            self.assertEqual(got[5],self.run_sql('SELECT doc FROM typed_values')[0][0])
            self.assertEqual(got[6],b'\x00\xff');self.assertEqual(got[7],Unsigned(2**64-1))
            if maria:self.assertEqual(got[8],uuid.UUID('53277aeb-8973-4018-853e-ca077b3d77b7'))
    def test_detect_projection_and_special_indexes(self):
        self.create('documents','CREATE TABLE documents(k VARCHAR(20) PRIMARY KEY, room VARCHAR(40) NOT NULL, doc JSON, score INT CHECK(score>=0)) ENGINE=InnoDB')
        self.run_sql('CREATE INDEX room_prefix ON documents(room(3))')
        self.run_sql('CREATE INDEX score_full ON documents(score)')
        self.create('doc_view','CREATE VIEW doc_view AS SELECT k FROM documents','VIEW')
        self.run_sql("INSERT INTO documents VALUES ('a','မြန်မာ','{\"x\":1}',2),('b','room',JSON_OBJECT('large',REPEAT('a',1049000)),0)")
        report=self.detect();t=report['tables'][0]
        self.assertFalse(t['native_id'])
        self.assertEqual(next(c['native'] for c in t['columns'] if c['source']=='doc'),'TEXT')
        self.assertEqual(next(i['status'] for i in t['indexes'] if i['name']=='room_prefix'),'not_recreated')
        self.assertTrue(report['other_objects'])
        with self.assertRaises(ValueError):self.run_migrate()
        self.assertFalse(self.dest.exists())
        r=self.run_migrate(True);self.assertEqual(r['records'],2)
        t=r['tables'][0]
        self.assertEqual(next(i['status'] for i in t['indexes'] if i['primary']),'created')
        self.assertEqual(next(o['status'] for o in t['constraints'] if o['kind']=='PRIMARY KEY'),'unique_equality_mapped')
        with Database(self.library,self.dest,password=self.pw) as db:
            with self.assertRaises(AtomError):db.execute("INSERT INTO documents VALUES(3,'a','room','{}',1)")
            with self.assertRaises(AtomError):db.execute("INSERT INTO documents VALUES(3,'c','room','{}',-1)")
            self.assertEqual(db.check(),(1,2))
    def test_oversize_hard_failure(self):
        self.create('big_row','CREATE TABLE big_row(id BIGINT UNSIGNED PRIMARY KEY,x LONGTEXT) ENGINE=InnoDB')
        self.run_sql("INSERT INTO big_row VALUES(1,REPEAT('a',17000000))")
        report=self.detect()
        self.assertTrue(report['tables'][0]['blocked_oversize_row'])
        with self.assertRaises(ValueError):self.run_migrate(True)
        self.assertFalse(self.dest.exists())
        self.assertEqual(self.run_sql('SELECT LENGTH(x) FROM big_row')[0][0],17000000)
    def test_nontransactional_engine_no_publication(self):
        self.create('non_tx','CREATE TABLE non_tx(id BIGINT UNSIGNED PRIMARY KEY,x INT) ENGINE=MyISAM')
        self.run_sql('INSERT INTO non_tx VALUES(1,9)')
        self.assertTrue(self.detect()['tables'][0]['blocked_engine'])
        with self.assertRaises(ValueError):self.run_migrate(True)
        self.assertFalse(self.dest.exists())
        self.assertEqual(self.run_sql('SELECT COUNT(*) FROM non_tx')[0][0],1)
    def test_tls_no_downgrade(self):
        if self.c.server_capabilities & pymysql.constants.CLIENT.SSL:
            self.skipTest('fixture advertises TLS; no-downgrade path requires non-TLS fixture')
        dsn=DSN.split('?')[0]
        with self.assertRaisesRegex(ValueError,'authentication refused'):
            connect(dsn)

    def test_destination_no_clobber_and_snapshot(self):
        self.create('snap','CREATE TABLE snap(id BIGINT UNSIGNED PRIMARY KEY,x INT) ENGINE=InnoDB')
        self.run_sql('INSERT INTO snap VALUES(1,9)')
        self.dest.write_bytes(b'original')
        with self.assertRaises(FileExistsError):self.run_migrate(True)
        self.assertEqual(self.dest.read_bytes(),b'original')
        with connect(DSN) as c:
            t=plan(c,profile_values=True)['tables'][0]
            before=list(source_rows(c,t))
            self.run_sql('UPDATE snap SET x=8 WHERE id=1')
            self.assertEqual(list(source_rows(c,t)),before)
        self.assertEqual(self.run_sql('SELECT x FROM snap')[0][0],8)

if __name__=='__main__':unittest.main()
