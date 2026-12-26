"""Small loopback-only inventory API example using the native ATOM DB SDK.
Production web apps must use their own user identity, HTTPS reverse proxy,
request limits, authorization, logging and trusted secret storage.
"""
import argparse, hmac, json, os, pathlib, sys
from http.server import HTTPServer, BaseHTTPRequestHandler
from urllib.parse import urlsplit
from atomdb import connect_remote, AtomError, Unsigned

def read_secret(name):
    return pathlib.Path(os.environ[name]).read_bytes()
def item_id(value):
    if not isinstance(value,str) or not value.isascii() or not value.isdecimal():raise ValueError("ID must be an unsigned decimal string")
    n=int(value)
    if n>=2**64:raise ValueError("ID overflow")
    return Unsigned(n)
def label(value):
    if not isinstance(value,str) or len(value.encode("utf-8"))>4096:raise ValueError("label length")
    return value

class Handler(BaseHTTPRequestHandler):
    def log_message(self,fmt,*args):pass
    def reply(self,status,value):
        data=json.dumps(value,ensure_ascii=False).encode("utf-8")
        self.send_response(status);self.send_header("Content-Type","application/json; charset=utf-8");self.send_header("Content-Length",str(len(data)));self.send_header("Cache-Control","no-store");self.end_headers();self.wfile.write(data)
    def authorized(self):
        if not hmac.compare_digest(self.headers.get("Authorization",""),"Bearer "+self.server.api_token):
            self.reply(401,{"error":"unauthorized"});return False
        return True
    def body(self):
        if self.headers.get("Content-Type","").split(";")[0]!="application/json":raise ValueError("JSON required")
        length=int(self.headers.get("Content-Length","0"))
        if length<1 or length>8192:raise ValueError("invalid body length")
        body=json.loads(self.rfile.read(length))
        if not isinstance(body,dict):raise ValueError("JSON object required")
        return body
    def handle_request(self,method):
        if not self.authorized():return
        try:
            parts=urlsplit(self.path).path.strip("/").split("/")
            if not parts or parts[0]!="items":self.reply(404,{"error":"not found"});return
            if method=="GET" and len(parts)==1:
                rows=self.server.db.query("SELECT id,label FROM items ORDER BY id LIMIT 100")
                self.reply(200,[{"id":str(r[0]),"label":r[1]} for r in rows]);return
            if method=="POST" and len(parts)==1:
                b=self.body();i=item_id(b["id"]);v=label(b["label"])
                self.server.db.execute("INSERT INTO items VALUES(?,?)",(i,v));self.reply(201,{"id":str(i),"label":v});return
            if len(parts)==2:
                i=item_id(parts[1])
                if method=="GET":
                    rows=self.server.db.query("SELECT id,label FROM items WHERE id=?",(i,),limit=1)
                    if not rows:self.reply(404,{"error":"not found"});return
                    self.reply(200,{"id":str(rows[0][0]),"label":rows[0][1]});return
                if method=="PATCH":
                    self.server.db.execute("UPDATE items SET label=? WHERE id=?",(label(self.body()["label"]),i));self.reply(200,{"id":str(i)});return
                if method=="DELETE":
                    self.server.db.execute("DELETE FROM items WHERE id=?",(i,));self.reply(200,{"id":str(i)});return
            self.reply(404,{"error":"not found"})
        except (ValueError,KeyError,TypeError,json.JSONDecodeError):self.reply(400,{"error":"invalid request"})
        except AtomError as e:
            # Never expose native database details, credentials, or SQL to
            # unauthenticated/untrusted web users. Do not retry uncertain writes.
            status=503 if e.status in (3,6,9,11,12) else 403 if e.status==10 else 409
            self.reply(status,{"error":"database operation failed"})
    def do_GET(self):self.handle_request("GET")
    def do_POST(self):self.handle_request("POST")
    def do_PATCH(self):self.handle_request("PATCH")
    def do_DELETE(self):self.handle_request("DELETE")

def main():
    p=argparse.ArgumentParser();p.add_argument("--port",type=int,default=8080);opt=p.parse_args()
    token=os.environ.get("ATOMDB_DEMO_API_TOKEN","")
    if len(token)<24:raise ValueError("set a random API token at least 24 characters")
    with connect_remote(os.environ["ATOMDB_ADDRESS"],os.environ["ATOMDB_HOSTNAME"],os.environ["ATOMDB_CA_FILE"],os.environ["ATOMDB_USERNAME"],read_secret("ATOMDB_PASSWORD_FILE"),db_identity=os.environ["ATOMDB_DATABASE_ID"],private_key_der=read_secret("ATOMDB_PRIVATE_KEY_FILE")) as db:
        with HTTPServer(("127.0.0.1",opt.port),Handler) as server:
            server.db=db;server.api_token=token
            print(f"http://127.0.0.1:{server.server_port}",flush=True);server.serve_forever()
if __name__=="__main__":main()
