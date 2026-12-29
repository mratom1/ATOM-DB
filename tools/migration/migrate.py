"""One entry point: detect SQLite files or PostgreSQL connections, plan, migrate.

Dispatches to source-specific verified native importers. Never passes DSN secrets to logs.
"""
from __future__ import annotations
import argparse, json, os
from pathlib import Path
import sqlite_to_atomdb as strict_sqlite
import sqlite_mapped_import as mapped_sqlite

def detect(source_file=None,source_dsn=None):
    if (source_file is None)==(source_dsn is None):raise ValueError('choose exactly one source file or connection')
    if source_file is not None:
        p=Path(source_file).resolve(strict=True)
        if not p.is_file():raise ValueError('source must be an ordinary file')
        with p.open('rb') as f:magic=f.read(16)
        if magic==b'SQLite format 3\x00':return 'sqlite'
        raise ValueError('unrecognized database file header; do not infer a database from its extension')
    if source_dsn.startswith(('postgresql://','postgres://')):return 'postgresql'
    if source_dsn.startswith(('mysql://','mariadb://')):return 'mysql'
    if source_dsn.startswith(('mongodb://','mongodb+srv://')):return 'mongodb'
    # libpq key/value DSN is explicitly checked by psycopg; no credentials in error output.
    try:
        from psycopg.conninfo import conninfo_to_dict
        opts=conninfo_to_dict(source_dsn)
        if opts and any(k in opts for k in ('host','hostaddr','dbname','service')):return 'postgresql'
    except (ImportError,ValueError):pass
    except Exception:pass
    raise ValueError('unrecognized connection string scheme')
def inspect(source_file=None,source_dsn=None,*,schema=None,profile_values=False,allow_plaintext_loopback=False):
    kind=detect(source_file,source_dsn)
    if kind=='sqlite':
        try:return {'source_engine':'sqlite','mode':'strict','tables':strict_sqlite.inspect_source(source_file)}
        except ValueError:
            c=mapped_sqlite.open_source(source_file)
            try:return {'source_engine':'sqlite','mode':'mapped','mapping':mapped_sqlite.plan(c)}
            finally:c.close()
    if kind=='postgresql':
        import postgres_to_atomdb as pg
        with pg.connect(source_dsn) as c:return pg.plan(c,schema or 'public',profile_values=profile_values)
    if kind=='mysql':
        import mysql_to_atomdb as my
        with my.connect(source_dsn) as c:return my.plan(c,schema,profile_values=profile_values)
    if kind=='mongodb':
        import mongodb_to_atomdb as mongo
        with mongo.connect(source_dsn,allow_plaintext_loopback=allow_plaintext_loopback) as c:return mongo.plan(c,schema)
    return {'source_engine':kind,'mode':'unsupported','issues':['direct connector not implemented; no data copied']}
def migrate(source_file,source_dsn,destination,library,password,*,allow_mapped=False,schema=None,progress=print,allow_plaintext_loopback=False):
    if not password:raise ValueError('encrypted destination password required')
    kind=detect(source_file,source_dsn)
    if kind=='sqlite':
        p=inspect(source_file=source_file)
        if p['mode']=='strict':
            return {'source_engine':kind,'mode':'strict',**strict_sqlite.migrate(source_file,destination,library,password=password,progress=progress)}
        if not allow_mapped:raise ValueError('SQLite requires mapped import; inspect plan then explicitly allow mapping')
        return {'source_engine':kind,'mode':'mapped',**mapped_sqlite.migrate(source_file,destination,library,password,progress,recreate=True)}
    if kind=='postgresql':
        import postgres_to_atomdb as pg
        return pg.migrate(source_dsn,destination,library,password,allow_mapped=allow_mapped,schema=schema or 'public',progress=progress)
    if kind=='mysql':
        import mysql_to_atomdb as my
        return my.migrate(source_dsn,destination,library,password,allow_mapped=allow_mapped,schema=schema,progress=progress)
    if kind=='mongodb':
        import mongodb_to_atomdb as mongo
        return mongo.migrate(source_dsn,destination,library,password,allow_mapped=allow_mapped,database=schema,progress=progress,allow_plaintext_loopback=allow_plaintext_loopback)
    raise ValueError('detected database connector is not implemented; no data copied')
def main():
    p=argparse.ArgumentParser(description=__doc__);source=p.add_mutually_exclusive_group(required=True)
    source.add_argument('--source-file');source.add_argument('--source-env',help='name of environment variable containing connection DSN')
    p.add_argument('--resume-stage-dir',help='private stage for strict immutable SQLite snapshot');p.add_argument('--resume-anchor');p.add_argument('--checkpoint-key-file');p.add_argument('--resume',action='store_true');p.add_argument('--immutable-snapshot',action='store_true',help='explicitly use a closed consistent SQLite snapshot');p.add_argument('--schema',help='source schema/database override; default PostgreSQL public, otherwise DSN database');p.add_argument('--plan',action='store_true');p.add_argument('--profile-values',action='store_true');p.add_argument('--destination');p.add_argument('--library');p.add_argument('--password-file');p.add_argument('--report');p.add_argument('--allow-mapped',action='store_true');p.add_argument('--allow-plaintext-loopback',action='store_true',help='disposable local MongoDB fixture only; never for a remote connection');a=p.parse_args()
    src=os.environ.get(a.source_env) if a.source_env else None
    if a.source_env and not src:p.error('connection environment variable is absent')
    if a.plan:
        print(json.dumps(inspect(a.source_file,src,schema=a.schema,profile_values=a.profile_values,allow_plaintext_loopback=a.allow_plaintext_loopback),indent=2,default=str))
        return
    if not a.destination or not a.password_file or not a.report:p.error('destination, password-file and report required')
    if Path(a.report).exists() or Path(a.report).is_symlink():raise FileExistsError(a.report)
    if any((a.resume_stage_dir,a.resume_anchor,a.checkpoint_key_file,a.resume,a.immutable_snapshot)):
        if not all((a.resume_stage_dir,a.resume_anchor,a.checkpoint_key_file,a.immutable_snapshot,a.source_file)) or src is not None or a.allow_mapped:
            p.error('resume requires an explicit immutable strict SQLite snapshot, stage, anchor and independent checkpoint key')
        from resumable_sqlite import resume_sqlite, secure_read
        if detect(source_file=a.source_file)!='sqlite':p.error('resume snapshot source must be SQLite')
        report={'source_engine':'sqlite','mode':'strict-resumable',**resume_sqlite(a.source_file,a.destination,a.resume_stage_dir,
            a.resume_anchor,secure_read(Path(a.checkpoint_key_file)),a.library,password=secure_read(Path(a.password_file)),resume=a.resume)}
    else:
        report=migrate(a.source_file,src,a.destination,a.library,Path(a.password_file).read_bytes(),allow_mapped=a.allow_mapped,schema=a.schema,allow_plaintext_loopback=a.allow_plaintext_loopback)
    with open(a.report,'x',encoding='utf-8') as f:json.dump(report,f,indent=2,default=str)
    print('Verified migration:',report.get('records'),'records; report saved')
if __name__=='__main__':main()
