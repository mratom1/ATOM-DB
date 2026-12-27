"""Public Lahman source SQLite and mapped, compacted ATOM DB JOIN comparison."""
import sqlite3,random,time,math,json,argparse
from atomdb import Database,Unsigned
p=argparse.ArgumentParser();p.add_argument('sqlite');p.add_argument('atomdb');a=p.parse_args()
src=sqlite3.connect('file:'+a.sqlite+'?mode=ro',uri=True)
q1='SELECT p.rowid,b.rowid,p.nameFirst,b.yearID,b.HR FROM People p JOIN Batting b ON p.playerID=b.playerID WHERE p.rowid=? ORDER BY b.yearID,b.rowid'
q2='SELECT p.id,b.id,p.namefirst,b.yearid,b.hr FROM people p JOIN batting b ON p.playerid=b.playerid WHERE p.id=? ORDER BY b.yearid,b.id'
keys=[x[0] for x in src.execute('SELECT rowid FROM People')];rng=random.Random(724);st=[];at=[]
with Database(None,a.atomdb,password=b'public benchmark only') as d:
 for k in rng.choices(keys,k=50):
  t=time.perf_counter_ns();expected=src.execute(q1,(k,)).fetchall();st.append(time.perf_counter_ns()-t)
  rows=[];t=time.perf_counter_ns();d.execute(q2,(Unsigned(k),),rows.append);at.append(time.perf_counter_ns()-t)
  assert expected==rows
print(json.dumps({'matched_runs':50,'sqlite_p95_ms':sorted(st)[math.ceil(.95*len(st))-1]/1e6,'atomdb_p95_ms':sorted(at)[math.ceil(.95*len(at))-1]/1e6}))
src.close()
