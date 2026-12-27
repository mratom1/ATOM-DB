"""Discover and migrate MySQL 8+/MariaDB 10.11+ InnoDB tables to native ATOM DB.

Source uses one REPEATABLE READ, READ ONLY consistent snapshot. The target is
a new encrypted independent ATOM DB file, verified row by row after reopening.
Unsupported source dialect/constraints/index semantics are reported; strict mode
does not silently downgrade. Mapped mode explicitly accepts reported limitations.
"""
from __future__ import annotations
import argparse, datetime as dt, json, math, os, re, ssl, tempfile, time, uuid
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlsplit

import pymysql
from pymysql.constants import CLIENT
from sqlite_to_atomdb import Database, Unsigned, exact_rows, MAX_ROW_BYTES, scalar_bytes
from atomdb import DateDays, TimeMicros, TimestampMicros, JsonText, AtomError

EPOCH = dt.date(1970, 1, 1)
UTC_EPOCH = dt.datetime(1970, 1, 1)
INT_WIDTH = {'tinyint':8, 'smallint':16, 'mediumint':24, 'int':32, 'integer':32, 'bigint':64}
TEXT_TYPES = {'char','varchar','tinytext','text','mediumtext','longtext'}
BLOB_TYPES = {'binary','varbinary','tinyblob','blob','mediumblob','longblob'}
TYPES = {'float':'REAL','double':'REAL','real':'REAL','decimal':'DECIMAL','numeric':'DECIMAL',
         'date':'DATE','timestamp':'TIMESTAMP','time':'TIME','datetime':'TEXT','json':'JSON',
         'enum':'TEXT','set':'TEXT','year':'INTEGER','bit':'UNSIGNED','uuid':'UUID'}
INDEX_TYPES = {'INTEGER','UNSIGNED','REAL','DECIMAL','DATE','TIME','TIMESTAMP','UUID','TEXT','JSON'}
MAX_JSON = 1024*1024

def ident(name, used):
    target=re.sub(r'[^a-z0-9_]','_',name.lower())
    if not re.match(r'[a-z_]',target):target='c_'+target
    target=target[:55];base=target;n=0
    while target in used:n+=1;target=base[:48]+'_'+str(n)
    used.add(target)
    return target

def quote(name):
    if not isinstance(name,str) or '\0' in name:raise ValueError('invalid source identifier')
    return '`'+name.replace('`','``')+'`'

def table_ref(t):return quote(t['schema'])+'.'+quote(t['source'])

class _RequireTLS(pymysql.connections.Connection):
    """Reject an absent TLS capability before the driver sends authentication."""
    def _request_authentication(self):
        if not self.ssl or not self.server_capabilities & CLIENT.SSL:
            raise ValueError('source does not advertise required TLS; authentication refused')
        return super()._request_authentication()

