"""Real strict PQ PKI + owner key end-to-end through Python and C ABI.
Requires local OpenSSL ML-DSA-65 and native server-pq build. Loopback only.
"""
import argparse
import os
import pathlib
import select
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "sdk/python"))
from atomdb import connect_remote, AtomError, Unsigned

def run(*args):
    result = subprocess.run([str(x) for x in args], text=True, capture_output=True, timeout=45)
    if result.returncode:
        raise RuntimeError(f"{args[0]} failed: {result.stderr[-1000:]} {result.stdout[-1000:]}")
    return result.stdout.strip()

def cert_pair(p, name, alg, root=None, root_key=None):
    key = p / (name + ".key")
    cert = p / (name + ".pem")
    if root is None:
        run("openssl", "req", "-x509", "-newkey", alg, "-nodes", "-days", "2",
            "-subj", f"/CN={name}", "-addext", "basicConstraints=critical,CA:TRUE",
            "-addext", "keyUsage=critical,keyCertSign,cRLSign", "-keyout", key, "-out", cert)
    else:
        csr, ext = p / (name + ".csr"), p / (name + ".ext")
        ext.write_text("basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:localhost\n")
        run("openssl", "req", "-new", "-newkey", alg, "-nodes", "-subj", f"/CN={name}",
            "-keyout", key, "-out", csr)
        run("openssl", "x509", "-req", "-in", csr, "-CA", root, "-CAkey", root_key,
            "-CAcreateserial", "-days", "2", "-extfile", ext, "-out", cert)
    return cert,key

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--library", type=pathlib.Path, default=ROOT/"target/release/libatomdb.so")
    parser.add_argument("--server", type=pathlib.Path, default=ROOT/"target/release/atomdb-server")
    parser.add_argument("--cli", type=pathlib.Path, default=ROOT/"target/release/atomdb")
    args=parser.parse_args()
    previous_umask=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-pq-cert-qa-") as directory:
            p=pathlib.Path(directory)
            db, dbpw, userpw, userkey, pub, users = [p/x for x in ("data.atomdb","db.pw","user.pw","owner.der","owner.pub","users")]
            dbpw.write_bytes(b"fixture storage password")
            userpw.write_bytes(b"fixture owner password")
            run(args.cli, "--encrypted", dbpw, "rel-journal-create", db)
            run(args.cli, "--encrypted", dbpw, "rel-journal-sql", db, "CREATE TABLE items(id UNSIGNED PRIMARY KEY,label TEXT)")
            ident=run(args.server, "identity-rel", db, dbpw)
            run("openssl", "genpkey", "-algorithm", "ML-DSA-65", "-outform", "DER", "-out", userkey)
            run(args.server, "key-public", userkey, pub)
            run(args.server, "users-create-rel-key", users, ident, "owner", "admin", "-", userpw, pub)
            root,rkey=cert_pair(p,"pq-root","ML-DSA-65")
            cert,key=cert_pair(p,"pq-server","ML-DSA-65",root,rkey)
            classical,_=cert_pair(p,"classical-root","rsa:2048")
            mixed=p/"mixed.pem";mixed.write_bytes(root.read_bytes()+classical.read_bytes())
            proc=subprocess.Popen([str(x) for x in (args.server,"serve-rel",db,dbpw,users,cert,key,p/"audit",
                "127.0.0.1:0","--require-owner-keys","--rel-journal","--strict-pq-certs")],
                stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
            try:
                if not select.select([proc.stdout],[],[],20)[0]:
                    raise RuntimeError("server startup timeout")
                startup=proc.stdout.readline()
                if not startup:
                    raise RuntimeError("server startup failed: "+proc.stderr.read())
                assert "ML-DSA-65 certificate chain and handshake" in startup
                addr=next(x for x in startup.split() if x.startswith("127.0.0.1:"))
                common=dict(address=addr,hostname="localhost",ca_file=root,username="owner",
                    password=userpw.read_bytes(),db_identity=ident,private_key_der=userkey.read_bytes(),
                    library=args.library.resolve(),require_pq_cert=True)
                with connect_remote(**common) as client:
                    client.execute("INSERT INTO items VALUES(?,?)",(Unsigned(1),"မြန်မာ PQ certificate"))
                    assert client.query("SELECT label FROM items WHERE id=?", (Unsigned(1),))==[("မြန်မာ PQ certificate",)]
                for change in (dict(ca_file=classical),dict(ca_file=mixed),dict(hostname="wrong.example")):
                    try:
                        with connect_remote(**(common|change)):
                            raise AssertionError("strict certificate downgrade or hostname bypass")
                    except AtomError:
                        pass
                sql=p/"read.sql";sql.write_text("SELECT label FROM items WHERE id=1")
                result=run(args.server,"--strict-pq-certs","--key-login",ident,userkey,
                    "client-sql",addr,"localhost",root,"owner",userpw,sql)
                assert "statement completed" in result and "PQ certificate" in result, repr(result)
                print("PASS: ML-DSA-65 TLS certificates, hybrid TLS, bound owner key login, Python C ABI CRUD, wrong/mixed roots and wrong hostname rejected, strict CLI query")
            finally:
                proc.terminate();proc.wait(timeout=15)
            output=run(args.cli,"--encrypted",dbpw,"rel-check",db)
            assert "verified_rows=1" in output, output
            print(output)
    finally:
        os.umask(previous_umask)

if __name__=="__main__":
    main()
