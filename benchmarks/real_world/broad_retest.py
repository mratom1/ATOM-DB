"""Compare public MoMA/Lahman snapshots across native layouts and SQLite.
No database is created or modified. Same query parameters and exact ordered
results; use equal available index definitions, compare encryption explicitly.
"""
import argparse,json,math,random,sqlite3,time,statistics,os,sys
from pathlib import Path
sys.path.insert(0,os.environ["ATOMDB_PYTHON_SDK"])
from atomdb import Database,Unsigned

def run(dataset,sqlpath,paths,out):
    s=sqlite3.connect("file:"+str(sqlpath)+"?mode=ro",uri=True)
    native=[Database(None,p,password=b"public benchmark only") for p in paths]
    rng=random.Random(1527)
    proc=[]
    try:
        def repeat(name,sqlite_query,native_query,params,convert=lambda a:a,unordered=False):
            st=[];times=[[] for _ in native];rows=0
            for args in params:
                t=time.perf_counter_ns();expected=s.execute(sqlite_query,args).fetchall();st.append(time.perf_counter_ns()-t)
                rows+=len(expected)
                for d,durations in zip(native,times):
                    actual=[];t=time.perf_counter_ns();d.execute(native_query,convert(args),actual.append);durations.append(time.perf_counter_ns()-t)
                    if unordered:assert sorted(actual,key=repr)==sorted(expected,key=repr),name
                    else:assert actual==expected,(name,len(actual),len(expected))
            def stats(ts):return {"p50_ms":statistics.median(ts)/1e6,"p95_ms":sorted(ts)[math.ceil(.95*len(ts))-1]/1e6}
            rec={"query":name,"requests":len(params),"matched_rows_per_database":rows,"sqlite":stats(st),"native":{p.name:stats(v) for p,v in zip(paths,times)}}
            print(json.dumps(rec),flush=True);proc.append(rec)
        if dataset=="moma":
            keys=[k for k, in s.execute("SELECT id FROM artworks")]
            params=[(k,) for k in rng.sample(keys,200)]
            q="SELECT id,title,department FROM artworks WHERE id=?"
            repeat("artworks primary lookup",q,q,params,lambda a:(Unsigned(a[0]),))
            q="SELECT department,COUNT(*) FROM artworks GROUP BY department"
            repeat("text grouping",q,q,[()]*3,unordered=True)
            q="SELECT artist_id,COUNT(*) FROM links GROUP BY artist_id"
            repeat("numeric indexed grouping",q,q,[()]*3,unordered=True)
            q="SELECT a.id,a.title,p.displayname FROM artworks a JOIN links l ON a.id=l.artwork_id JOIN artists p ON l.artist_id=p.id WHERE a.id=? ORDER BY p.displayname"
            repeat("three-table join",q,q,params[:50],lambda a:(Unsigned(a[0]),))
        else:
            keys=[k for k, in s.execute("SELECT rowid FROM People")]
            params=[(k,) for k in rng.sample(keys,200)]
            repeat("people primary lookup","SELECT rowid,nameFirst,nameLast FROM People WHERE rowid=?","SELECT id,namefirst,namelast FROM people WHERE id=?",params,lambda a:(Unsigned(a[0]),))
            keys=[k for k, in s.execute("SELECT DISTINCT playerID FROM Batting WHERE playerID IS NOT NULL")]
            tparams=[(k,) for k in rng.sample(keys,200)]
            repeat("batting text index","SELECT rowid,playerID,yearID,HR FROM Batting WHERE playerID=? ORDER BY yearID,rowid","SELECT id,playerid,yearid,hr FROM batting WHERE playerid=? ORDER BY yearid,id",tparams)
            cparams=s.execute("SELECT playerID,yearID,stint FROM Batting WHERE playerID IS NOT NULL AND yearID IS NOT NULL AND stint IS NOT NULL ORDER BY rowid").fetchall()
            cparams=rng.sample(cparams,200)
            repeat("batting composite equality","SELECT rowid,playerID,yearID,HR FROM Batting WHERE playerID=? AND yearID=? AND stint=? ORDER BY rowid","SELECT id,playerid,yearid,hr FROM batting WHERE playerid=? AND yearid=? AND stint=? ORDER BY id",cparams)
            repeat("people/batting join","SELECT p.rowid,b.rowid,p.nameFirst,b.yearID,b.HR FROM People p JOIN Batting b ON p.playerID=b.playerID WHERE p.rowid=? ORDER BY b.yearID,b.rowid","SELECT p.id,b.id,p.namefirst,b.yearid,b.hr FROM people p JOIN batting b ON p.playerid=b.playerid WHERE p.id=? ORDER BY b.yearid,b.id",params[:50],lambda a:(Unsigned(a[0]),))
        result={"dataset":dataset,"sqlite_bytes":sqlpath.stat().st_size,"native_bytes":{p.name:p.stat().st_size for p in paths},"queries":proc,"caveat":"native encrypted, SQLite plaintext; shared VM, warm/repeated workload"}
        out.write_text(json.dumps(result,indent=2))
    finally:
        s.close()
        for d in native:d.close()

if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("dataset",choices=("moma","lahman"));p.add_argument("sqlite",type=Path);p.add_argument("out",type=Path);p.add_argument("native",type=Path,nargs="+");a=p.parse_args();run(a.dataset,a.sqlite,a.native,a.out)