def connect(dsn):
    """Open a read-only snapshot. Remote source transport always verifies TLS.

    mysql://user:password@host:port/database or mariadb://... . A trusted
    local Unix socket may be specified by ?unix_socket=/absolute/path.
    The only plaintext TCP exception is explicit ?local_plaintext=1 for a
    loopback-only test/local database. Passwords must be in the environment,
    not command arguments. Do not put connection strings in logs.
    """
    try:
        u=urlsplit(dsn)
        if u.scheme not in ('mysql','mariadb') or not u.path or not u.username or u.fragment:raise ValueError
        options=parse_qs(u.query,strict_parsing=True,keep_blank_values=True)
        if any(len(v)!=1 for v in options.values()) or set(options)-{'unix_socket','local_plaintext','ssl_ca'}:raise ValueError
        db=unquote(u.path[1:]);host=u.hostname or 'localhost';port=u.port or 3306
        if not db or '/' in db:raise ValueError
        socket=options.get('unix_socket',[None])[0]
        local=options.get('local_plaintext',['0'])[0]
        if local not in ('0','1') or (local=='1' and host not in ('localhost','127.0.0.1','::1')):raise ValueError
        if socket and (not Path(socket).is_absolute() or host not in ('localhost','127.0.0.1','::1')):raise ValueError
        args=dict(host=host,port=port,user=unquote(u.username),password=unquote(u.password or ''),
                  database=db,charset='utf8mb4',autocommit=True,connect_timeout=10,
                  read_timeout=600,write_timeout=60)
        if socket:args['unix_socket']=socket
        elif local!='1':args['ssl']=ssl.create_default_context(cafile=options.get('ssl_ca',[None])[0])
    except (ValueError,TypeError,UnicodeError) as e:
        raise ValueError('invalid MySQL/MariaDB source URI or transport options') from None
    c=(_RequireTLS if not socket and local!='1' else pymysql.connect)(**args)
    try:
        with c.cursor() as cur:
            # PyMySQL can warn and continue if an old server advertises no TLS.
            # Reject that transport before reading metadata/data.
            if not socket and local!='1':
                cur.execute("SHOW SESSION STATUS LIKE 'Ssl_cipher'")
                cipher=cur.fetchone()
                if not cipher or not cipher[1]:raise ValueError('source did not negotiate required TLS')
            cur.execute("SET SESSION time_zone='+00:00'")
            cur.execute("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
            cur.execute("START TRANSACTION WITH CONSISTENT SNAPSHOT, READ ONLY")
        return c
    except BaseException:
        c.close();raise

def rows(c,query,args=()):
    with c.cursor(pymysql.cursors.DictCursor) as cur:
        cur.execute(query,args);return cur.fetchall()

def value(c,query,args=()):
    with c.cursor() as cur:
        cur.execute(query,args);return cur.fetchone()[0]

def literal(raw,native,maria=False,generated=False):
    if raw is None or generated:return None
    x=str(raw) if native=='TEXT' and not maria else str(raw).strip()
    if maria and x.upper()=='NULL':return 'NULL'
    if native in ('INTEGER','UNSIGNED','REAL','DECIMAL'):
        m=re.fullmatch(r"'([+-]?[0-9]+(?:\.[0-9]+)?)'|([+-]?[0-9]+(?:\.[0-9]+)?)",x)
        if not m:return None
        z=m[1] or m[2]
        if native in ('INTEGER','UNSIGNED') and '.' in z:return None
        if native=='INTEGER' and not -(1<<63)<=int(z)<1<<63:return None
        if native=='UNSIGNED' and not 0<=int(z)<1<<64:return None
        if native=='REAL' and not math.isfinite(float(z)):return None
        return z
    if native=='TEXT':
        # MariaDB keeps constants quoted to distinguish literals from expressions;
        # MySQL returns bare text constants unless DEFAULT_GENERATED was set.
        if maria:
            m=re.fullmatch(r"'((?:[^'\\]|'')*)'",x,re.S)
            if not m:return None
            x=m[1].replace("''","'")
        if len(x.encode())>4096 or '\\' in x or any(ord(ch)<32 for ch in x):return None
        return "'"+x.replace("'","''")+"'"
    return None

def _check_clause(expr,col):
    if not expr:return None
    s=expr.strip()
    while s.startswith('(') and s.endswith(')'):s=s[1:-1].strip()
    m=re.fullmatch(r'(`(?:[^`]|\x60\x60)+`|[A-Za-z_][A-Za-z0-9_]*)\s*(>=|<=|=|>|<)\s*([^()]+)',s)
    if not m:return None
    n=m[1]
    if n.startswith('`'):n=n[1:-1].replace('``','`')
    if n!=col['source']:return None
    v=literal(m[3],col['native'],maria=True)
    if v is None or v=='NULL' or col['target']=='id' or (m[2]!='=' and col['native'] not in ('INTEGER','UNSIGNED','REAL')):return None
    return col['target']+m[2]+v

def _source_expr(col):
    q=quote(col['source'])
    if col['codec']=='unsigned_bit':return 'CAST('+q+' AS UNSIGNED)'
    if col['codec']=='canonical_text':return 'CAST('+q+' AS CHAR CHARACTER SET utf8mb4)'
    return q

def plan(c,schema=None,*,profile_values=False):
    schema=schema or value(c,'SELECT DATABASE()')
    if not schema:raise ValueError('source database is required')
    version=value(c,'SELECT VERSION()');maria='mariadb' in version.lower()
    major=re.match(r'(\d+)\.(\d+)',version)
    if not major or (maria and tuple(map(int,major.groups()))<(10,11)) or (not maria and int(major[1])<8):
        raise ValueError('MySQL 8+ or MariaDB 10.11+ required')
    issues=[];tables=[];others=[];used=set()
    def note(obj,reason):
        obj.setdefault('issues',[]).append(reason)
        issues.append({'object':obj.get('source',obj.get('name')),'reason':reason})
    catalog_sql="""SELECT TABLE_NAME AS `name`,TABLE_TYPE AS `kind`,ENGINE AS `engine`
      FROM information_schema.TABLES WHERE TABLE_SCHEMA=%s ORDER BY TABLE_NAME"""
    catalog=rows(c,catalog_sql,(schema,))
    for entry in catalog:
        name=entry['name'];kind=entry['kind'];engine=entry['engine']
        if kind!='BASE TABLE':
            o={'source':name,'kind':kind};note(o,'view/sequence/other object not recreated');others.append(o);continue
        t={'schema':schema,'source':name,'target':ident(name,used),'engine':engine,'columns':[],'constraints':[],'indexes':[],'issues':[]}
        if (engine or '').lower()!='innodb':
            t['blocked_engine']=True;note(t,'non-InnoDB table has no supported transactional snapshot; migration refuses it')
        if t['target']!=name:note(t,'identifier normalized; application SQL must use target name')
        tables.append(t)
    if not tables:raise ValueError('no ordinary tables in selected source database')
    # SELECT opens each source table and holds its metadata lock until the
    # transaction ends. No data mutation or explicit table write lock.
    for t in tables:
        if not t.get('blocked_engine'):
            with c.cursor() as cur:cur.execute('SELECT 1 FROM '+table_ref(t)+' LIMIT 0')
    if rows(c,catalog_sql,(schema,))!=catalog:
        raise ValueError('source table catalog changed during snapshot setup')
    by_name={t['source']:t for t in tables}
    for t in tables:
        args=(schema,t['source'])
        raw=rows(c,"""SELECT ORDINAL_POSITION AS `num`,COLUMN_NAME AS `name`,DATA_TYPE AS `typ`,COLUMN_TYPE AS `decl`,
          IS_NULLABLE AS `nullable`,COLUMN_DEFAULT AS `default_value`,EXTRA AS `extra`,
          GENERATION_EXPRESSION AS `generated`,COLLATION_NAME AS `collation`,
          CHARACTER_MAXIMUM_LENGTH AS `char_limit`,NUMERIC_PRECISION AS `precision_value`,
          NUMERIC_SCALE AS `scale_value`,DATETIME_PRECISION AS `datetime_precision`
          FROM information_schema.COLUMNS WHERE TABLE_SCHEMA=%s AND TABLE_NAME=%s ORDER BY ORDINAL_POSITION""",args)
        constraint_query="SELECT CONSTRAINT_NAME AS `name`,CONSTRAINT_TYPE AS `kind`"+("" if maria else ",ENFORCED AS `enforced`")+" FROM information_schema.TABLE_CONSTRAINTS WHERE TABLE_SCHEMA=%s AND TABLE_NAME=%s ORDER BY CONSTRAINT_NAME"
        constraints=rows(c,constraint_query,args)
        usages=rows(c,"""SELECT CONSTRAINT_NAME AS `name`,COLUMN_NAME AS `col`,ORDINAL_POSITION AS `position`,
          REFERENCED_TABLE_SCHEMA AS `ref_schema`,REFERENCED_TABLE_NAME AS `ref_table`,REFERENCED_COLUMN_NAME AS `ref_col`
          FROM information_schema.KEY_COLUMN_USAGE WHERE TABLE_SCHEMA=%s AND TABLE_NAME=%s ORDER BY CONSTRAINT_NAME,ORDINAL_POSITION""",args)
        by_constraint={}
        for x in usages:by_constraint.setdefault(x['name'],[]).append(x)
        pk=[x['col'] for x in by_constraint.get('PRIMARY',[])]
        native_id=len(pk)==1 and pk[0]=='id' and any(x['name']=='id' and x['typ'].lower() in INT_WIDTH for x in raw)
        if native_id and profile_values and not t.get('blocked_engine'):
            native_id=bool(value(c,'SELECT COALESCE(MIN(`id`),0)>=0 FROM '+table_ref(t)))
        t['native_id']=native_id;t['primary_columns']=pk
        if native_id:t['mapping_notes']=['native unsigned primary ID preserves nonnegative source values; future source signedness/width and AUTO_INCREMENT semantics may differ']
        else:note(t,'source primary key requires synthetic native id; source key values preserved separately')
        check_exprs={}
        for con in constraints:
            if con['kind']!='CHECK':continue
            q="SELECT CHECK_CLAUSE AS `expr` FROM information_schema.CHECK_CONSTRAINTS WHERE CONSTRAINT_SCHEMA=%s AND CONSTRAINT_NAME=%s"
            a=(schema,con['name'])
            if maria:q+=" AND TABLE_NAME=%s";a+=(t['source'],)
            detail=rows(c,q,a)
            if len(detail)==1:check_exprs[con['name']]=detail[0]['expr']
        # MariaDB JSON is a LONGTEXT alias plus JSON_VALID constraint.
        json_alias=set()
        if maria:
            for expr in check_exprs.values():
                m=re.fullmatch(r'\s*json_valid\s*\(\s*(`(?:[^`]|\x60\x60)+`|[A-Za-z_][A-Za-z0-9_]*)\s*\)\s*',expr,re.I)
                if m:
                    n=m[1];json_alias.add(n[1:-1].replace('``','`') if n.startswith('`') else n)
        names={'id'}
        for a in raw:
            name=a['name'];typ=a['typ'].lower();decl=a['decl'].lower()
            if name in json_alias and typ in TEXT_TYPES:typ='json'
            unsigned='unsigned' in decl
            native=('UNSIGNED' if unsigned else 'INTEGER') if typ in INT_WIDTH else ('TEXT' if typ in TEXT_TYPES else ('BLOB' if typ in BLOB_TYPES else TYPES.get(typ)))
            codec='native'
            if typ in ('datetime','enum','set'):codec='canonical_text'
            if typ=='bit':codec='unsigned_bit'
            col={'num':a['num'],'source':name,'target':'id' if native_id and name=='id' else ident(name,names),
                 'source_type':a['decl'],'mysql_type':typ,'native':native,'codec':codec,'not_null':a['nullable']=='NO',
                 'default':a['default_value'],'extra':a['extra'],'collation':a['collation'],
                 'generated':bool(a['generated']),'checks':[],'issues':[]}
            if native_id and name=='id':col['native']='UNSIGNED'
            if col['target']!=name:note(col,'column renamed in target')
            if native is None:col['codec']='unsupported';t['blocked_type']=True;note(col,'unsupported source type; migration refuses to discard or coerce it')
            if typ in ('char','varchar','binary','varbinary'):note(col,'source declared length/padding semantics not natively enforced')
            if typ in ('enum','set','datetime'):note(col,'canonical text preserves values, not source type/query/write semantics')
            if typ in ('float',):note(col,'source single precision write semantics differ from native REAL')
            if typ in ('decimal','numeric'):
                if a['precision_value']>38 or a['scale_value']>38:
                    col['native']='TEXT';col['codec']='canonical_text';note(col,'source decimal declaration exceeds native 38-digit range; exact canonical text only')
                else:note(col,'source decimal precision/scale write rule differs from native exact Decimal')
            if typ=='year':note(col,'source YEAR write domain differs from native integer')
            if typ=='bit':note(col,'source BIT maps to exact unsigned integer, not bit-string query semantics')
            if typ=='time' and profile_values and not t.get('blocked_engine'):
                q=quote(name)
                if value(c,'SELECT EXISTS(SELECT 1 FROM '+table_ref(t)+' WHERE TIME_TO_SEC('+q+')<0 OR TIME_TO_SEC('+q+')>=86400)'):
                    col['native']='TEXT';col['codec']='canonical_text';note(col,'duration outside native time-of-day range; exact canonical text only')
            if typ=='time':note(col,'source TIME duration/write domain differs from native time-of-day')
            if typ=='json':
                note(col,'native JSON preserves source serialization; MySQL JSON comparison/path operators not equivalent')
                if profile_values and not t.get('blocked_engine'):
                    n=value(c,'SELECT COALESCE(MAX(OCTET_LENGTH(CAST('+quote(name)+' AS CHAR CHARACTER SET utf8mb4))),0) FROM '+table_ref(t))
                    if n>MAX_JSON:col['native']='TEXT';col['codec']='canonical_text';note(col,'JSON exceeds native field limit; canonical text only')
            if a['collation'] and col['native']=='TEXT':note(col,'source text collation/padding comparison semantics differ from native bytewise comparison')
            if col['generated']:note(col,'generated expression not recreated; stored value copied')
            extra=(a['extra'] or '').lower()
            if 'auto_increment' in extra:note(col,'source AUTO_INCREMENT sequence semantics not recreated')
            if 'on update' in extra:note(col,'source automatic ON UPDATE expression not recreated')
            if a['default_value'] is not None:
                col['default_sql']=literal(a['default_value'],col['native'],maria,'default_generated' in extra or col['generated'])
                if col['default_sql'] is None:note(col,'computed or unsupported default not recreated')
                elif col['target']=='id':col['default_sql']=None;note(col,'primary-key default not recreated')
            if typ in INT_WIDTH and col['target']!='id':
                b=INT_WIDTH[typ];lo=0 if unsigned else -(1<<(b-1));hi=(1<<b)-1 if unsigned else (1<<(b-1))-1
                if col['native']=='INTEGER' and b<64:col['checks']=[col['target']+'>='+str(lo),col['target']+'<='+str(hi)]
                if col['native']=='UNSIGNED' and b<64:col['checks']=[col['target']+'<='+str(hi)]
            if typ=='bit' and col['target']!='id':
                match=re.match(r'bit\((\d+)\)',decl)
                if match and int(match[1])<64:col['checks']=[col['target']+'<='+str((1<<int(match[1]))-1)]
            t['columns'].append(col)
        if len(t['columns'])-int(native_id)>256:
            t['blocked_column_count']=True;note(t,'source exceeds native 256 non-ID column bound')
        cmap={x['source']:x for x in t['columns']}
        if profile_values and not t.get('blocked_engine') and not t.get('blocked_type'):
            terms=[str(64+48*len(raw))]
            for col in t['columns']:
                q=_source_expr(col)
                if col['native'] in ('TEXT','JSON'):
                    terms.append('COALESCE(OCTET_LENGTH(CONVERT('+q+' USING utf8mb4)),0)')
                elif col['native'] in ('BLOB','DECIMAL'):
                    terms.append('COALESCE(OCTET_LENGTH('+q+'),0)')
            bound=value(c,'SELECT COALESCE(MAX('+' + '.join(terms)+'),0) FROM '+table_ref(t))
            t['max_source_row_bytes_estimate']=int(bound)
            if bound>MAX_ROW_BYTES:t['blocked_oversize_row']=True;note(t,'source row exceeds conservative native byte bound; no rows will be dropped')
        refs=rows(c,"""SELECT CONSTRAINT_NAME AS `name`,UPDATE_RULE AS `upd`,DELETE_RULE AS `del_rule`,MATCH_OPTION AS `match_rule`
           FROM information_schema.REFERENTIAL_CONSTRAINTS WHERE CONSTRAINT_SCHEMA=%s AND TABLE_NAME=%s""",args)
        ref_rules={x['name']:x for x in refs}
        for con in constraints:
            name=con['name'];kind=con['kind'];u=by_constraint.get(name,[])
            o={'name':name,'kind':kind,'columns':[x['col'] for x in u],'status':'not_recreated','issues':[]}
            t['constraints'].append(o)
            if kind=='PRIMARY KEY':
                if native_id:o['status']='native_primary'
                else:note(o,'source primary key must be preserved by a separate unique index')
            elif kind=='UNIQUE':o['status']='via_unique_index'
            elif kind=='FOREIGN KEY':
                rule=ref_rules.get(name,{})
                if len(u)!=1 or u[0]['ref_schema']!=schema or u[0]['ref_table']==t['source'] or rule.get('upd') not in ('RESTRICT','NO ACTION') or rule.get('del_rule') not in ('RESTRICT','NO ACTION') or rule.get('match_rule') not in ('NONE','SIMPLE'):
                    note(o,'foreign key target/action/composition not supported');continue
                o.update(status='pending_parent_resolution',parent=u[0]['ref_table'],parent_column=u[0]['ref_col'],child_column=u[0]['col'])
            elif kind=='CHECK':
                if con.get('enforced')=='NO':note(o,'source CHECK is not enforced; target will not enforce it');continue
                expr=check_exprs.get(name);o['definition']=expr
                if expr is None:note(o,'CHECK metadata unavailable');continue
                is_json_valid=any(col['source'] in json_alias and re.fullmatch(r'\s*json_valid\s*\(\s*'+re.escape(quote(col['source']))+r'\s*\)\s*',expr,re.I) for col in t['columns'])
                if is_json_valid:
                    # JSON type enforces its own validation unless large JSON
                    # had to map to TEXT, in which case validation isn't implied.
                    col=next(col for col in t['columns'] if re.fullmatch(r'\s*json_valid\s*\(\s*'+re.escape(quote(col['source']))+r'\s*\)\s*',expr,re.I))
                    if col['native']=='JSON':o['status']='native_json_validation'
                    else:note(o,'JSON validity constraint not enforced on mapped TEXT')
                    continue
                matches=[(col,_check_clause(expr,col)) for col in t['columns']]
                matches=[(col,x) for col,x in matches if x]
                if len(matches)==1:
                    col,x=matches[0];col['checks'].append(x);o['status']='recreated_inline'
                else:note(o,'unsupported CHECK expression')
            else:note(o,'unsupported constraint type')
        stats=rows(c,"""SELECT INDEX_NAME AS `name`,NON_UNIQUE AS `non_unique`,SEQ_IN_INDEX AS `position`,
          COLUMN_NAME AS `col`,SUB_PART AS `prefix_len`,COLLATION AS `direction`,INDEX_TYPE AS `method`
          FROM information_schema.STATISTICS WHERE TABLE_SCHEMA=%s AND TABLE_NAME=%s
          ORDER BY (INDEX_NAME='PRIMARY') DESC,NON_UNIQUE,INDEX_NAME,SEQ_IN_INDEX""",args)
        by_index={}
        for x in stats:by_index.setdefault(x['name'],[]).append(x)
        for name,items in by_index.items():
            unique=not items[0]['non_unique'];primary=name=='PRIMARY';keys=[x['col'] for x in items]
            i={'name':name,'unique':unique,'primary':primary,'method':items[0]['method'],'columns':keys,'status':'not_recreated','issues':[]}
            t['indexes'].append(i)
            if primary and native_id:i['status']='native_primary';continue
            if native_id and keys==['id'] and i['method']=='BTREE' and all(x['prefix_len'] is None and x['direction'] in ('A',None) for x in items):
                i['status']='covered_by_native_primary';continue
            if i['method']!='BTREE' or not 1<=len(keys)<=8 or any(x['prefix_len'] is not None or x['col'] is None or x['direction'] not in ('A',None) for x in items) or any(k not in cmap or cmap[k]['target']=='id' or cmap[k]['codec']!='native' or cmap[k]['native'] not in INDEX_TYPES for k in keys):
                note(i,'unsupported prefix, functional, descending, non-BTREE or type index');continue
            if len(keys)>1 or any(cmap[k]['native'] in ('TEXT','UUID','JSON','DECIMAL','REAL') for k in keys):
                note(i,'native equality coverage only; source order, prefix and collation semantics differ')
            i['status']='planned';i['target_columns']=[cmap[k]['target'] for k in keys]
        t['order_columns']=pk
        if not pk:
            for name,items in by_index.items():
                if not items[0]['non_unique'] and all(x['col'] in cmap and cmap[x['col']]['not_null'] and x['prefix_len'] is None for x in items):
                    t['order_columns']=[x['col'] for x in items];break
            if not t['order_columns']:note(t,'unkeyed snapshot scan has no guaranteed order; verification refuses publication on any order/value mismatch')
        for tr in rows(c,"SELECT TRIGGER_NAME AS `name` FROM information_schema.TRIGGERS WHERE EVENT_OBJECT_SCHEMA=%s AND EVENT_OBJECT_TABLE=%s",args):
            note(t,'user trigger not recreated: '+tr['name'])
    for t in tables:
        for o in t['constraints']:
            if o['status']!='pending_parent_resolution':continue
            parent=by_name.get(o['parent']);col=next(x for x in t['columns'] if x['source']==o['child_column'])
            if not parent or not parent['native_id'] or parent['primary_columns']!=[o['parent_column']] or col['native'] not in ('INTEGER','UNSIGNED') or col['target']=='id' or col.get('reference'):
                o['status']='not_recreated';note(o,'foreign key needs native parent ID and unsigned non-ID child');continue
            if profile_values and not t.get('blocked_engine') and not value(c,'SELECT COALESCE(MIN('+quote(col['source'])+'),0)>=0 FROM '+table_ref(t)):
                o['status']='not_recreated';note(o,'negative child key cannot map to unsigned');continue
            col['original_native']=col['native'];col['original_checks']=col['checks'][:]
            col['native']='UNSIGNED';col['reference']=parent['target']
            col['checks']=[x for x in col['checks'] if '>=' not in x or not x.split('>=')[1].startswith('-')]
            o['status']='recreated_inline'
    ordered=[];remaining=tables[:]
    while remaining:
        ready=[t for t in remaining if all(not x.get('reference') or x['reference'] in {a['target'] for a in ordered} for x in t['columns'])]
        if not ready:
            for t in remaining:
                for col in t['columns']:
                    if col.get('reference'):
                        col.pop('reference');col['native']=col['original_native'];col['checks']=col['original_checks'];note(col,'cyclic foreign key requires redesign')
                for o in t['constraints']:
                    if o['kind']=='FOREIGN KEY' and o['status']=='recreated_inline':o['status']='not_recreated'
            ready=remaining[:]
        ordered+=ready;remaining=[t for t in remaining if t not in ready]
    for q,kind in [("SELECT ROUTINE_NAME AS `name` FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA=%s",'routine'),("SELECT EVENT_NAME AS `name` FROM information_schema.EVENTS WHERE EVENT_SCHEMA=%s",'event')]:
        for obj in rows(c,q,(schema,)):
            o={'source':obj['name'],'kind':kind};note(o,'source program object not recreated');others.append(o)
    return {'source_engine':'MariaDB' if maria else 'MySQL','source_version':version,'schema':schema,'tables':ordered,
            'other_objects':others,'source_table_catalog':catalog,'issues':issues,'schema_compatible_subset':not issues,'profile_values':profile_values,
            'application_cutover_verified':False,
            'mapping_contract':'Exact mapped values; source SQL, collation, signed-ID write domains, engine-specific behavior and invisible objects under source privileges are not automatically equivalent.'}

def source_rows(c,t):
    cols=t['columns'];idcol=next((x for x in cols if x['target']=='id'),None)
    select=([idcol] if idcol else [])+[x for x in cols if x is not idcol]
    query='SELECT '+','.join(_source_expr(x) for x in select)+' FROM '+table_ref(t)
    if t['order_columns']:query+=' ORDER BY '+','.join(quote(x) for x in t['order_columns'])
    with c.cursor(pymysql.cursors.SSCursor) as cur:
        cur.execute(query)
        for rid,row in enumerate(cur,1):
            vals=[] if idcol else [Unsigned(rid)]
            for x,col in zip(row,select,strict=True):
                if x is None:vals.append(None);continue
                kind=col['native']
                if kind=='UNSIGNED':
                    if type(x)!=int or not 0<=x<1<<64:raise ValueError('invalid unsigned source value')
                    x=Unsigned(x)
                elif kind=='DATE':
                    if not isinstance(x,dt.date):raise ValueError('invalid or zero source date')
                    x=DateDays((x-EPOCH).days)
                elif kind=='TIME':
                    if not isinstance(x,dt.timedelta):raise ValueError('invalid source time')
                    x=TimeMicros(x.days*86400000000+x.seconds*1000000+x.microseconds)
                elif kind=='TIMESTAMP':
                    if not isinstance(x,dt.datetime):raise ValueError('invalid or zero source timestamp')
                    delta=x-UTC_EPOCH;x=TimestampMicros(delta.days*86400000000+delta.seconds*1000000+delta.microseconds)
                elif kind=='UUID':x=uuid.UUID(str(x))
                elif kind=='JSON':x=JsonText(x)
                elif kind=='REAL' and not math.isfinite(x):raise ValueError('nonfinite REAL not representable natively')
                elif kind=='BLOB':x=bytes(x)
                vals.append(x)
            if sum(scalar_bytes(x) for x in vals)>MAX_ROW_BYTES:raise ValueError('source row exceeds native bound')
            yield tuple(vals)

def ddl(t):
    parts=['id UNSIGNED PRIMARY KEY']
    for col in t['columns']:
        if col['target']=='id':continue
        d=col['target']+' '+col['native']+(' NOT NULL' if col['not_null'] else '')
        if col.get('default_sql') is not None:d+=' DEFAULT '+col['default_sql']
        for check in col['checks']:d+=' CHECK('+check+')'
        if col.get('reference'):d+=' REFERENCES '+col['reference']+'(id) ON DELETE RESTRICT ON UPDATE RESTRICT'
        parts.append(d)
    return 'CREATE TABLE '+t['target']+' ('+','.join(parts)+')'

def migrate(dsn,dest,library,password,*,allow_mapped=False,progress=print,schema=None):
    dest=Path(dest).absolute()
    if dest.exists() or dest.is_symlink():raise FileExistsError(dest)
    if not password:raise ValueError('encrypted destination password required')
    parent=dest.parent.resolve(strict=True);start=time.monotonic();c=connect(dsn)
    try:
        report=plan(c,schema,profile_values=True)
        if any(t.get('blocked_engine') or t.get('blocked_type') or t.get('blocked_oversize_row') or t.get('blocked_column_count') for t in report['tables']):
            raise ValueError('source contains a non-snapshot engine, unsupported type, oversized row or too many columns; no destination published')
        if report['issues'] and not allow_mapped:raise ValueError('source has unresolved schema semantics; inspect --plan --profile-values or explicitly use --allow-mapped')
        total=0
        with tempfile.TemporaryDirectory(prefix='.atomdb-mysql-',dir=parent) as tmp:
            stage=Path(tmp)/'verified.atomdb'
            with Database(library,stage,create=True,password=password) as db:
                for t in report['tables']:
                    db.execute_typed(ddl(t))
                    count=db.bulk_insert_sorted(t['target'],source_rows(c,t),typed=True)
                    t['records']=count;total+=count;progress(f"{t['target']}: {count} imported")
                seen=set()
                for t in report['tables']:
                    unique_shapes=set()
                    for i in t['indexes']:
                        if i['status']!='planned':continue
                        shape=tuple(i['target_columns'])
                        if shape in unique_shapes:i['status']='covered_by_existing_native_index';continue
                        name=ident('ix_'+i['name'],seen)
                        try:db.execute_typed('CREATE '+('UNIQUE ' if i['unique'] else '')+'INDEX '+name+' ON '+t['target']+'('+','.join(shape)+')')
                        except AtomError:
                            i['status']='native_rejected';report['issues'].append({'object':i['name'],'reason':'native index rejected'})
                            if not allow_mapped:raise
                        else:
                            i.update(status='created',native_name=name)
                            if i['unique']:unique_shapes.add(shape)
                    for o in t['constraints']:
                        if o['kind'] not in ('PRIMARY KEY','UNIQUE') or o['status']=='native_primary':continue
                        mapped=any(i['unique'] and i['columns']==o['columns'] and i['status'] in ('created','covered_by_existing_native_index') for i in t['indexes'])
                        o['status']='unique_equality_mapped' if mapped else 'not_recreated'
                        if not mapped:report['issues'].append({'object':o['name'],'reason':'source uniqueness not recreated'})
                if db.check()!=(len(report['tables']),total):raise RuntimeError('integrity mismatch')
            with Database(library,stage,password=password) as db:
                for t in report['tables']:
                    it=source_rows(c,t);n=[0]
                    def verify(row):
                        want=next(it,None)
                        if want is None or not exact_rows([row],[want]):raise RuntimeError('exact typed row mismatch')
                        n[0]+=1
                    db.each_typed('SELECT * FROM '+t['target']+' ORDER BY id',(),verify)
                    if next(it,None) is not None or n[0]!=t['records']:raise RuntimeError('reopened count mismatch')
                    progress(f"{t['target']}: {n[0]} exact reopened")
                if db.check()!=(len(report['tables']),total):raise RuntimeError('reopened integrity mismatch')
            # Existing table metadata locks are held until disconnect; new
            # table creation is not part of InnoDB row MVCC, so refuse if
            # the visible source catalog changed during migration.
            latest=rows(c,"SELECT TABLE_NAME AS `name`,TABLE_TYPE AS `kind`,ENGINE AS `engine` FROM information_schema.TABLES WHERE TABLE_SCHEMA=%s ORDER BY TABLE_NAME",(report['schema'],))
            if latest!=report['source_table_catalog']:raise RuntimeError('source table catalog changed; no destination published')
            with stage.open('r+b') as f:os.fsync(f.fileno())
            os.link(stage,dest)
            if os.name=='posix':
                fd=os.open(parent,os.O_RDONLY|os.O_DIRECTORY)
                try:os.fsync(fd)
                finally:os.close(fd)
        report.update(records=total,bytes=dest.stat().st_size,seconds=time.monotonic()-start,exact_rows_verified=True,schema_compatible_subset=not report['issues'])
        return report
    finally:c.close()

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('destination',nargs='?');p.add_argument('--dsn-env',default='ATOMDB_MYSQL_DSN')
    p.add_argument('--schema');p.add_argument('--plan',action='store_true');p.add_argument('--profile-values',action='store_true')
    p.add_argument('--allow-mapped',action='store_true');p.add_argument('--library');p.add_argument('--report');p.add_argument('--password-file')
    a=p.parse_args();dsn=os.environ.get(a.dsn_env)
    if not dsn:p.error('source DSN environment variable missing')
    if a.plan:
        with connect(dsn) as c:print(json.dumps(plan(c,a.schema,profile_values=a.profile_values),indent=2,default=str))
    else:
        if not a.destination or not a.report or not a.password_file:p.error('destination, report, and password-file required')
        if Path(a.report).exists() or Path(a.report).is_symlink():raise FileExistsError(a.report)
        r=migrate(dsn,a.destination,a.library,Path(a.password_file).read_bytes(),allow_mapped=a.allow_mapped,schema=a.schema)
        with open(a.report,'x',encoding='utf-8') as f:json.dump(r,f,indent=2,default=str)
        print(json.dumps({k:r[k] for k in ('records','bytes','seconds','exact_rows_verified','schema_compatible_subset')}))
if __name__=='__main__':main()
