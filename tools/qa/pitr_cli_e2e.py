"""Actual offline native CLI generation and recorded-time PITR disposable fixture."""
import argparse,hashlib,os,pathlib,subprocess,tempfile
ROOT=pathlib.Path(__file__).resolve().parents[2]
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def main():
    ap=argparse.ArgumentParser();ap.add_argument("--cli",type=pathlib.Path,default=ROOT/"target/release/atomdb");a=ap.parse_args()
    oldmask=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-pitr-cli-") as td:
            p=pathlib.Path(td);sourcepw=p/"source.pw";destpw=p/"dest.pw";sourcepw.write_bytes(b"disposable source password");destpw.write_bytes(b"disposable recovered password")
            def run(*args,success=True):
                r=subprocess.run([str(a.cli.resolve()),*map(str,args)],capture_output=True,text=True,timeout=60)
                if success:assert r.returncode==0,(r.stdout,r.stderr)
                else:assert r.returncode!=0,(r.stdout,r.stderr)
                return r.stdout
            def enc(*args,secret=sourcepw,success=True):return run("--encrypted",secret,*args,success=success)
            def gen(cp):return int.from_bytes(cp.read_bytes()[40:48],"big")
            def fields(out):return dict(x.split("=",1) for x in out.split() if "=" in x)
            def times(arc,k,cp):
                v=fields(run("pitr-inspect",arc,k,cp))
                assert v["archive_format"]=="ATPITR02"
                return int(v["base_recorded_ms"]),int(v["head_recorded_ms"])
            key=p/"archive.key";run("pitr-key-generate",key);assert len(key.read_bytes())==32
            run("pitr-key-generate",key,success=False)
            raw=p/"raw.atomdb";arc=p/"raw-archive";cp0=p/"raw0.cp";cp1=p/"raw1.cp";cp2=p/"raw2.cp";cp3=p/"raw3.cp"
            enc("journal-create",raw);enc("journal-put",raw,7,"base")
            enc("pitr-init",raw,arc,key,cp0)
            base_time,_=times(arc,key,cp0)
            before=sha(raw);enc("journal-put",raw,99,"not archived",success=False);enc("put",raw,99,"not archived",success=False);assert sha(raw)==before
            enc("pitr-put",raw,arc,key,cp0,cp1,2**64-1,"မြန်မာ")
            _,middle_time=times(arc,key,cp1)
            before=sha(raw);enc("pitr-delete",raw,arc,key,cp1,cp1,7,success=False);assert sha(raw)==before
            alias=p/"archive-alias";alias.symlink_to(arc,target_is_directory=True)
            enc("pitr-delete",raw,arc,key,cp1,alias/"misplaced.cp",7,success=False)
            run("pitr-checkpoint",arc,key,cp1,alias/"misplaced.cp",success=False)
            enc("pitr-recover",arc,key,gen(cp1),alias/"misplaced.atomdb",cp1,secret=destpw,success=False)
            assert sha(raw)==before and not (arc/"misplaced.cp").exists() and not (arc/"misplaced.atomdb").exists()

            enc("pitr-put",raw,arc,key,cp1,cp2,7,"changed")
            enc("pitr-delete",raw,arc,key,cp2,cp3,2**64-1)
            head=gen(cp3);assert head==gen(cp0)+3
            inspected=run("pitr-inspect",arc,key,cp3);assert f"head_generation={head}" in inspected
            _,head_time=times(arc,key,cp3)
            assert base_time<middle_time<head_time
            selected=fields(run("pitr-select-time",arc,key,middle_time,cp3))
            assert int(selected["selected_generation"])==gen(cp1) and int(selected["selected_recorded_ms"])==middle_time
            for bad_time in (base_time-1,head_time+1):
                run("pitr-select-time",arc,key,bad_time,cp3,success=False)
                bad_dest=p/f"invalid-time-{bad_time}.atomdb"
                enc("pitr-recover-time",arc,key,bad_time,bad_dest,cp3,secret=destpw,success=False);assert not bad_dest.exists()
            exported=p/"raw-current.cp";run("pitr-checkpoint",arc,key,cp2,exported);assert exported.read_bytes()==cp3.read_bytes()
            r1=p/"raw-before.atomdb";r2=p/"raw-middle.atomdb";r3=p/"raw-latest.atomdb"
            before=sha(raw);archive_before={x.name:sha(x) for x in arc.iterdir() if x.is_file() and x.suffix!=".lock"}
            enc("pitr-recover",arc,key,gen(cp0),r1,cp3,secret=destpw)
            enc("pitr-recover",arc,key,gen(cp1),r2,cp3,secret=destpw)
            enc("pitr-recover",arc,key,gen(cp3),r3,cp3,secret=destpw)
            rt=p/"raw-time.atomdb"
            out=fields(enc("pitr-recover-time",arc,key,middle_time,rt,cp3,secret=destpw))
            assert int(out["recovered_generation"])==gen(cp1)
            assert enc("get",rt,7,secret=destpw).strip()=="7\t62617365"
            assert enc("get",rt,2**64-1,secret=destpw).strip()==f"{2**64-1}\t"+"မြန်မာ".encode().hex()
            assert sha(raw)==before and archive_before=={x.name:sha(x) for x in arc.iterdir() if x.is_file() and x.suffix!=".lock"}
            assert enc("get",r1,7,secret=destpw).strip()=="7\t62617365"
            assert enc("get",r2,2**64-1,secret=destpw).strip()==f"{2**64-1}\t"+ "မြန်မာ".encode().hex()
            assert enc("get",r3,7,secret=destpw).strip()=="7\t6368616e676564"
            enc("get",r3,2**64-1,secret=destpw,success=False)
            enc("pitr-recover",arc,key,gen(cp3),r3,cp3,secret=destpw,success=False)
            wrong=p/"wrong.key";run("pitr-key-generate",wrong);never=p/"wrong.atomdb";enc("pitr-recover",arc,wrong,head,never,cp3,secret=destpw,success=False);assert not never.exists()
            # Actual relational schema + rows + indexes at two different generations.
            rel=p/"rel.atomdb";ra=p/"rel-archive";rk=p/"rel.key";r0=p/"rel0.cp";r1cp=p/"rel1.cp";r2cp=p/"rel2.cp";run("pitr-key-generate",rk)
            enc("rel-journal-create",rel)
            enc("rel-journal-sql",rel,"CREATE TABLE items(id UNSIGNED PRIMARY KEY,v TEXT); CREATE UNIQUE INDEX ix ON items(v); INSERT INTO items VALUES(1,'old')")
            enc("rel-pitr-init",rel,ra,rk,r0)
            before=sha(rel);enc("sql",rel,"INSERT INTO items VALUES(99,'not archived')",success=False);enc("rel-journal-sql",rel,"INSERT INTO items VALUES(99,'not archived')",success=False);assert sha(rel)==before
            enc("rel-pitr-sql",rel,ra,rk,r0,r1cp,"INSERT INTO items VALUES(2,'မြန်မာ'); UPDATE items SET v='new' WHERE id=1")
            _,rel_time=times(ra,rk,r1cp)
            enc("rel-pitr-sql",rel,ra,rk,r1cp,r2cp,"ALTER TABLE items ADD COLUMN extra TEXT DEFAULT 'x'; DELETE FROM items WHERE id=2")
            first=p/"rel-old.atomdb";middle=p/"rel-mid.atomdb";latest=p/"rel-new.atomdb"
            before=sha(rel)
            for cp,dest in [(r0,first),(r1cp,middle),(r2cp,latest)]:enc("pitr-recover",ra,rk,gen(cp),dest,r2cp,secret=destpw)
            rt=p/"rel-time.atomdb"
            enc("pitr-recover-time",ra,rk,rel_time,rt,r2cp,secret=destpw)
            assert "မြန်မာ" in enc("sql",rt,"SELECT v FROM items ORDER BY id",secret=destpw)
            assert "verified_rows=2" in enc("rel-check",rt,secret=destpw)
            assert sha(rel)==before
            assert "old" in enc("sql",first,"SELECT v FROM items",secret=destpw)
            assert "မြန်မာ" in enc("sql",middle,"SELECT v FROM items ORDER BY id",secret=destpw)
            assert "new\tx" in enc("sql",latest,"SELECT v,extra FROM items",secret=destpw)
            assert "verified_rows=1" in enc("rel-check",latest,secret=destpw)
            assert "verified_rows=2" in enc("rel-check",middle,secret=destpw)
            # New archived source and existing output remain unchanged on malformed minimum.
            bad=p/"invalid.cp";bad.write_bytes(b"invalid");unwritten=p/"bad.atomdb"
            enc("pitr-recover",ra,rk,gen(r2cp),unwritten,bad,secret=destpw,success=False);assert not unwritten.exists()
            print("PASS native CLI: authenticated raw/relational generation and recorded-time recovery, exact historical Unicode/u64/schema/index rows, no-clobber, wrong key/minimum denial, source unchanged, new destination credentials")
    finally:os.umask(oldmask)
if __name__=="__main__":main()
