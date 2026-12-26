"""Real independent strict-PQ processes: repair only an older uncommitted suffix."""
import argparse,hashlib,os,pathlib,socket,struct,subprocess,tempfile
from pq_certificate_sdk_e2e import cert_pair,ROOT
from consensus_election_e2e import run
from replica_follow_e2e import start,terminate
from managed_dek_e2e import wait_line,send

def main():
    ap=argparse.ArgumentParser();ap.add_argument("--cli",type=pathlib.Path,default=ROOT/"target/release/atomdb-election");a=ap.parse_args()
    mask=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-conflict-network-") as td:
            p=pathlib.Path(td);cli=a.cli;cluster="69"*32;owner=p/"owner.der";pub=p/"owner.pub";members=p/"members"
            run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",owner);run(cli,"key-public",owner,pub)
            ca,rk=cert_pair(p,"root","ML-DSA-65");sockets=[socket.socket() for _ in range(3)]
            for s in sockets:s.bind(("127.0.0.1",0))
            ports=[s.getsockname()[1] for s in sockets]
            for s in sockets:s.close()
            nodes={};pairs=[]
            for i in range(1,4):
                der=p/f"n{i}.der";kp=p/f"n{i}.pub";key=p/f"n{i}.key";state=p/f"state{i}";floors=p/f"floors{i}";state.mkdir(mode=0o700);floors.mkdir(mode=0o700)
                run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",der);run(cli,"key-public",der,kp);run("openssl","rand","-out",key,32)
                cert,tlskey=cert_pair(p,f"leaf{i}","ML-DSA-65",ca,rk)
                leaf=hashlib.blake2b(subprocess.check_output(["openssl","x509","-in",str(cert),"-outform","DER"])).hexdigest()
                node=f"{i:02x}"*16;addr=f"127.0.0.1:{ports[i-1]}";pairs.extend([node,kp])
                nodes[i]={"id":node,"der":der,"key":key,"state":state,"floors":floors,"cert":cert,"tlskey":tlskey,"leaf":leaf,"addr":addr}
            pin=run(cli,"membership-sign-raw",owner,cluster,1,members,*pairs).split("=")[1];cfg=[members,pub,cluster,1,pin];genesis="0:0:"+"00"*64
            def common(i):
                n=nodes[i];return [*cfg,n["id"],n["der"],n["key"],n["state"]]
            endpoints=p/"endpoints";rows=["ATOMDB-ELECTION-ENDPOINTS-V1\t"+pin]
            for n in nodes.values():rows.append("\t".join([n["id"],n["addr"],"localhost",str(ca),n["leaf"]]))
            endpoints.write_text("\n".join(rows)+"\n");epin=hashlib.blake2b(endpoints.read_bytes()).hexdigest()
            for i in nodes:
                run(cli,"node-init",*common(i),genesis,genesis,p/f"initial{i}")
                run(cli,"node-log-enable",*common(i),p/f"initial{i}",p/f"activated{i}")
            password=p/"password";password.write_bytes(b"native encrypted conflict fixture")
            replica=p/"replica1.atomdb"
            run(cli,"node-raw-create",*common(1),p/"activated1",replica,password,"none",4096)
            payloads=[]
            for name,value in [("old",b"ABANDONED old minority"),("new","NEW authorized မြန်မာ".encode())]:
                data=p/(name+".batch");data.write_bytes(b"ATDBRAW1"+struct.pack(">I",1)+b"\x01"+struct.pack(">QI",1,len(value))+value)
                expected=p/(name+".value");expected.write_bytes(value);payloads.append((data,expected))
            processes={}
            def latest(i):return max(nodes[i]["floors"].glob("floor-*.pin"))
            def anchor(i,name):d=p/name;d.write_bytes(latest(i).read_bytes());return d
            def launch(i,floor):
                n=nodes[i];proc,q=start([cli,"node-serve",*common(i),floor,endpoints,epin,n["cert"],n["tlskey"],n["floors"],1500,4]);processes[i]=(proc,q);wait_line(q,proc,"election_listener_ready=true")
            def stop(i,abrupt=False):
                proc,q=processes.pop(i)
                if abrupt:terminate(proc)
                else:send(proc,"stop");assert proc.wait(timeout=20)==0
            def command(i,txt,prefix):
                proc,q=processes[i];send(proc,txt);return wait_line(q,proc,prefix,timeout=45)
            def campaign(i,name):
                cert=p/name;result=command(i,f"campaign\t{cert}","election_campaign");assert "certified=true" in result,result;return cert
            def status(i,last,committed):
                s=command(i,"status","election_status");assert f"last_index={last}" in s and f"committed_index={committed}" in s,s
            try:
                launch(1,p/"activated1");launch(2,p/"activated2")
                old=campaign(1,"term1.cert");f2=anchor(2,"b-before");stop(2,True)
                s=command(1,f"replicate\t{old}\t{payloads[0][0]}","replication_result")
                assert "local_committed=false" in s,s;status(1,1,0);f1=anchor(1,"a-abandoned")
                stop(1,True)
                unchanged={f:hashlib.sha256(f.read_bytes()).digest() for f in nodes[1]["state"].glob("*.vote")}
                assert "native_replica_applied=0" in run(cli,"node-raw-apply",*common(1),f1,replica,password,"none",8)
                launch(2,f2);launch(3,p/"activated3")
                new=campaign(2,"term2.cert");s=command(2,f"replicate\t{new}\t{payloads[1][0]}","replication_result")
                assert "local_committed=true" in s and "remote_committed=1" in s,s
                status(2,1,1);status(3,1,1)
                launch(1,f1)
                s=command(2,f"catchup\t{nodes[1]['id']}\t1\t1","historical_catchup");assert "confirmed=1 next_index=2" in s,s
                status(1,1,1)
                for f,digest in unchanged.items():assert hashlib.sha256(f.read_bytes()).digest()==digest
                error=command(1,f"replicate\t{old}\t{payloads[0][0]}","election_control_error");assert "current" in error,error
                f1=anchor(1,"a-repaired");stop(1,True);launch(1,f1);status(1,1,1)
                s=command(3,f"catchup\t{nodes[1]['id']}\t1\t1","historical_catchup");assert "confirmed=1" in s,s
                floors={i:anchor(i,f"final{i}") for i in nodes}
                for i in list(processes):stop(i)
                for i in nodes:
                    assert "verified_committed_payload=true" in run(cli,"node-log-check",*common(i),floors[i],1,payloads[1][0])
                    run(cli,"node-log-check",*common(i),floors[i],1,payloads[0][0],ok=False)
                args=[*common(1),floors[1],replica,password,"none"]
                assert "native_replica_applied=1 applied_index=1" in run(cli,"node-raw-apply",*args,8)
                assert "verified_native_replica_value=true" in run(cli,"node-raw-check",*args,1,payloads[1][1])
                assert "native_replica_applied=0 applied_index=1" in run(cli,"node-raw-apply",*args,8)
                print("PASS independent strict-PQ three-node term change and majority-proven older uncommitted conflict repair; immutable old journal retained; exact restarted three-node committed bytes and native mode3 apply")
            finally:
                for i in list(processes):proc,_=processes.pop(i);terminate(proc)
    finally:os.umask(mask)
if __name__=="__main__":main()
