"""Isolated actual strict owner-key TLS relational server per SDK, no public listener."""
import os,sys,pathlib,tempfile,subprocess as sp,argparse
ROOT=pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0,str(ROOT/"sdk/python"))
from atomdb import connect_remote,Unsigned,AtomError

def run(*args,env=None,cwd=None):
    o=sp.run([str(a) for a in args],capture_output=True,text=True,env=env,cwd=cwd)
    if o.returncode:raise RuntimeError(f"command failed: {args[0]}: {o.stderr[-3000:]} {o.stdout[-3000:]}")
    return o.stdout.strip()

def python_client(env):
    common=dict(address=env["ATOMDB_QA_ADDR"],hostname="localhost",ca_file=env["ATOMDB_QA_CA"],db_identity=env["ATOMDB_QA_ID"],library=env["ATOMDB_NATIVE_LIBRARY"])
    owner=dict(username="owner",password=pathlib.Path(env["ATOMDB_QA_OWNER_PW"]).read_bytes(),private_key_der=pathlib.Path(env["ATOMDB_QA_OWNER_KEY"]).read_bytes())
    reader=dict(username="reader",password=pathlib.Path(env["ATOMDB_QA_READER_PW"]).read_bytes(),private_key_der=pathlib.Path(env["ATOMDB_QA_READER_KEY"]).read_bytes())
    with connect_remote(**common,**owner) as d:
        d.execute("INSERT INTO items VALUES (?,?)",(Unsigned(7),"Python မြန်မာ"))
        assert d.query("SELECT label FROM items WHERE id=?",(Unsigned(7),))==[("Python မြန်မာ",)]
        rows=[]
        d.execute_batch("UPDATE items SET label=? WHERE id=?; SELECT label FROM items WHERE id=?; UPDATE items SET label=? WHERE id=?",("batch; မြန်မာ",Unsigned(7),Unsigned(7),"Python မြန်မာ",Unsigned(7)),rows.append)
        assert rows==[("batch; မြန်မာ",)]
        try:
            d.execute_batch("INSERT INTO items VALUES(8,'temporary'); INSERT INTO items VALUES(7,'duplicate')")
            raise AssertionError("duplicate accepted")
        except AtomError:pass
        assert d.query("SELECT label FROM items WHERE id=8")==[]

        try:d.query("DELETE FROM items WHERE id=7");raise AssertionError("read-only bypass")
        except AtomError:pass
    with connect_remote(**common,**reader) as r:
        try:r.execute("DELETE FROM items WHERE id=7");raise AssertionError("reader write")
        except AtomError:pass
        try:r.query("SELECT label FROM secret");raise AssertionError("reader accessed private table")
        except AtomError:pass
        assert r.query("SELECT label FROM items WHERE id=?",(Unsigned(7),))==[("Python မြန်မာ",)]
    bad=dict(owner);bad["private_key_der"]=reader["private_key_der"]
    try:
        with connect_remote(**common,**bad):raise AssertionError("wrong key accepted")
    except AtomError:pass
    print("Python remote: real hybrid TLS, ML-DSA login, CRUD, reader ACL, wrong key and read-only query gate passed")

