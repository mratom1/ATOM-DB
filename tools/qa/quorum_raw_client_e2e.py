"""Actual authenticated remote conditional writes, role checks and retry resolution across native failover."""
import argparse,hashlib,os,pathlib,queue,socket,struct,subprocess,tempfile,time
from pq_certificate_sdk_e2e import cert_pair,ROOT
from consensus_election_e2e import run
from replica_follow_e2e import start,terminate
from managed_dek_e2e import wait_line,send

def main():
    ap=argparse.ArgumentParser();ap.add_argument("--cli",type=pathlib.Path,default=ROOT/"target/release/atomdb-election");ap.add_argument("--server",type=pathlib.Path,default=ROOT/"target/release/atomdb-server");a=ap.parse_args()
    mask=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-auto-network-") as td:
            p=pathlib.Path(td);cli=a.cli;cluster="79"*32;owner=p/"owner.der";pub=p/"owner.pub";members=p/"members"
            run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",owner);run(cli,"key-public",owner,pub)
            ca,rk=cert_pair(p,"root","ML-DSA-65");sockets=[socket.socket() for _ in range(6)]
            for s in sockets:s.bind(("127.0.0.1",0))
            ports=[s.getsockname()[1] for s in sockets]
            for s in sockets:s.close()
            nodes={};pairs=[]
            for i in range(1,4):
                der=p/f"n{i}.der";kp=p/f"n{i}.pub";key=p/f"n{i}.key";state=p/f"state{i}";floors=p/f"floors{i}";state.mkdir(mode=0o700);floors.mkdir(mode=0o700)
                run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",der);run(cli,"key-public",der,kp);run("openssl","rand","-out",key,32)
                cert,tlskey=cert_pair(p,f"leaf{i}","ML-DSA-65",ca,rk);leaf=hashlib.blake2b(subprocess.check_output(["openssl","x509","-in",str(cert),"-outform","DER"])).hexdigest()
                node=f"{i:02x}"*16;addr=f"127.0.0.1:{ports[i-1]}";pairs.extend([node,kp])
                nodes[i]={"id":node,"der":der,"key":key,"state":state,"floors":floors,"cert":cert,"tlskey":tlskey,"leaf":leaf,"addr":addr,"client":f"127.0.0.1:{ports[i+2]}","native":p/f"native{i}.atomdb"}
            pin=run(cli,"membership-sign-raw",owner,cluster,1,members,*pairs).split("=")[1];cfg=[members,pub,cluster,1,pin];genesis="0:0:"+"00"*64
            password=p/"password";password.write_bytes(b"automatic election native fixture")
            identity=run(cli,"quorum-client-identity",pin).strip()
            users=p/"users";credentials={}
            args=[]
            for name,role in [("writer","writer"),("reader","readonly")]:
                der=p/f"{name}.der";kp=p/f"{name}.pub";pw=p/f"{name}.password"
                pw.write_bytes(("quorum fixture password "+name).encode())
                run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",der);run(cli,"key-public",der,kp)
                args.extend([name,role,pw,kp]);credentials[name]=(pw,der)
            run(a.server,"users-create-key",users,identity,*args)
            def call(i,cmd,*extra,name="writer",wrong_pin=False,wrong_id=False,success=True):
                node=nodes[i];pw,der=credentials[name]
                command=[cli,cmd,node["client"],"localhost",ca,"11"*64 if wrong_pin else node["leaf"],"aa"*16 if wrong_id else identity,name,pw,der,*extra]
                r=subprocess.run([str(x) for x in command],capture_output=True,text=True,timeout=35)
                if success:assert r.returncode==0,(cmd,r.stdout,r.stderr)
                else:assert r.returncode!=0,(cmd,r.stdout,r.stderr)
                return r.stdout.strip()

            def common(i):
                n=nodes[i];return [*cfg,n["id"],n["der"],n["key"],n["state"]]
            endpoints=p/"endpoints";rows=["ATOMDB-ELECTION-ENDPOINTS-V1\t"+pin]
            for n in nodes.values():rows.append("\t".join([n["id"],n["addr"],"localhost",str(ca),n["leaf"]]))
            endpoints.write_text("\n".join(rows)+"\n");epin=hashlib.blake2b(endpoints.read_bytes()).hexdigest()
            for i in nodes:
                run(cli,"node-init",*common(i),genesis,genesis,p/f"initial{i}")
                run(cli,"node-log-enable",*common(i),p/f"initial{i}",p/f"activated{i}")
                run(cli,"node-raw-create",*common(i),p/f"activated{i}",nodes[i]["native"],password,"none",4096)
            payloads=[]
            for i,value in [(1,b"automatic first"),(2,"new leader မြန်မာ".encode())]:
                batch=p/f"batch{i}";batch.write_bytes(b"ATDBRAW1"+struct.pack(">I",1)+b"\x01"+struct.pack(">QI",1,len(value))+value)
                v=p/f"value{i}";v.write_bytes(value);payloads.append((batch,v))
            processes={};launches={}
            def latest(i):return max(nodes[i]["floors"].glob("floor-*.pin"))
            def anchor(i,name):d=p/name;d.write_bytes(latest(i).read_bytes());return d
            def launch(i,floor):
                n=nodes[i];launches[i]=launches.get(i,0)+1;proc,q=start([cli,"node-serve-raw-auto-client",*common(i),floor,endpoints,epin,n["cert"],n["tlskey"],n["floors"],1500,4,n["native"],password,"none",n["client"],users,p/f"audit{i}-{launches[i]}"])
                processes[i]=(proc,q);wait_line(q,proc,"election_listener_ready=true");wait_line(q,proc,"quorum_client_ready=true")
            def stop(i,abrupt=False):
                proc,q=processes.pop(i)
                if abrupt:terminate(proc)
                else:send(proc,"stop");assert proc.wait(timeout=25)==0
            def command(i,txt,prefix,allow_error=False):
                proc,q=processes[i];send(proc,txt);until=time.monotonic()+30
                while time.monotonic()<until:
                    try:line=q.get(timeout=1)
                    except queue.Empty:
                        if proc.poll() is not None:raise RuntimeError(f"node {i} exited")
                        continue
                    if line.startswith(prefix):return line
                    if line.startswith("election_control_error"):
                        if allow_error:return line
                        raise AssertionError((i,txt,line))
                raise RuntimeError(f"node {i} response missing {prefix}")
            def wait_leader(min_term):
                until=time.monotonic()+55
                while time.monotonic()<until:
                    ready=[]
                    for i in list(processes):
                        s=command(i,"auto-status","auto_status")
                        d=dict(v.split("=",1) for v in s.split()[1:])
                        if d["ready"]=="true" and d["leader"]==nodes[i]["id"] and int(d["term"])>=min_term:
                            ready.append((i,int(d["term"])))
                    if len(ready)==1:return ready[0]
                    assert len(ready)<=1,("multiple ready leaders",ready)
                    time.sleep(.2)
                raise RuntimeError("automatic leader unavailable by deadline")
            def wait_applied(i,index):
                until=time.monotonic()+45
                while time.monotonic()<until:
                    s=command(i,"status","election_status")
                    if f"committed_index={index}" in s and f"native_last_verified_applied_index={index}" in s and "native_healthy=true" in s:return
                    time.sleep(.2)
                raise AssertionError((i,"native application not caught up",index,s))
            try:
                for i in nodes:launch(i,p/f"activated{i}")
                leader,term=wait_leader(1);follower=next(i for i in nodes if i!=leader)
                # Wrong independently supplied leaf is rejected before AUTH.
                call(follower,"quorum-status",wrong_pin=True,success=False)
                call(follower,"quorum-status",wrong_id=True,success=False)
                call(leader,"quorum-write",genesis,"01"*16,payloads[0][0],name="reader",success=False)
                status=call(leader,"quorum-status")
                assert "ready=true" in status and "committed="+genesis in status,status
                token="20"*16
                response=call(leader,"quorum-write",genesis,token,payloads[0][0])
                assert "quorum_write=committed_applied" in response,response
                position1=response.split("position=")[1]
                for i in nodes:wait_applied(i,1)
                response=call(leader,"quorum-write",genesis,token,payloads[0][0])
                assert response=="quorum_write=committed_applied position="+position1,response
                assert call(leader,"quorum-write",genesis,"21"*16,payloads[0][0])=="quorum_write=conflict"
                assert "quorum_local_read=true" in call(follower,"quorum-get",1,payloads[0][1],name="reader")
                assert call(follower,"quorum-resolve",genesis,token,payloads[0][0])=="quorum_write=committed_applied position="+position1
                floor=anchor(leader,"old-leader");stop(leader,True)
                new,term2=wait_leader(term+1);assert new!=leader
                response=call(new,"quorum-write",position1,"30"*16,payloads[1][0])
                assert "quorum_write=committed_applied" in response,response
                for i in processes:wait_applied(i,2)
                launch(leader,floor);wait_applied(leader,2)
                # Same exact operation resolves after a later overwrite and
                # failover. The old value must NOT be applied again.
                assert call(leader,"quorum-write",genesis,token,payloads[0][0])=="quorum_write=committed_applied position="+position1
                assert "quorum_local_read=true" in call(leader,"quorum-get",1,payloads[1][1],name="reader")
                for i in nodes:
                    assert "verified_online_native_value=true" in command(i,f"native-check\t1\t{payloads[1][1]}","verified_online_native_value")
                    wait_applied(i,2)
                print("PASS strict-PQ AUTH3 quorum client across three native processes; wrong leaf, readonly write denial, exact durable CAS write, same-token retry and conflict, local committed read, follower resolve, leader kill/new leader write, restarted old leader exact retry without replaying overwritten value")
                for i in list(processes):stop(i)
            finally:
                for i in list(processes):proc,_=processes.pop(i);terminate(proc)
    finally:os.umask(mask)
if __name__=="__main__":main()
