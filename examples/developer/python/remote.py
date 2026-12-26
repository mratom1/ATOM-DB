"""Connect to a previously provisioned strict relational server."""
import argparse,getpass,pathlib
from atomdb import connect_remote
p=argparse.ArgumentParser();p.add_argument("address");p.add_argument("hostname");p.add_argument("ca");p.add_argument("username");p.add_argument("db_id");p.add_argument("private_der");p.add_argument("sql");a=p.parse_args()
with connect_remote(a.address,a.hostname,a.ca,a.username,getpass.getpass("Account password: ").encode(),db_identity=a.db_id,private_key_der=pathlib.Path(a.private_der).read_bytes()) as db:
    for row in db.query(a.sql):print(row)
