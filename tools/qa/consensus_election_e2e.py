"""Independent CLI processes, fixed signed membership, restart and partitioned message delivery."""
import argparse, pathlib, subprocess, tempfile, os
ROOT=pathlib.Path(__file__).resolve().parents[2]

def run(*args,ok=True):
    r=subprocess.run([str(x) for x in args],capture_output=True,text=True,timeout=60)
    if ok: assert r.returncode==0,(args[1],r.stdout,r.stderr)
    else: assert r.returncode!=0,(args[1],r.stdout,r.stderr)
    return r.stdout.strip()

def main():
    ap=argparse.ArgumentParser();ap.add_argument("--cli",type=pathlib.Path,default=ROOT/"target/release/atomdb-election");a=ap.parse_args()
    mask=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-election-processes-") as td:
            p=pathlib.Path(td);cli=a.cli;cluster="31"*32;owner=p/"owner.der";ownerpub=p/"owner.pub";members=p/"members"
            run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",owner);run(cli,"key-public",owner,ownerpub)
            pairs=[];nodes={}
            for i in range(1,4):
                der=p/f"n{i}.der";pub=p/f"n{i}.pub";key=p/f"n{i}.key";state=p/f"n{i}.state";state.mkdir(mode=0o700)
                run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",der);run(cli,"key-public",der,pub)
                run("openssl","rand","-out",key,32)
                nodeid=f"{i:02x}"*16;pairs.extend([nodeid,pub]);nodes[i]=(nodeid,der,key,state)
            pin=run(cli,"membership-sign",owner,cluster,1,members,*pairs).split("=")[1]
            cfg=[members,ownerpub,cluster,1,pin];genesis="0:0:"+"00"*64
            def common(i):return [*cfg,*nodes[i]]
            def path(name):return p/name
            for i in nodes:run(cli,"node-init",*common(i),genesis,genesis,path(f"f{i}"))
            def start(i,name,floor):
                rq=path(name+".req");v=path(name+".vote");f=path(name+".floor");out=run(cli,"node-start",*common(i),floor,rq,v,f)
                return rq,v,f,out
            ra,va,fa,_=start(1,"a",path("f1"));rb,vb,fb,_=start(2,"b",path("f2"))
            # Partitioned delivery: each candidate has only its self vote.
            run(cli,"certificate",*cfg,ra,path("minority.cert"),va,ok=False)
            run(cli,"certificate",*cfg,rb,path("mixed.cert"),va,vb,ok=False)
            run(cli,"certificate",*cfg,ra,path("duplicated.cert"),va,va,ok=False)
            vote=path("c-to-a.vote");fc=path("c-to-a.floor")
            assert "vote=granted" in run(cli,"node-vote",*common(3),path("f3"),ra,vote,fc)
            # New processes with durable floors cannot vote for the competing candidate.
            denied=path("c-to-b.vote");fc2=path("c-denied.floor")
            assert "vote=denied" in run(cli,"node-vote",*common(3),fc,rb,denied,fc2);assert not denied.exists();assert fc2.read_bytes()==fc.read_bytes()
            cert=path("a.cert");assert "term=1" in run(cli,"certificate",*cfg,ra,cert,va,vote);assert "candidate="+nodes[1][0] in run(cli,"verify-certificate",*cfg,cert)
            # Candidate restart preserves and reissues exact logical self-vote.
            rra=path("resume.req");rva=path("resume.vote");rfa=path("resume.floor")
            assert "term=1" in run(cli,"node-resume",*common(1),fa,rra,rva,rfa);assert rfa.read_bytes()==fa.read_bytes()
            run(cli,"certificate",*cfg,rra,path("resume.cert"),rva,vote)
            # New term permits a different candidate; stale-term replay is denied.
            rb2,vb2,fb2,_=start(2,"b2",fb)
            forged=path("forged.req");bad=bytearray(rb2.read_bytes());bad[-1]^=1;forged.write_bytes(bad)
            run(cli,"node-vote",*common(3),fc2,forged,path("forged.vote"),path("forged.floor"),ok=False);assert not path("forged.floor").exists()
            vb3=path("c-to-b2.vote");fc3=path("c-to-b2.floor")
            assert "vote=granted" in run(cli,"node-vote",*common(3),fc2,rb2,vb3,fc3)
            cert2=path("b2.cert");assert "term=2" in run(cli,"certificate",*cfg,rb2,cert2,vb2,vb3)
            assert "vote=denied" in run(cli,"node-vote",*common(3),fc3,ra,path("stale.vote"),path("stale.floor"))
            # Historical certificate remains verifiable but isn't a lease.
            assert "historical_election_certificate=true term=1" in run(cli,"verify-certificate",*cfg,cert)
            # Exact independent floor detects a deleted tail on restart.
            state=nodes[3][3];tail=sorted(state.glob("state-*.vote"))[-1];data=tail.read_bytes();tail.unlink()
            run(cli,"node-inspect",*common(3),fc3,path("rollback.floor"),ok=False)
            tail.write_bytes(data[:-1]);run(cli,"node-inspect",*common(3),fc3,path("torn.floor"),ok=False)
            tail.write_bytes(data);assert "term=2" in run(cli,"node-inspect",*common(3),fc3,path("verified.floor"))
            print("PASS 3 independent node stores/processes; minority and duplicate votes denied; same-term split prevented across restart; durable exact self-vote resumed; authenticated higher term; stale replay, forged request, rollback and torn record denied; historical certificates only")
    finally:os.umask(mask)
if __name__=="__main__":main()
