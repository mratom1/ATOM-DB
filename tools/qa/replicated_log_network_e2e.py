"""Independent strict-PQ V2 node processes: exact durable log quorum, not native DB apply."""
import argparse, hashlib, os, pathlib, socket, struct, subprocess, tempfile
from pq_certificate_sdk_e2e import cert_pair, ROOT
from consensus_election_e2e import run
from replica_follow_e2e import start, terminate
from managed_dek_e2e import wait_line, send

def main():
    ap=argparse.ArgumentParser();ap.add_argument("--cli",type=pathlib.Path,default=ROOT/"target/release/atomdb-election");ap.add_argument("--native-apply",action="store_true");ap.add_argument("--legacy-cli",type=pathlib.Path);ap.add_argument("--catchup",action="store_true");ap.add_argument("--online-native",action="store_true");ap.add_argument("--heartbeat",action="store_true");a=ap.parse_args()
    if a.online_native:a.native_apply=True
    mask=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-replicated-network-") as td:
            p=pathlib.Path(td);cli=a.cli;cluster="67"*32;owner=p/"owner.der";pub=p/"owner.pub";members=p/"members"
            run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",owner);run(cli,"key-public",owner,pub)
            ca,rk=cert_pair(p,"root","ML-DSA-65")
            sockets=[socket.socket() for _ in range(3)]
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
            pin=run(cli,"membership-sign-raw" if a.native_apply else "membership-sign",owner,cluster,1,members,*pairs).split("=")[1];cfg=[members,pub,cluster,1,pin];genesis="0:0:"+"00"*64
            def common(i):
                n=nodes[i];return [*cfg,n["id"],n["der"],n["key"],n["state"]]
            def path(n):return p/n
            def mapfile(name,wrong=False):
                rows=["ATOMDB-ELECTION-ENDPOINTS-V1\t"+pin]
                for i,n in nodes.items():rows.append("\t".join([n["id"],n["addr"],"localhost",str(ca),"ab"*64 if wrong and i==2 else n["leaf"]]))
                file=path(name);file.write_text("\n".join(rows)+"\n");return file,hashlib.blake2b(file.read_bytes()).hexdigest()
            endpoints,epin=mapfile("endpoints");wrong,wpi=mapfile("wrong",True)
            for i in nodes:
                run(cli,"node-init",*common(i),genesis,genesis,path(f"initial{i}"))
                run(cli,"node-log-enable",*common(i),path(f"initial{i}"),path(f"activated{i}"))
            payloads=[];values=[]
            for i in range(1,5):
                value=(f"PRIVATE_REPLICATED_{i}_မြန်မာ\n".encode())*4000
                v=path(f"value{i}");v.write_bytes(value);values.append(v)
                f=path(f"payload{i}")
                if a.native_apply:
                    ops=(b"\x01"+struct.pack(">QI",i,len(value))+value)
                    if i>1:ops=b"\x02"+struct.pack(">Q",i-1)+ops
                    f.write_bytes(b"ATDBRAW1"+struct.pack(">I",1 if i==1 else 2)+ops)
                else:f.write_bytes(value)
                payloads.append(f)
            password=path("password");password.write_bytes(b"native replica E2E fixture credential")
            native_paths={i:path(f"replica{i}.atomdb") for i in nodes}
            if a.online_native:
                for i in nodes:run(cli,"node-raw-create",*common(i),path(f"activated{i}"),native_paths[i],password,"none",4096)
            processes={}
            def latest(i):return max(nodes[i]["floors"].glob("floor-*.pin"))
            def anchor(i,label):
                dest=path(label);dest.write_bytes(latest(i).read_bytes());return dest
            def launch(i,floor,map_path=endpoints,map_pin=epin):
                n=nodes[i];args=[cli,"node-serve-raw" if a.online_native else "node-serve",*common(i),floor,map_path,map_pin,n["cert"],n["tlskey"],n["floors"],1500,4]
                if a.online_native:args.extend([native_paths[i],password,"none"])
                proc,q=start(args);processes[i]=(proc,q)
                try:wait_line(q,proc,"election_listener_ready=true")
                except BaseException:
                    terminate(proc);print(proc.stderr.read());raise
            def stop(i,abrupt=False):
                proc,q=processes.pop(i)
                if abrupt:terminate(proc)
                else:send(proc,"stop");assert proc.wait(timeout=20)==0
            def command(i,text,prefix):
                proc,q=processes[i];send(proc,text);return wait_line(q,proc,prefix,timeout=45)
            def status(i,last,committed):
                s=command(i,"status","election_status")
                assert f"last_index={last}" in s and f"committed_index={committed}" in s,s
                if a.online_native:
                    assert "native_healthy=true" in s and f"native_last_verified_applied_index={committed}" in s,s
                    if committed:
                        checked=command(i,f"native-check\t{committed}\t{values[committed-1]}","verified_online_native_value")
                        assert f"applied_index={committed}" in checked
                    else:assert "applied_index=0" in command(i,"native-check\t1\tabsent","verified_online_native_value")
            def campaign(name):
                cert=path(name);s=command(1,f"campaign\t{cert}","election_campaign");assert "certified=true" in s,s;return cert
            def replicate(cert,payload,committed,expected_remote=0):
                s=command(1,f"replicate\t{cert}\t{payload}","replication_result");assert f"local_committed={str(committed).lower()}" in s,s
                assert f"remote_committed={expected_remote}" in s,s
            def resume(index,remote=1):
                s=command(1,f"replicate-resume\t{index}","replication_result");assert f"index={index}" in s and "local_committed=true" in s and f"remote_committed={remote}" in s,s
            def check(i,floor,index,expected,ok=True):
                o=run(cli,"node-log-check",*common(i),floor,index,expected,ok=ok)
                if ok:assert "verified_committed_payload=true" in o
            try:
                launch(1,path("activated1"));launch(2,path("activated2"))
                cert=campaign("term1.cert")
                if a.heartbeat:
                    r=command(1,f"heartbeat\t{cert}\t1","heartbeat_result");assert "majority=true" in r and "acknowledged=2" in r,r
                    r=command(2,"heartbeat-status","heartbeat_status");assert "term=1" in r and "sequence=1" in r,r
                    r=command(1,f"heartbeat\t{cert}\t1","heartbeat_result");assert "majority=false" in r,r
                    r=command(1,f"heartbeat\t{cert}\t2","heartbeat_result");assert "majority=true" in r,r
                    status(2,0,0)
                f2=anchor(2,"anchor2-1");stop(2,True)
                replicate(cert,payloads[0],False);status(1,1,0)
                launch(2,f2);resume(1);status(1,1,1);status(2,1,1)
                f1=anchor(1,"anchor1-1");f2=anchor(2,"anchor2-2");stop(1);stop(2)
                check(1,f1,1,payloads[0]);check(2,f2,1,payloads[0])
                launch(1,f1);launch(2,f2)
                # Native append persists, but failed floor output must withhold
                # a signed ACK and hence leave leader uncommitted.
                f2=anchor(2,"anchor2-3");latest(2).rename(path("removed-floor"));replicate(cert,payloads[1],False);status(1,2,1)
                stop(2,True);launch(2,f2);resume(2);status(1,2,2);status(2,2,2)
                # Wrong leaf config on the candidate must not leak the next
                # entry/frame to a valid but differently pinned peer.
                f1=anchor(1,"anchor1-2");stop(1);launch(1,f1,wrong,wpi)
                replicate(cert,payloads[2],False);status(1,3,2);status(2,2,2)
                f1=anchor(1,"anchor1-3");stop(1);launch(1,f1);resume(3);status(1,3,3);status(2,3,3)
                newer=campaign("term2.cert")
                if a.heartbeat:
                    error=command(1,f"heartbeat\t{cert}\t3","election_control_error");assert "current" in error,error
                    r=command(1,f"heartbeat\t{newer}\t1","heartbeat_result");assert "majority=true" in r,r
                    r=command(2,"heartbeat-status","heartbeat_status");assert "term=2" in r and "sequence=1" in r,r
                error=command(1,f"replicate\t{cert}\t{payloads[3]}","election_control_error");assert "current" in error,error;status(1,3,3)
                launch(3,path("activated3"))
                replicate(newer,payloads[3],True,expected_remote=1);status(1,4,4);status(2,4,4);status(3,0,0)
                # Malformed append envelope over real replication TLS cannot
                # mutate native term/log. This bypasses the local CLI parser.
                cmd=["openssl","s_client","-quiet","-connect",nodes[2]["addr"],"-servername","localhost","-verify_return_error","-verify_hostname","localhost","-CAfile",str(ca),"-alpn","atomdb-replicated-log-v1","-tls1_3","-groups","X25519MLKEM768","-ciphersuites","TLS_AES_256_GCM_SHA384"]
                data=b"\x01"+struct.pack(">I",0xFFFFFFFF)+b"x"
                subprocess.run(cmd,input=struct.pack(">I",len(data))+data,capture_output=True,timeout=12)
                status(2,4,4)
                if a.catchup:
                    node3=nodes[3]["id"]
                    response=command(1,f"catchup\t{node3}\t2\t3","historical_catchup");assert "confirmed=0" in response,response
                    status(3,0,0)
                    response=command(1,f"catchup\t{node3}\t1\t4","historical_catchup");assert "confirmed=4 next_index=5" in response,response
                    status(3,4,4)
                    response=command(2,f"catchup\t{node3}\t1\t4","historical_catchup");assert "confirmed=4" in response,response
                    status(3,4,4)
                floors={i:anchor(i,f"final{i}") for i in nodes}
                for i in list(processes):stop(i)
                for i in ((1,2,3) if a.catchup else (1,2)):
                    for j,payload in enumerate(payloads,1):check(i,floors[i],j,payload)
                    for file in nodes[i]["state"].glob("*.vote"):
                        raw=file.read_bytes()
                        for j in range(1,5):assert f"PRIVATE_REPLICATED_{j}_".encode() not in raw
                if not a.catchup:check(3,floors[3],1,payloads[0],ok=False)
                else:print("PASS historical network exact committed prefix catch-up, missing predecessor refusal, retransmission from independent peer, exact three-node bytes after reopen")
                if a.native_apply:
                    if a.online_native:
                        # A fresh correctly enrolled native replica is behind
                        # the existing committed log; server must replay before
                        # readiness, not ask the operator to apply manually.
                        native_paths[1]=path("rebuilt-online.atomdb")
                        run(cli,"node-raw-create",*common(1),floors[1],native_paths[1],password,"none",4096)
                        launch(1,floors[1]);status(1,4,4);floors[1]=anchor(1,"online-rebuild-floor");stop(1)
                    for i in (1,2,3):
                        native=native_paths[i];args=[*common(i),floors[i],native,password,"none"]
                        if not a.online_native:assert "native_replica_created=true" in run(cli,"node-raw-create",*args,4096)
                        expected=4 if i in (1,2) or a.catchup else 0
                        assert f"native_replica_applied={0 if a.online_native else expected} applied_index={expected}" in run(cli,"node-raw-apply",*args,8)
                        assert f"native_replica_applied=0 applied_index={expected}" in run(cli,"node-raw-apply",*args,8)
                        for key in range(1,5):
                            assert "verified_native_replica_value=true" in run(cli,"node-raw-check",*args,key,values[3] if (i in (1,2) or a.catchup) and key==4 else "absent")
                        assert b"PRIVATE_REPLICATED_" not in native.read_bytes()
                        before=hashlib.sha256(native.read_bytes()).digest()
                        for binary in [cli.with_name("atomdb")]+([a.legacy_cli] if a.legacy_cli else []):
                            run(binary,"--encrypted",password,"put",native,4,"unauthorized",ok=False)
                            run(binary,"--encrypted",password,"sql",native,"CREATE TABLE bypass (id UNSIGNED)",ok=False)
                            assert hashlib.sha256(native.read_bytes()).digest()==before
                    print("PASS separate native encrypted mode-3 file on each node; exact committed replicas; restart no duplicate application")
                    if a.online_native:print("PASS actual online native apply on each committed node; native reads while listener running; startup replays fresh native file before readiness")
                if a.heartbeat:print("PASS signed current-term strict-PQ heartbeat contact, exact node receipt, replay and stale-term refusal; no commit or lease from heartbeat")
                print("PASS strict-PQ network append/ACK/commit receipt 3 V2 processes; minority accepted not committed; exact resume; failed floor withheld ACK, recovered exact log; wrong leaf before payload; stale certificate and malformed frame rejected; missing prefix refused; independent committed byte checks and no plaintext journal")
            finally:
                for i in list(processes):
                    proc,_=processes.pop(i);terminate(proc)
    finally:os.umask(mask)
if __name__=="__main__":main()
