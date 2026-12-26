"""Verify real previous and current binaries interoperate on legacy v1 archives."""
import argparse, hashlib, os, pathlib, subprocess, tempfile
def main():
    p=argparse.ArgumentParser();p.add_argument("--old",required=True,type=pathlib.Path);p.add_argument("--new",required=True,type=pathlib.Path);a=p.parse_args()
    def call(exe,*args,ok=True):
        r=subprocess.run([str(exe.resolve()),*map(str,args)],capture_output=True,text=True,timeout=60)
        assert (r.returncode==0)==ok,(args[0],r.stdout,r.stderr)
        return r.stdout
    mask=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-pitr-compat-") as td:
            d=pathlib.Path(td);pw=d/"db.pw";outpw=d/"out.pw";pw.write_bytes(b"legacy fixture password");outpw.write_bytes(b"destination fixture password")
            k=d/"archive.key";call(a.old,"pitr-key-generate",k)
            s=d/"legacy.atomdb";arc=d/"archive";cp0=d/"cp0";cp1=d/"cp1";cp2=d/"cp2"
            call(a.old,"--encrypted",pw,"journal-create",s)
            call(a.old,"--encrypted",pw,"journal-put",s,1,"legacy")
            call(a.old,"--encrypted",pw,"pitr-init",s,arc,k,cp0)
            assert (arc/"base.pitr").read_bytes()[:8]==b"ATPITR01"
            assert "archive_format=ATPITR01" in call(a.new,"pitr-inspect",arc,k,cp0)
            call(a.new,"--encrypted",pw,"pitr-put",s,arc,k,cp0,cp1,2,"မြန်မာ")
            assert "head_generation=2" in call(a.old,"pitr-inspect",arc,k,cp1)
            call(a.old,"--encrypted",pw,"pitr-put",s,arc,k,cp1,cp2,3,"old after new")
            assert "head_generation=3" in call(a.new,"pitr-inspect",arc,k,cp2)
            for f in arc.glob("*.pitr"):assert f.read_bytes()[:8]==b"ATPITR01"
            before=hashlib.sha256(s.read_bytes()).hexdigest()
            for exe,label in ((a.old,"old"),(a.new,"new")):
                dest=d/f"restore-{label}.atomdb"
                call(exe,"--encrypted",outpw,"pitr-recover",arc,k,3,dest,cp2)
                val=call(exe,"--encrypted",outpw,"get",dest,2)
                assert val.strip()=="2\t"+"မြန်မာ".encode().hex()
                assert "6f6c64206166746572206e6577" in call(exe,"--encrypted",outpw,"get",dest,3)
            call(a.new,"pitr-select-time",arc,k,12345,cp2,ok=False)
            assert hashlib.sha256(s.read_bytes()).hexdigest()==before
            # New archive v2 must be rejected by old archive readers, not
            # incorrectly parsed as legacy or written through an old API.
            ns=d/"new.atomdb";na=d/"timed";ncp=d/"new.cp"
            call(a.new,"--encrypted",pw,"journal-create",ns)
            call(a.new,"--encrypted",pw,"journal-put",ns,1,"new")
            call(a.new,"--encrypted",pw,"pitr-init",ns,na,k,ncp)
            assert (na/"base.pitr").read_bytes()[:8]==b"ATPITR02"
            before=hashlib.sha256(ns.read_bytes()).hexdigest()
            call(a.old,"pitr-inspect",na,k,ncp,ok=False)
            call(a.old,"--encrypted",pw,"pitr-put",ns,na,k,ncp,d/"invalid.cp",2,"must reject",ok=False)
            assert hashlib.sha256(ns.read_bytes()).hexdigest()==before and not (d/"invalid.cp").exists()
            print("PASS: actual previous binary v1 archive creation; current append; old append and old/current exact recovery; no invented v1 timestamps; previous reader/writer fail closed on new v2 archive.")
    finally:os.umask(mask)
if __name__=="__main__":main()