def test_language(language,library,go,node_addon,dotnet=None):
    core=ROOT/"target/release/atomdb";server=ROOT/"target/release/atomdb-server"
    with tempfile.TemporaryDirectory(prefix="atomdb-sdk-remote-") as tmp:
        old=os.umask(0o077)
        try:
            p=pathlib.Path(tmp);db=p/"db.atomdb";dbpw=p/"dbpw";dbpw.write_bytes(b"fixture storage password")
            cert=p/"tls.pem";tlskey=p/"tls.key";store=p/"users";audit=p/"audit"
            run(core,"--encrypted",dbpw,"rel-journal-create",db)
            run(core,"--encrypted",dbpw,"rel-journal-sql",db,"CREATE TABLE items(id UNSIGNED PRIMARY KEY,label TEXT); CREATE TABLE secret(id UNSIGNED PRIMARY KEY,label TEXT); INSERT INTO secret VALUES(1,'private');")
            id=run(server,"identity-rel",db,dbpw)
            group=[]
            for name,role,acl in [("owner","admin","-"),("reader","readonly","items")]:
                der=p/f"{name}.der";pub=p/f"{name}.pub";pw=p/f"{name}.pw";pw.write_bytes(f"fixture {name} password".encode())
                run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",der)
                run(server,"key-public",der,pub);group.extend([name,role,acl,pw,pub])
            run(server,"users-create-rel-key",store,id,*group)
            run("openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=localhost","-addext","subjectAltName=DNS:localhost","-addext","basicConstraints=critical,CA:FALSE","-keyout",tlskey,"-out",cert)
            proc=sp.Popen([str(x) for x in [server,"serve-rel",db,dbpw,store,cert,tlskey,audit,"127.0.0.1:0","--require-owner-keys","--rel-journal"]],stdout=sp.PIPE,stderr=sp.PIPE,text=True)
            try:
                line=proc.stdout.readline();addr=next(x for x in line.split() if x.startswith("127.0.0.1:"))
                env=os.environ.copy();env.update(ATOMDB_QA_ADDR=addr,ATOMDB_QA_ID=id,ATOMDB_QA_CA=str(cert),ATOMDB_QA_OWNER_PW=str(p/"owner.pw"),ATOMDB_QA_OWNER_KEY=str(p/"owner.der"),ATOMDB_QA_READER_PW=str(p/"reader.pw"),ATOMDB_QA_READER_KEY=str(p/"reader.der"),ATOMDB_NATIVE_LIBRARY=str(library),LD_LIBRARY_PATH=str(library.parent),CGO_LDFLAGS=f"-L{library.parent}",ATOMDB_NODE_ADDON=str(node_addon or ""))
                if language=="python":python_client(env)
                elif language=="go":print(run(go,"test","-v","-run","TestRemoteStrictKeyLogin",env=env,cwd=ROOT/"sdk/go"))
                elif language=="node":print(run("node",ROOT/"sdk/node/remote-test.js",env=env))
                elif language=="dotnet":print(run(dotnet,"run","--project",ROOT/"sdk/dotnet/Smoke","--no-restore","--","remote",env=env))
                elif language=="backend":
                    import urllib.request, urllib.error, json, secrets
                    token=secrets.token_hex(24)
                    env.update(ATOMDB_ADDRESS=addr,ATOMDB_HOSTNAME="localhost",ATOMDB_CA_FILE=str(cert),ATOMDB_USERNAME="owner",ATOMDB_PASSWORD_FILE=str(p/"owner.pw"),ATOMDB_DATABASE_ID=id,ATOMDB_PRIVATE_KEY_FILE=str(p/"owner.der"),ATOMDB_DEMO_API_TOKEN=token,PYTHONPATH=str(ROOT/"sdk/python"))
                    backend=sp.Popen([sys.executable,str(ROOT/"examples/developer/python/backend.py"),"--port","0"],env=env,stdout=sp.PIPE,stderr=sp.PIPE,text=True)
                    try:
                        base=backend.stdout.readline().strip();assert base.startswith("http://127.0.0.1:")
                        def request(method,path,body=None,authorized=True):
                            headers={"Content-Type":"application/json"}
                            if authorized:headers["Authorization"]="Bearer "+token
                            req=urllib.request.Request(base+path,method=method,data=json.dumps(body).encode() if body is not None else None,headers=headers)
                            with urllib.request.urlopen(req,timeout=10) as response:return response.status,json.load(response)
                        try:request("GET","/items",authorized=False);raise AssertionError("unauthorized HTTP")
                        except urllib.error.HTTPError as ex:assert ex.code==401
                        assert request("POST","/items",{"id":"7","label":"web မြန်မာ"})[0]==201
                        assert request("PATCH","/items/7",{"label":"updated"})[0]==200
                        assert request("GET","/items/7")[1]=={"id":"7","label":"updated"}
                        assert request("POST","/items",{"id":"8","label":"temporary"})[0]==201
                        assert request("DELETE","/items/8")[0]==200
                        assert request("GET","/items")[1]==[{"id":"7","label":"updated"}]
                        print("HTTP backend: bearer gate, remote strict TLS key auth, real POST/GET/PATCH/DELETE verified")
                    finally:backend.terminate();backend.wait(timeout=10)

                else:raise ValueError(language)
            finally:proc.terminate();proc.wait(timeout=10)
            assert not pathlib.Path(str(db)+".wal").exists()
            assert "verified_rows=2" in run(core,"--encrypted",dbpw,"rel-check",db)
        finally:os.umask(old)

if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("--library",required=True);p.add_argument("--go",default="go");p.add_argument("--node-addon");p.add_argument("--dotnet");p.add_argument("--languages",nargs="+",default=["python","go","node"]);a=p.parse_args()
    for lang in a.languages:test_language(lang,pathlib.Path(a.library).resolve(),a.go,pathlib.Path(a.node_addon).resolve() if a.node_addon else None,a.dotnet)
