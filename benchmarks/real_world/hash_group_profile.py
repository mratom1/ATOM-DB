"""Count logical non-null grouping sizes for public SQLite text/composite indexes."""
import argparse,sqlite3,json
from collections import Counter
p=argparse.ArgumentParser();p.add_argument("sqlite");a=p.parse_args()
s=sqlite3.connect('file:'+a.sqlite+'?mode=ro',uri=True)
quote=lambda x:'"'+x.replace('"','""')+'"'
result=[];tot=Counter()
for table, in s.execute("SELECT name FROM sqlite_master WHERE type='table'"):
    types={i[1]:i[2] for i in s.execute('PRAGMA table_info('+quote(table)+')')}
    for idx in s.execute('PRAGMA index_list('+quote(table)+')').fetchall():
        cols=[r[2] for r in s.execute('PRAGMA index_info('+quote(idx[1])+')')]
        if not cols or any(c is None for c in cols):continue
        if len(cols)==1 and 'TEXT' not in types.get(cols[0],'').upper():continue
        names=list(map(quote,cols));cond=' AND '.join(c+' IS NOT NULL' for c in names)
        groups=Counter()
        for n, in s.execute('SELECT COUNT(*) FROM '+quote(table)+' WHERE '+cond+' GROUP BY '+','.join(names)):
            groups['1' if n==1 else '2-8' if n<=8 else '9-16' if n<=16 else '17-32' if n<=32 else '33-64' if n<=64 else '65+']+=1
        tot.update(groups)
        result.append({'table':table,'index':idx[1],'counts':dict(groups)})
print(json.dumps({'total':dict(tot),'index_count':len(result),'indexes':result},indent=2))
s.close()
