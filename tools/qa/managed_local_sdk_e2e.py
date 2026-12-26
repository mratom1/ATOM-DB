"""Actual Python/C ABI managed relational rotation; disposable local fixture."""
import argparse
import os
import pathlib
import sys
import tempfile
ROOT=pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0,str(ROOT/"sdk/python"))
from atomdb import connect_managed,AtomError,Unsigned

def main():
    ap=argparse.ArgumentParser()
    ap.add_argument("--library",default=str(ROOT/"target/release/libatomdb.so"))
    args=ap.parse_args()
    with tempfile.TemporaryDirectory() as d:
        path=pathlib.Path(d)/"managed"
        mg=os.urandom(32);old=b"disposable old fixture";new=b"disposable new fixture";key=os.urandom(32)
        with connect_managed(path,library=args.library,create=True,password=old,management_key=mg) as db:
            db.execute("CREATE TABLE items(id UNSIGNED PRIMARY KEY,label TEXT); CREATE UNIQUE INDEX ix ON items(label)")
            db.execute("INSERT INTO items VALUES(?,?)",(Unsigned(2**64-1),"မြန်မာ"))
            a=db.checkpoint();assert len(a)==24 and int.from_bytes(a[16:],"little")==0
            assert db.rotate_data_key(0,new,key=key)==1
            b=db.checkpoint();assert b[:16]==a[:16] and int.from_bytes(b[16:],"little")==1
            assert db.query("SELECT label FROM items WHERE id=?",(Unsigned(2**64-1),))==[("မြန်မာ",)]
            try: db.rotate_data_key(0,old);raise AssertionError("stale epoch accepted")
            except AtomError:pass
            db.execute("UPDATE items SET label=? WHERE id=?",("changed",Unsigned(2**64-1)))
            assert db.check()==(1,1)
        try:
            with connect_managed(path,library=args.library,password=old,management_key=mg):raise AssertionError("old data credential accepted")
        except AtomError:pass
        with connect_managed(path,library=args.library,password=new,key=key,management_key=mg,minimum_checkpoint=b) as db:
            assert db.query("SELECT label FROM items")==[("changed",)]
            assert db.check()==(1,1)
        print("PASS: managed native C ABI and Python fresh data-key rotation, stale epoch denial, exact u64/Unicode, old credential rejected and reopened.")
if __name__=="__main__":main()
