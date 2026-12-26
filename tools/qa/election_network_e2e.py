"""Actual strict-PQ separate election listener processes; no writable promotion."""
import argparse, hashlib, os, pathlib, socket, struct, subprocess, tempfile
from pq_certificate_sdk_e2e import cert_pair, ROOT
from consensus_election_e2e import run
from replica_follow_e2e import start, terminate
from managed_dek_e2e import wait_line, send

def digest(path):return hashlib.blake2b(path.read_bytes()).hexdigest()

def main():
    ap=argparse.ArgumentParser()
    ap.add_argument("--cli",type=pathlib.Path,default=ROOT/"target/release/atomdb-election")
    ap.add_argument("--enable-log",action="store_true")
    a=ap.parse_args();old_umask=os.umask(0o077)
    try:
        with tempfile.TemporaryDirectory(prefix="atomdb-election-network-") as td:
            p=pathlib.Path(td);cli=a.cli;cluster="45"*32;owner=p/"owner.der";pub=p/"owner.pub";membership=p/"membership"
            run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",owner);run(cli,"key-public",owner,pub)
            ca,rk=cert_pair(p,"root","ML-DSA-65")
            sockets=[socket.socket() for _ in range(3)]
            for s in sockets:s.bind(("127.0.0.1",0))
            ports=[s.getsockname()[1] for s in sockets]
            for s in sockets:s.close()
            nodes={};pairs=[]
            for i in range(1,4):
                der=p/f"n{i}.der";keypub=p/f"n{i}.pub";key=p/f"n{i}.key";state=p/f"state{i}";floors=p/f"floors{i}"
                state.mkdir(mode=0o700);floors.mkdir(mode=0o700)
                run("openssl","genpkey","-algorithm","ML-DSA-65","-outform","DER","-out",der)
                run(cli,"key-public",der,keypub);run("openssl","rand","-out",key,32)
                cert,tlskey=cert_pair(p,f"leaf{i}","ML-DSA-65",ca,rk)
                leaf=hashlib.blake2b(subprocess.check_output(["openssl","x509","-in",str(cert),"-outform","DER"])).hexdigest()
                node=f"{i:02x}"*16;addr=f"127.0.0.1:{ports[i-1]}"
                pairs.extend([node,keypub]);nodes[i]={"id":node,"der":der,"key":key,"state":state,"floors":floors,"cert":cert,"tlskey":tlskey,"leaf":leaf,"addr":addr}
            mpin=run(cli,"membership-sign",owner,cluster,1,membership,*pairs).split("=")[1]
            cfg=[membership,pub,cluster,1,mpin];genesis="0:0:"+"00"*64
            def common(i):
                n=nodes[i];return [*cfg,n["id"],n["der"],n["key"],n["state"]]
            def path(name):return p/name
            def mapfile(label,override=None):
                rows=["ATOMDB-ELECTION-ENDPOINTS-V1\t"+mpin]
                for i,n in nodes.items():
                    addr,leaf=n["addr"],n["leaf"]
                    if override and i in override:addr,leaf=override[i]
                    rows.append("\t".join([n["id"],addr,"localhost",str(ca),leaf]))
                out=path(label);out.write_text("\n".join(rows)+"\n");return out,digest(out)
            endpoint,epin=mapfile("endpoints")
            shift=int(a.enable_log)
            for i in nodes:
                run(cli,"node-init",*common(i),genesis,genesis,path(f"initial{i}"))
                if a.enable_log:
                    assert "replicated_log_enabled=true" in run(cli,"node-log-enable",*common(i),path(f"initial{i}"),path(f"activated{i}"))
            def initial(i):return path(f"{'activated' if a.enable_log else 'initial'}{i}")
            def latest(i):
                return max(nodes[i]["floors"].glob("floor-*.pin"))
            def cpseq(i):return int(latest(i).name[6:26])
            processes={}
            def launch(i,floor):
                n=nodes[i]
                proc,q=start([cli,"node-serve",*common(i),floor,endpoint,epin,n["cert"],n["tlskey"],n["floors"],1500,4])
                processes[i]=(proc,q)
                try:assert n["addr"] in wait_line(q,proc,"election_listener_ready=true")
                except BaseException:
                    terminate(proc);print(proc.stderr.read());raise
            def stop(i,abrupt=False):
                proc,q=processes.pop(i)
                if abrupt:terminate(proc)
                else:
                    send(proc,"stop");assert proc.wait(timeout=15)==0
            def control(i,cmd,prefix):
                proc,q=processes[i];send(proc,cmd);return wait_line(q,proc,prefix,timeout=40)
            def campaign(i,op,label,expected):
                out=path(label);line=control(i,f"{op}\t{out}","election_campaign")
                assert f"certified={str(expected).lower()}" in line,line
                assert out.exists()==expected
                return out,line
            def local_start(i,label,old):
                rq,vt,fl=[path(label+x) for x in (".req",".vote",".floor")]
                out=run(cli,"node-start",*common(i),old,rq,vt,fl)
                return rq,vt,fl,out
            def request(i,artifact,label,map_path=endpoint,map_pin=epin,ok=True):
                return run(cli,"network-request",*cfg,map_path,map_pin,nodes[i]["id"],artifact,path(label),1500,ok=ok)
            def raw(i,frame):
                args=["openssl","s_client","-quiet","-connect",nodes[i]["addr"],"-servername","localhost","-verify_return_error","-verify_hostname","localhost","-CAfile",str(ca),"-alpn","atomdb-election-v1","-tls1_3","-groups","X25519MLKEM768","-ciphersuites","TLS_AES_256_GCM_SHA384"]
                r=subprocess.run(args,input=frame,capture_output=True,timeout=12)
                return r.stdout
            try:
                launch(1,initial(1))
                # Two peers offline: minority cannot create certificate.
                _,line=campaign(1,"campaign","minority.cert",False);assert "term=1 votes=1" in line and "unavailable=2" in line,line
                launch(2,initial(2))
                cert1,line=campaign(1,"resume","first.cert",True);assert "term=1 votes=2" in line,line
                assert "term=1" in run(cli,"verify-certificate",*cfg,cert1)
                assert cpseq(1)==2+shift and cpseq(2)==2+shift
                # Generate a newer valid request on stopped node 3. Wrong
                # independent TLS leaf pin must reject BEFORE transmitting.
                r3,_,f3,_=local_start(3,"node3a",initial(3))
                req,_,f3b,out=local_start(3,"node3b",f3);assert "term=2" in out
                old=cpseq(2);wrong,wpi=mapfile("wrongpin",{2:(nodes[2]["addr"],"f0"*64)})
                request(2,req,"wrong.vote",wrong,wpi,ok=False)
                assert cpseq(2)==old,"wrong leaf pin leaked valid higher term"
                assert "network_vote=granted" in request(2,req,"third-to-second.vote")
                assert cpseq(2)==3+shift
                # Abrupt restart of the actual listener with its independently
                # retained exact floor; another candidate in term 2 cannot win.
                floor2=path("external2");floor2.write_bytes(latest(2).read_bytes())
                stop(2,abrupt=True);launch(2,floor2)
                _,line=campaign(1,"campaign","competing.cert",False);assert "term=2 votes=1" in line and "denied=1" in line,line
                launch(3,f3b)
                cert2,line=campaign(3,"resume","second.cert",True);assert "term=2 votes=2" in line,line
                assert "candidate="+nodes[3]["id"] in run(cli,"verify-certificate",*cfg,cert2)
                # Even a TLS-verified but misbound peer must not count a
                # correctly signed vote from another node identity.
                swapped,sp=mapfile("swapped",{2:(nodes[3]["addr"],nodes[3]["leaf"]),3:(nodes[2]["addr"],nodes[2]["leaf"])})
                request(2,req,"swapped.vote",swapped,sp,ok=False)
                # Send a malformed but framed signed artifact over actual
                # strict PQ TLS, bypassing the local CLI's preverify.
                old2=cpseq(2);bad=bytearray(req.read_bytes());bad[79]^=1
                response=raw(2,struct.pack(">I",len(bad))+bad)
                assert response==b"\x00\x00\x00\x01\x07",response
                assert cpseq(2)==old2
                # Higher-term vote committed to native node but failed floor
                # output must not release a signed grant. Recover after restart
                # from independently retained floor; exact retry is safe.
                stop(1);f1=path("external1");f1.write_bytes(latest(1).read_bytes())
                req3,_,f1b,out=local_start(1,"node1new",f1);assert "term=3" in out
                retained=path("retained2");retained.write_bytes(latest(2).read_bytes())
                latest(2).rename(path("removed-floor2"))
                request(2,req3,"unpublished.vote",ok=False);assert not path("unpublished.vote").exists()
                stop(2,abrupt=True);launch(2,retained)
                assert "network_vote=granted" in request(2,req3,"recovered.vote")
                assert cpseq(2)==4+shift
                launch(1,f1b)
                cert3,line=campaign(1,"resume","third.cert",True);assert "term=3 votes=2" in line,line
                assert "term=3" in run(cli,"verify-certificate",*cfg,cert3)
                assert "historical_election_certificate=true term=1" in run(cli,"verify-certificate",*cfg,cert1)
                print("PASS "+("V2 log-activated " if a.enable_log else "V1 " )+"strict-PQ election ALPN 3 separate listeners, no-quorum partition, majority resume, wrong leaf before request, misbound signer rejected, tampered signed frame rejected, same-term competing campaign after abrupt restart, failed floor withheld vote, exact recovered higher-term vote and historical certificates")
            finally:
                for i in list(processes):
                    proc,_=processes.pop(i);terminate(proc)
    finally:os.umask(old_umask)
if __name__=="__main__":main()
