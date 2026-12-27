"""Strict-PQ loopback catalog permissions and metadata paging, no customer data."""
import argparse, pathlib, sys, tempfile, os, select, subprocess, time
ROOT=pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0,str(ROOT/'sdk/python'))
from atomdb import connect_remote, AtomError, Unsigned
from pq_certificate_sdk_e2e import cert_pair, run

def main():
    p=argparse.ArgumentParser()
    p.add_argument('--bin-dir',type=pathlib.Path,default=ROOT/'target/release')
    a=p.parse_args();cli=a.bin_dir/'atomdb';server=a.bin_dir/'atomdb-server';lib=a.bin_dir/'libatomdb.so'
    old=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix='atomdb-catalog-qa-') as work:
            d=pathlib.Path(work);db=d/'fixture.atomdb';pw=d/'dbpw';pw.write_bytes(b'fixture storage password')
            run(cli,'--encrypted',pw,'rel-journal-create',db)
            run(cli,'--encrypted',pw,'rel-journal-sql',db,"CREATE TABLE shown(id UNSIGNED PRIMARY KEY,label TEXT); CREATE TABLE secret(id UNSIGNED PRIMARY KEY,label TEXT); INSERT INTO secret VALUES(1,'private'); INSERT INTO shown VALUES(1,'visible');")
            ident=run(server,'identity-rel',db,pw)
            groups=[]
            for name,role,acl in [('owner','admin','-'),('reader','readonly','shown'),('writer','writer','shown')]:
                der=d/f'{name}.der';pub=d/f'{name}.pub';auth=d/f'{name}.pw';auth.write_bytes(f'fixture {name} password'.encode())
                run('openssl','genpkey','-algorithm','ML-DSA-65','-outform','DER','-out',der);run(server,'key-public',der,pub);groups.extend([name,role,acl,auth,pub])
            users=d/'users';run(server,'users-create-rel-key',users,ident,*groups)
            root,rootkey=cert_pair(d,'pq-root','ML-DSA-65');cert,key=cert_pair(d,'pq-server','ML-DSA-65',root,rootkey)
            proc=subprocess.Popen([str(x) for x in (server,'serve-rel',db,pw,users,cert,key,d/'audit','127.0.0.1:0','--require-owner-keys','--rel-journal','--strict-pq-certs','--session-idle-ms','8000')],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
            try:
                if not select.select([proc.stdout],[],[],30)[0]:raise RuntimeError('server timeout')
                line=proc.stdout.readline()
                if not line:raise RuntimeError(proc.stderr.read())
                address=next(x for x in line.split() if x.startswith('127.0.0.1:'))
                def conn(name):return connect_remote(address=address,hostname='localhost',ca_file=root,username=name,password=(d/f'{name}.pw').read_bytes(),db_identity=ident,private_key_der=(d/f'{name}.der').read_bytes(),library=lib.resolve(),require_pq_cert=True)
                def denied(f):
                    try:f()
                    except AtomError:return
                    raise AssertionError('permission bypass')
                with conn('owner') as o:
                    assert set(r[1] for r in o.query('SHOW TABLES LIMIT 20'))=={'shown','secret'}
                    assert o.query('SHOW STATUS')
                    time.sleep(6)  # survives original five-second I/O timeout
                    assert o.query('SELECT label FROM shown')==[('visible',)]
                    time.sleep(9)
                    denied(lambda:o.query('SELECT label FROM shown'))
                for role in ('reader','writer'):
                    with conn(role) as r:
                        assert [t[1] for t in r.query('SHOW TABLES LIMIT 1 OFFSET 0')]==['shown']
                        assert r.query('SHOW TABLES LIMIT 1 OFFSET 1')==[]
                        assert r.query('DESCRIBE shown')[1][0]=='label'
                        assert r.query('SHOW INDEXES FROM shown')==[]
                        assert r.query('SHOW CHECKS FROM shown')==[]
                        for q in ('DESCRIBE secret','SHOW INDEXES FROM secret','SHOW CHECKS FROM secret','SHOW STATUS','SHOW FOREIGN KEYS FROM shown','SELECT label FROM secret'):
                            denied(lambda q=q:r.query(q))
                        denied(lambda:r.execute("DELETE FROM secret WHERE id=1"))
                        if role=='reader':denied(lambda:r.execute("UPDATE shown SET label='bad' WHERE id=1"))
                        else:
                            r.execute("INSERT INTO shown VALUES(?,?)",(Unsigned(2),'မြန်မာ 😀'))
                            assert r.query('SELECT label FROM shown WHERE id=2')==[('မြန်မာ 😀',)]
                            r.execute("UPDATE shown SET label=? WHERE id=?",('updated',Unsigned(2)))
                            assert r.query('SELECT label FROM shown WHERE id=2')==[('updated',)]
                            r.execute("DELETE FROM shown WHERE id=2")
                            assert r.query('SELECT label FROM shown WHERE id=2')==[]
                with conn('owner') as o:
                    assert o.query('SELECT label FROM secret')==[('private',)]
                    assert o.query('SELECT label FROM shown')==[('visible',)]
                    # DDL remains outside this remote protocol surface.
                    denied(lambda:o.execute('DROP TABLE shown RESTRICT'))
                print('PASS: strict-PQ remote catalog, bounded idle session, direct writer CRUD; reader, private metadata, status and DDL denied')
            finally:
                proc.terminate();proc.wait(timeout=15)
    finally:os.umask(old)
if __name__=='__main__':main()
