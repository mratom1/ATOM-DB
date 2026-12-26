"""Independent real CLI processes; operator transports opaque encrypted archives."""
import argparse, hashlib, os, pathlib, shutil, subprocess, tempfile
ROOT=pathlib.Path(__file__).resolve().parents[2]
def main():
    p=argparse.ArgumentParser();p.add_argument("--cli",type=pathlib.Path,default=ROOT/"target/release/atomdb");a=p.parse_args();cli=a.cli.resolve()
    def call(*args,ok=True):
        r=subprocess.run([str(cli),*map(str,args)],capture_output=True,text=True,timeout=60)
        assert (r.returncode==0)==ok,(args[0],r.stdout,r.stderr)
        return r.stdout
    mask=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-replica-cli-") as td:
            root=pathlib.Path(td);primary=root/"primary";follower=root/"follower";primary.mkdir();follower.mkdir()
            pw=primary/"pw";pw.write_bytes(b"disposable primary password");outpw=follower/"pw";outpw.write_bytes(b"disposable follower password")
            source=primary/"source.atomdb";arc=primary/"archive";rep=follower/"archive";key=primary/"key";key2=follower/"key"
            cp0=primary/"base.cp";cp1=primary/"mid.cp";cp2=primary/"head.cp";b0=primary/"base.bundle";b1=primary/"suffix.bundle";budget=64*1024*1024
            call("pitr-key-generate",key);shutil.copy2(key,key2)
            call("--encrypted",pw,"journal-create",source);call("--encrypted",pw,"journal-put",source,1,"base")
            call("--encrypted",pw,"pitr-init",source,arc,key,cp0)
            original=hashlib.sha256(source.read_bytes()).hexdigest()
            call("pitr-export-bundle",arc,key,"-",cp0,b0,budget)
            assert hashlib.sha256(source.read_bytes()).hexdigest()==original
            for f in (cp0,b0):shutil.copy2(f,follower/f.name)
            call("pitr-import-bundle",rep,key2,"-",follower/cp0.name,follower/b0.name,budget)
            call("pitr-import-bundle",rep,key2,"-",follower/cp0.name,follower/b0.name,budget,ok=False)
            call("--encrypted",pw,"pitr-put",source,arc,key,cp0,cp1,2**64-1,"မြန်မာ")
            call("--encrypted",pw,"pitr-put",source,arc,key,cp1,cp2,1,"changed")
            historical=primary/"historical.cp"
            call("pitr-checkpoint-at",arc,key,cp2,2,historical)
            assert historical.read_bytes()==cp1.read_bytes()
            call("pitr-export-bundle",arc,key,cp0,cp2,b1,budget)
            for f in (cp1,cp2,b1):shutil.copy2(f,follower/f.name)
            rb=follower/b1.name
            tampered=follower/"damaged.bundle";bad=bytearray(rb.read_bytes());bad[-1]^=1;tampered.write_bytes(bad)
            call("pitr-import-bundle",rep,key2,follower/cp0.name,follower/cp2.name,tampered,budget,ok=False)
            assert "head_generation=1" in call("pitr-inspect",rep,key2,follower/cp0.name)
            call("pitr-import-bundle",rep,key2,follower/cp0.name,follower/cp2.name,rb,budget)
            assert "head_generation=3" in call("pitr-inspect",rep,key2,follower/cp2.name)
            # No access to the primary database/keys required by recipient.
            primary.rename(root/"primary-offline")
            old=follower/"historical.atomdb";current=follower/"latest.atomdb"
            call("--encrypted",outpw,"pitr-recover",rep,key2,2,old,follower/cp2.name)
            call("--encrypted",outpw,"pitr-recover",rep,key2,3,current,follower/cp2.name)
            assert call("--encrypted",outpw,"get",old,1).strip()=="1\t62617365"
            assert call("--encrypted",outpw,"get",current,1).strip()=="1\t6368616e676564"
            assert call("--encrypted",outpw,"get",current,2**64-1).strip()==f"{2**64-1}\t"+"မြန်မာ".encode().hex()
            print("PASS real primary/follower CLI: bootstrap and incremental transfer, independently pinned checkpoints, rejected replay/tamper, exact historical and latest replica recovery after primary offline.")
    finally:os.umask(mask)
if __name__=="__main__":main()
