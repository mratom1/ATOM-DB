"""Install SDK or use PYTHONPATH=sdk/python. Creates a NEW encrypted database."""
import argparse,getpass
from atomdb import connect,Unsigned
p=argparse.ArgumentParser();p.add_argument("database");a=p.parse_args()
with connect(a.database,create=True,password=getpass.getpass("New database password: ").encode()) as db:
    db.execute("CREATE TABLE notes(id UNSIGNED PRIMARY KEY, note TEXT NOT NULL)")
    db.execute("INSERT INTO notes VALUES(?,?)",(Unsigned(1),"မင်္ဂလာပါ"))
    db.execute("UPDATE notes SET note=? WHERE id=?",("ATOM DB မြန်မာ",Unsigned(1)))
    print(db.query("SELECT id,note FROM notes WHERE id=?",(Unsigned(1),)))
    print("Integrity tables, records:",db.check())
