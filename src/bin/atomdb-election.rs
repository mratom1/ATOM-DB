//! Local and strict-PQ network election control, with dedicated quorum-only native apply.
#[cfg(unix)]
mod platform{
    use atomdb::{Error,Result,pq_identity::{OwnerSigningKey,PUBLIC_KEY_BYTES},consensus_election::{self as e,Member,Membership,VerifiedMembership,LogPosition,ElectionNode,Checkpoint}};
    use std::{fs::{self,File},io::{Read,Write},path::{Path,PathBuf},os::unix::fs::{MetadataExt,PermissionsExt}};
    use zeroize::Zeroizing;
    fn arg(a:&[String],i:usize)->Result<&str>{a.get(i).map(String::as_str).ok_or(Error::Invalid("missing election argument"))}
    fn invalid(s:&'static str)->Error{Error::Invalid(s)}
    fn hex<const N:usize>(s:&str)->Result<[u8;N]>{
        if s.len()!=N*2||!s.bytes().all(|b|b.is_ascii_hexdigit()){return Err(invalid("invalid exact hexadecimal field"));}
        let mut out=[0;N];for(i,o)in out.iter_mut().enumerate(){*o=u8::from_str_radix(&s[i*2..i*2+2],16).map_err(|_|invalid("invalid hexadecimal field"))?;}Ok(out)
    }
    fn text_hex(b:&[u8])->String{b.iter().map(|x|format!("{x:02x}")).collect()}
    fn number(s:&str)->Result<u64>{s.parse().map_err(|_|invalid("invalid election number"))}
    fn read(path:&str,max:usize,private:bool)->Result<Vec<u8>>{
        let m=fs::symlink_metadata(path)?;
        if !m.is_file()||m.len()>max as u64||private&&(m.permissions().mode()&0o077!=0||m.nlink()!=1){return Err(invalid("invalid bounded election input file"));}
        let f=File::open(path)?;let n=f.metadata()?;
        if !n.is_file()||n.len()>max as u64||(m.dev(),m.ino())!=(n.dev(),n.ino())||private&&(n.permissions().mode()&0o077!=0||n.nlink()!=1){return Err(invalid("election input file changed"));}
        let mut b=Vec::new();f.take(max as u64+1).read_to_end(&mut b)?;
        if b.len()>max{return Err(invalid("election input size bound"));}Ok(b)
    }
    fn signer(path:&str)->Result<OwnerSigningKey>{OwnerSigningKey::from_pkcs8(&Zeroizing::new(read(path,16384,true)?))}
    fn key(path:&str)->Result<Zeroizing<[u8;32]>>{
        let b=Zeroizing::new(read(path,32,true)?);Ok(Zeroizing::new(b.as_slice().try_into().map_err(|_|invalid("election state key length"))?))
    }
    fn public(path:&str)->Result<[u8;PUBLIC_KEY_BYTES]>{read(path,PUBLIC_KEY_BYTES,false)?.try_into().map_err(|_|invalid("election public key length"))}
    fn parent(p:&Path)->&Path{p.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new("."))}
    fn fresh(path:&str)->Result<PathBuf>{
        let p=Path::new(path);
        match fs::symlink_metadata(p){Ok(_)=>return Err(Error::Exists),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>(),Err(e)=>return Err(e.into())}
        Ok(fs::canonicalize(parent(p))?.join(p.file_name().ok_or(invalid("election output filename"))?))
    }
    fn outputs(dir:&str,paths:&[&str])->Result<Vec<PathBuf>>{
        let dir=fs::canonicalize(dir)?;let mut result=Vec::new();
        for p in paths{let x=fresh(p)?;if x.starts_with(&dir)||result.contains(&x){return Err(invalid("election outputs must be distinct and outside state directory"));}result.push(x);}
        Ok(result)
    }
    fn write_out(p:&Path,b:&[u8])->Result<()>{
        let mut tmp=tempfile::NamedTempFile::new_in(parent(p))?;
        tmp.write_all(b)?;tmp.as_file().sync_all()?;tmp.persist_noclobber(p).map_err(|e|Error::Io(e.error))?;File::open(parent(p))?.sync_all()?;Ok(())
    }
    fn membership(a:&[String])->Result<VerifiedMembership>{
        VerifiedMembership::verify(&read(arg(a,2)?,e::MAX_MEMBERSHIP_BYTES,false)?,&public(arg(a,3)?)?,hex(arg(a,4)?)?,number(arg(a,5)?)?,hex(arg(a,6)?)?)
    }
    fn floor(path:&str)->Result<Checkpoint>{Checkpoint::from_bytes(&read(path,e::CHECKPOINT_BYTES,false)?)}
    fn log(s:&str)->Result<LogPosition>{
        let p:Vec<_>=s.split(':').collect();
        if p.len()!=3{return Err(invalid("expected log term:index:128-hex-digest"));}
        LogPosition{term:number(p[0])?,index:number(p[1])?,digest:hex(p[2])?}.validate()
    }
    fn node(a:&[String])->Result<ElectionNode>{
        ElectionNode::open(arg(a,10)?,&*key(arg(a,9)?)?,membership(a)?,hex(arg(a,7)?)?,signer(arg(a,8)?)?,floor(arg(a,11)?)?)
    }
    fn report(n:&ElectionNode)->Result<()>{
        let s=n.state()?;println!("term={} sequence={} voted_for={} last_term={} last_index={} committed_term={} committed_index={} replicated_log_enabled={}",
            s.term,s.checkpoint.sequence,s.voted_for.map(|id|text_hex(&id)).unwrap_or_else(||"none".into()),s.last.term,s.last.index,s.committed.term,s.committed.index,n.replicated_log_enabled()?);Ok(())
    }
    #[cfg(feature="server-pq")]
    fn client(a:&[String])->Result<()>{
        use atomdb::server::{QuorumRawClient,ConditionalWrite};
        let expected=match arg(a,1)?{"quorum-status"=>10,"quorum-get"=>12,"quorum-write"|"quorum-resolve"=>13,_=>return Err(invalid("unknown quorum client command"))};
        if a.len()!=expected{return Err(invalid("quorum client ADDR HOST CA LEAF_PIN CLUSTER_ID USER PASSWORD_FILE PRIVATE_DER [KEY EXPECTED_FILE_OR_ABSENT | PREDECESSOR NONCE BATCH_FILE]"));}
        let mut c=QuorumRawClient::connect(arg(a,2)?.parse().map_err(|_|invalid("invalid quorum client address"))?,arg(a,3)?,arg(a,4)?,hex(arg(a,5)?)?,hex(arg(a,6)?)?,arg(a,7)?,
            &Zeroizing::new(read(arg(a,8)?,1024,true)?),&signer(arg(a,9)?)?,std::time::Duration::from_secs(30))?;
        let fmt=|p:LogPosition|format!("{}:{}:{}",p.term,p.index,text_hex(&p.digest));
        match a[1].as_str(){
            "quorum-status"=>{let s=c.status()?;println!("quorum_status term={} node={} leader={} ready={} native_healthy={} committed={} native_applied={}",s.term,text_hex(&s.node),s.known_leader.map(|x|text_hex(&x)).unwrap_or_else(||"none".into()),s.ready,s.native_healthy,fmt(s.committed),s.native_applied_index);}
            "quorum-get"=>{let r=c.get_local(number(arg(a,10)?)?)?;
                let matches=if arg(a,11)?=="absent"{r.value.is_none()}else{r.value.as_ref().map(|v|v.as_slice())==Some(Zeroizing::new(read(arg(a,11)?,e::MAX_LOG_PAYLOAD,false)?).as_slice())};
                if !matches{return Err(invalid("quorum local value differs from expectation"));}
                println!("quorum_local_read=true committed={}",fmt(r.position));
            }
            "quorum-write"|"quorum-resolve"=>{
                let pos=log(arg(a,10)?)?;let nonce=hex(arg(a,11)?)?;let body=Zeroizing::new(read(arg(a,12)?,e::MAX_LOG_PAYLOAD,false)?);
                let r=if a[1]=="quorum-write"{c.write(pos,nonce,&body)?}else{c.resolve(pos,nonce,&body)?};
                match r{
                    ConditionalWrite::CommittedApplied(p)=>println!("quorum_write=committed_applied position={}",fmt(p)),
                    ConditionalWrite::CommittedPendingApply(p)=>println!("quorum_write=committed_pending_apply position={}",fmt(p)),
                    ConditionalWrite::Conflict=>println!("quorum_write=conflict"),
                    ConditionalWrite::Pending=>println!("quorum_write=pending"),
                    ConditionalWrite::NotReady=>println!("quorum_write=not_ready"),
                }
            }
            _=>unreachable!()
        }
        c.quit()?;Ok(())
    }
    #[cfg(feature="server-pq")]
    fn peers(a:&[String],map_index:usize,pin_index:usize)->Result<atomdb::server::ElectionPeerMap>{
        atomdb::server::ElectionPeerMap::verify(membership(a)?,&read(arg(a,map_index)?,32768,false)?,hex(arg(a,pin_index)?)?)
    }
    #[cfg(feature="server-pq")]
    fn serve(a:&[String])->Result<()>{
        use std::{io::{BufRead,self},sync::{Arc,atomic::{AtomicBool,Ordering}},thread,time::Duration};
        let client=a[1]=="node-serve-raw-auto-client";let raw=client||matches!(a[1].as_str(),"node-serve-raw"|"node-serve-raw-auto");let automatic=client||matches!(a[1].as_str(),"node-serve-auto"|"node-serve-raw-auto");let expected=if client{25}else if raw{22}else{19};
        if a.len()!=expected&&a.len()!=expected+1{return Err(invalid("node-serve COMMON OLD_FLOOR ENDPOINTS ENDPOINTS_PIN TLS_CERT TLS_KEY FLOOR_DIR TIMEOUT_MS MAX_CONNECTIONS; node-serve-raw additionally DB PASSWORD_FILE KEY_FILE_OR_NONE; optional --allow-remote"));}
        let allow=a.get(expected).is_some_and(|v|v=="--allow-remote");
        if a.len()==expected+1&&!allow{return Err(invalid("unknown election listener option"));}
        let state_dir=fs::canonicalize(arg(a,10)?)?;let floor_dir=fs::canonicalize(arg(a,16)?)?;
        let mut network=atomdb::server::ElectionNetwork::bind(node(a)?,peers(a,12,13)?,arg(a,14)?,arg(a,15)?,&floor_dir,Duration::from_millis(number(arg(a,17)?)?),number(arg(a,18)?)?.try_into().map_err(|_|invalid("connection bound"))?,allow)?;
        if raw{
            let password=Zeroizing::new(read(arg(a,20)?,1024,true)?);
            let extra=if arg(a,21)?=="none"{None}else{Some(key(arg(a,21)?)?)};
            network.attach_native_raw(arg(a,19)?,&password,extra.as_deref())?;
        }
        let control=network.control();let addr=network.local_addr()?;
        let stop=Arc::new(AtomicBool::new(false));let flag=stop.clone();
        let auto=if automatic{Some(Arc::new(atomdb::server::AutoElection::new(control.clone(),atomdb::server::AutoConfig::default())?))}else{None};
        let client_listener=if client{
            let options=atomdb::server::Options{allow_remote:allow,require_owner_keys:true,max_value_bytes:e::MAX_LOG_PAYLOAD+128,io_timeout:Duration::from_secs(30),..Default::default()};
            Some(atomdb::server::Server::bind_quorum_raw(arg(a,22)?.parse().map_err(|_|invalid("invalid quorum client listen address"))?,
                auto.as_ref().unwrap().clone(),atomdb::server::Users::load(arg(a,23)?)?,arg(a,14)?,arg(a,15)?,arg(a,24)?,options)?)
        }else{None};
        let client_addr=client_listener.as_ref().map(|server|server.local_addr()).transpose()?;
        let client_worker=client_listener.map(|server|{let flag=stop.clone();thread::spawn(move||server.serve(flag))});
        let auto_worker=auto.as_ref().map(|auto|{let auto=auto.clone();let flag=stop.clone();thread::spawn(move||auto.run(flag))});
        let worker=thread::spawn(move||network.serve(flag));
        println!("election_listener_ready=true addr={addr}");if let Some(addr)=client_addr{println!("quorum_client_ready=true addr={addr}");}io::stdout().flush()?;
        let result=(||->Result<()>{
            let mut stdin=io::stdin().lock();let mut line=Vec::new();
            loop{
                line.clear();let n=stdin.by_ref().take(8193).read_until(b'\n',&mut line)?;
                if n==0{break;}
                if n>8192||line.last()!=Some(&b'\n'){return Err(invalid("bounded election control line"));}
                line.pop();if line.last()==Some(&b'\r'){line.pop();}
                let cmd=std::str::from_utf8(&line).map_err(|_|invalid("election control UTF8"))?;
                if worker.is_finished()||auto_worker.as_ref().is_some_and(|w|w.is_finished())||client_worker.as_ref().is_some_and(|w|w.is_finished()){return Err(invalid("election network/automatic worker stopped"));}
                if cmd=="stop"{break;}
                if cmd=="status"{
                    let (state,native)=control.state_with_native()?;
                    if native.enabled{
                        println!("election_status term={} sequence={} voted_for={} last_index={} committed_index={} native_healthy={} native_last_verified_applied_index={}",state.term,state.checkpoint.sequence,state.voted_for.map(|id|text_hex(&id)).unwrap_or_else(||"none".into()),state.last.index,state.committed.index,native.healthy,native.last_verified_applied_index);
                    }else{
                        println!("election_status term={} sequence={} voted_for={} last_index={} committed_index={}",state.term,state.checkpoint.sequence,state.voted_for.map(|id|text_hex(&id)).unwrap_or_else(||"none".into()),state.last.index,state.committed.index);
                    }
                }else if cmd.starts_with("native-check\t"){
                    let attempt=(||->Result<()>{
                        let fields:Vec<_>=cmd.split('\t').collect();
                        let ["native-check",key,expected]=fields.as_slice()else{return Err(invalid("native-check requires key and EXPECTED_FILE_OR_ABSENT"));};
                        let (actual,applied_index)=control.native_value(number(key)?)?;
                        let matches=if *expected=="absent"{actual.is_none()}else{
                            let expected=Zeroizing::new(read(expected,e::MAX_LOG_PAYLOAD,false)?);
                            actual.as_ref().map(|b|b.as_slice())==Some(expected.as_slice())
                        };
                        if !matches{return Err(invalid("online native value differs from explicit expectation"));}
                        println!("verified_online_native_value=true applied_index={applied_index}");Ok(())
                    })();
                    if let Err(error)=attempt{println!("election_control_error {error}");}
                }else if let Some((op,path))=cmd.split_once('\t').filter(|(op,_)|*op=="campaign"||*op=="resume"){
                    let attempt=(||->Result<()>{
                        let out=fresh(path)?;
                        if out.starts_with(&state_dir)||out.starts_with(&floor_dir){return Err(invalid("certificate output must be outside node/floor directories"));}
                        let report=control.campaign(op=="resume")?;
                        let certified=report.certificate.is_some();
                        if let Some(cert)=report.certificate{write_out(&out,&cert)?;}
                        println!("election_campaign term={} votes={} unavailable={} denied={} superseded={} certified={}",report.term,report.votes,report.unavailable,report.denied,report.superseded,certified);Ok(())
                    })();
                    if let Err(e)=attempt{println!("election_control_error {e}");}
                }else if cmd=="auto-status"{
                    if let Some(auto)=auto.as_ref(){
                        let s=auto.status()?;
                        println!("auto_status term={} leader={} ready={} contacting_majority={}",s.term,s.leader.map(|id|text_hex(&id)).unwrap_or_else(||"none".into()),s.ready,s.contacting_majority);
                    }else{println!("election_control_error automatic election disabled");}
                }else if cmd=="heartbeat-status"{
                    if let Some(h)=control.heartbeat_hint()?{println!("heartbeat_status term={} leader={} sequence={} age_ms={}",h.term,text_hex(&h.leader),h.sequence,h.age_ms);}
                    else{println!("heartbeat_status none=true");}
                }else if cmd.starts_with("heartbeat\t"){
                    let attempt=(||->Result<()>{
                        let fields:Vec<_>=cmd.split('\t').collect();
                        let ["heartbeat",cert,sequence]=fields.as_slice()else{return Err(invalid("heartbeat requires CERT_FILE and SEQUENCE"));};
                        let report=control.heartbeat_once(&read(cert,e::MAX_CERTIFICATE_BYTES,false)?,number(sequence)?)?;
                        println!("heartbeat_result term={} sequence={} acknowledged={} unavailable={} majority={} superseded={}",report.term,report.sequence,report.acknowledged,report.unavailable,report.majority,report.superseded);Ok(())
                    })();
                    if let Err(error)=attempt{println!("election_control_error {error}");}
                }else if cmd.starts_with("catchup\t"){
                    let attempt=(||->Result<()>{
                        let fields:Vec<_>=cmd.split('\t').collect();
                        let ["catchup",peer,start,count]=fields.as_slice()else{return Err(invalid("catchup requires peer hex, start index, max count"));};
                        let start=number(start)?;let count:usize=number(count)?.try_into().map_err(|_|invalid("catchup count bound"))?;
                        let n=control.catchup_peer(hex(peer)?,start,count)?;
                        println!("historical_catchup start={} confirmed={} next_index={}",start,n,start.checked_add(n as u64).ok_or(invalid("catchup next index overflow"))?);
                        Ok(())
                    })();
                    if let Err(error)=attempt{println!("election_control_error {error}");}
                }else if cmd.starts_with("replicate\t")||cmd.starts_with("replicate-resume\t")||cmd.starts_with("resolve-inherited\t")||cmd.starts_with("auto-replicate\t"){
                    let attempt=(||->Result<()>{
                        let fields:Vec<_>=cmd.split('\t').collect();
                        let report=match fields.as_slice(){
                            ["replicate",cert,payload]=>{
                                let election=read(cert,e::MAX_CERTIFICATE_BYTES,false)?;
                                let bytes=Zeroizing::new(read(payload,e::MAX_LOG_PAYLOAD,false)?);
                                control.replicate(&election,&bytes)?
                            }
                            ["replicate-resume",index]=>control.resume_replication(number(index)?)?,
                            ["resolve-inherited",cert]=>control.resolve_inherited(&read(cert,e::MAX_CERTIFICATE_BYTES,false)?)?,
                            ["auto-replicate",payload]=>auto.as_ref().ok_or(invalid("automatic election disabled"))?.replicate(&Zeroizing::new(read(payload,e::MAX_LOG_PAYLOAD,false)?))?,
                            _=>return Err(invalid("replicate requires CERT and PAYLOAD_FILE or exact resume index")),
                        };
                        let native=control.native_status()?;
                        if native.enabled{
                            println!("replication_result term={} index={} accepted={} unavailable={} local_committed={} remote_committed={} superseded={} native_healthy={} native_last_verified_applied_index={}",report.position.term,report.position.index,report.accepted,report.unavailable,report.local_committed,report.remote_committed,report.superseded,native.healthy,native.last_verified_applied_index);
                        }else{
                            println!("replication_result term={} index={} accepted={} unavailable={} local_committed={} remote_committed={} superseded={}",report.position.term,report.position.index,report.accepted,report.unavailable,report.local_committed,report.remote_committed,report.superseded);
                        }
                        Ok(())
                    })();
                    if let Err(error)=attempt{println!("election_control_error {error}");}
                }else{println!("election_control_error invalid command");}
                io::stdout().flush()?;
            }
            Ok(())
        })();
        stop.store(true,Ordering::Release);let joined=worker.join().map_err(|_|Error::Poisoned)?;
        let automatic=if let Some(w)=auto_worker{w.join().map_err(|_|Error::Poisoned)?}else{Ok(())};
        let client_result=if let Some(w)=client_worker{w.join().map_err(|_|Error::Poisoned)?}else{Ok(())};
        result?;joined?;automatic?;client_result
    }
    pub fn run(a:&[String])->Result<()>{
        match arg(a,1)?{
            "key-public"=>{
                if a.len()!=4{return Err(invalid("key-public NODE_PRIVATE_DER NEW_PUBLIC"));}
                write_out(&fresh(arg(a,3)?)?,&signer(arg(a,2)?)?.public_key()?)?;
            }
            "membership-sign"|"membership-sign-raw"=>{
                if a.len()<12||(a.len()-6)%2!=0||a.len()>6+e::MAX_MEMBERS*2{return Err(invalid("membership-sign OWNER_DER CLUSTER EPOCH NEW_MEMBERSHIP NODE_HEX NODE_PUBLIC ..."));}
                let mut members=Vec::new();for pair in a[6..].chunks_exact(2){members.push(Member{id:hex(&pair[0])?,public_key:public(&pair[1])?});}
                let m=if a[1]=="membership-sign-raw"{Membership::new_raw(hex(arg(a,3)?)?,number(arg(a,4)?)?,members)?}else{Membership::new(hex(arg(a,3)?)?,number(arg(a,4)?)?,members)?};
                let artifact=m.sign(&signer(arg(a,2)?)?)?;write_out(&fresh(arg(a,5)?)?,&artifact)?;
                println!("membership_pin={}",text_hex(&VerifiedMembership::artifact_digest(&artifact)));
            }
            "node-init"=>{
                if a.len()!=14{return Err(invalid("node-init MEMBERSHIP OWNER_PUBLIC CLUSTER EPOCH PIN NODE_HEX NODE_DER STATE_KEY STATE_DIR LAST_LOG COMMITTED_LOG NEW_FLOOR"));}
                let output=outputs(arg(a,10)?,&[arg(a,13)?])?;
                let n=ElectionNode::create(arg(a,10)?,&*key(arg(a,9)?)?,membership(a)?,hex(arg(a,7)?)?,signer(arg(a,8)?)?,log(arg(a,11)?)?,log(arg(a,12)?)?)?;
                write_out(&output[0],&n.state()?.checkpoint.to_bytes())?;report(&n)?;
            }
            "node-start"|"node-resume"=>{
                if a.len()!=15{return Err(invalid("node-start or node-resume COMMON OLD_FLOOR NEW_REQUEST NEW_VOTE NEW_FLOOR"));}
                let output=outputs(arg(a,10)?,&[arg(a,12)?,arg(a,13)?,arg(a,14)?])?;
                let mut n=node(a)?;
                let (request,vote)=if a[1]=="node-start"{n.start_election()?}else{n.resume_election()?};
                // Record the exact new external checkpoint before releasing
                // any request or grant. Operator stores this independently.
                write_out(&output[2],&n.state()?.checkpoint.to_bytes())?;write_out(&output[0],&request)?;write_out(&output[1],&vote)?;report(&n)?;
            }
            "node-vote"=>{
                if a.len()!=15{return Err(invalid("node-vote COMMON OLD_FLOOR REQUEST NEW_VOTE NEW_FLOOR"));}
                let output=outputs(arg(a,10)?,&[arg(a,13)?,arg(a,14)?])?;
                let mut n=node(a)?;let request=read(arg(a,12)?,e::REQUEST_BYTES,false)?;
                let grant=n.grant(&request)?;
                write_out(&output[1],&n.state()?.checkpoint.to_bytes())?;
                if let Some(vote)=grant{write_out(&output[0],&vote)?;println!("vote=granted");}else{println!("vote=denied");}
                report(&n)?;
            }
            "node-log-enable"=>{
                if a.len()!=13{return Err(invalid("node-log-enable COMMON OLD_FLOOR NEW_FLOOR"));}
                let output=outputs(arg(a,10)?,&[arg(a,12)?])?;let mut n=node(a)?;
                let floor=n.enable_replicated_log()?;write_out(&output[0],&floor.to_bytes())?;report(&n)?;
            }
            "node-raw-create"|"node-raw-apply"|"node-raw-check"=>{
                use atomdb::replicated_apply::ReplicatedRawDb;
                let create=a[1]=="node-raw-create";let apply=a[1]=="node-raw-apply";
                if (create||apply)&&a.len()!=16||!create&&!apply&&a.len()!=17{return Err(invalid("node-raw-create COMMON OLD_FLOOR DB PASSWORD_FILE KEY_FILE_OR_NONE PAGE_SIZE; node-raw-apply COMMON OLD_FLOOR DB PASSWORD_FILE KEY_FILE_OR_NONE MAX_ENTRIES; node-raw-check COMMON OLD_FLOOR DB PASSWORD_FILE KEY_FILE_OR_NONE KEY EXPECTED_FILE_OR_ABSENT"));}
                let n=node(a)?;let password=Zeroizing::new(read(arg(a,13)?,1024,true)?);
                let extra=if arg(a,14)?=="none"{None}else{Some(key(arg(a,14)?)?)};
                let path=if create{fresh(arg(a,12)?)?}else{fs::canonicalize(arg(a,12)?)?};
                if path.starts_with(fs::canonicalize(arg(a,10)?)?){return Err(invalid("native replica must be outside election state directory"));}
                let extra=extra.as_deref();
                if create{
                    let ps:u32=number(arg(a,15)?)?.try_into().map_err(|_|invalid("native replica page size"))?;
                    let db=ReplicatedRawDb::create(&path,ps,&password,extra,&n)?;
                    println!("native_replica_created=true applied_index={} committed_index={}",db.progress(&n)?.applied.index,db.progress(&n)?.committed.index);
                }else{
                    let mut db=ReplicatedRawDb::open(&path,&password,extra,&n)?;
                    if apply{
                        let max=number(arg(a,15)?)?;
                        if !(1..=4096).contains(&max){return Err(invalid("native replica apply count bound"));}
                        let mut applied=0;
                        while applied<max&&db.apply_next(&n)?{applied+=1;}
                        let progress=db.progress(&n)?;
                        println!("native_replica_applied={} applied_index={} committed_index={}",applied,progress.applied.index,progress.committed.index);
                    }else{
                        let value=db.get(&n,number(arg(a,15)?)?)?;
                        let matches=if arg(a,16)?=="absent"{value.is_none()}else{
                            let expected=Zeroizing::new(read(arg(a,16)?,e::MAX_LOG_PAYLOAD,false)?);
                            value.as_deref()==Some(expected.as_slice())
                        };
                        if !matches{return Err(invalid("native replica value differs from explicit expectation"));}
                        println!("verified_native_replica_value=true applied_index={}",db.progress(&n)?.applied.index);
                    }
                }
            }
            "node-log-check"=>{
                if a.len()!=14{return Err(invalid("node-log-check COMMON OLD_FLOOR INDEX EXPECTED_FILE"));}
                let n=node(a)?;let expected=Zeroizing::new(read(arg(a,13)?,e::MAX_LOG_PAYLOAD,false)?);
                let actual=n.committed_payload(number(arg(a,12)?)?)?;
                if *actual!=*expected{return Err(invalid("committed payload differs from explicit expected bytes"));}
                println!("verified_committed_payload=true index={} length={}",arg(a,12)?,actual.len());
            }
            "node-inspect"=>{
                if a.len()!=13{return Err(invalid("node-inspect COMMON OLD_FLOOR NEW_FLOOR"));}
                let output=outputs(arg(a,10)?,&[arg(a,12)?])?;let n=node(a)?;
                write_out(&output[0],&n.state()?.checkpoint.to_bytes())?;report(&n)?;
            }
            #[cfg(feature="server-pq")]
            "node-serve"|"node-serve-raw"|"node-serve-auto"|"node-serve-raw-auto"|"node-serve-raw-auto-client"=>serve(a)?,
            #[cfg(feature="server-pq")]
            "quorum-client-identity"=>{if a.len()!=3{return Err(invalid("quorum-client-identity MEMBERSHIP_PIN"));}println!("{}",text_hex(&atomdb::server::cluster_identity(hex(arg(a,2)?)?)));},
            #[cfg(feature="server-pq")]
            "quorum-status"|"quorum-get"|"quorum-write"|"quorum-resolve"=>client(a)?,
            #[cfg(feature="server-pq")]
            "network-request"=>{
                if a.len()!=13{return Err(invalid("network-request MEMBERSHIP OWNER_PUBLIC CLUSTER EPOCH PIN ENDPOINTS ENDPOINTS_PIN NODE_HEX REQUEST NEW_VOTE TIMEOUT_MS"));}
                let out=fresh(arg(a,11)?)?;
                let map=peers(a,7,8)?;
                let request=read(arg(a,10)?,e::REQUEST_BYTES,false)?;
                match map.request_vote(hex(arg(a,9)?)?,&request,std::time::Duration::from_millis(number(arg(a,12)?)?))?{
                    Some(vote)=>{write_out(&out,&vote)?;println!("network_vote=granted");}
                    None=>println!("network_vote=denied"),
                }
            }
            "certificate"=>{
                if a.len()<10||a.len()>9+e::MAX_MEMBERS{return Err(invalid("certificate MEMBERSHIP OWNER_PUBLIC CLUSTER EPOCH PIN REQUEST NEW_CERTIFICATE VOTE ..."));}
                let m=membership(a)?;let request=read(arg(a,7)?,e::REQUEST_BYTES,false)?;
                let votes=a[9..].iter().map(|p|read(p,e::VOTE_BYTES,false)).collect::<Result<Vec<_>>>()?;
                let cert=e::certificate(&m,&request,&votes)?;write_out(&fresh(arg(a,8)?)?,&cert)?;
                let r=e::verify_certificate(&m,&cert)?;println!("historical_election_certificate=true term={} candidate={}",r.term,text_hex(&r.candidate));
            }
            "verify-certificate"=>{
                if a.len()!=8{return Err(invalid("verify-certificate MEMBERSHIP OWNER_PUBLIC CLUSTER EPOCH PIN CERTIFICATE"));}
                let m=membership(a)?;let r=e::verify_certificate(&m,&read(arg(a,7)?,e::MAX_CERTIFICATE_BYTES,false)?)?;
                println!("historical_election_certificate=true term={} candidate={} request_digest={}",r.term,text_hex(&r.candidate),text_hex(&r.request_digest()));
            }
            "--help"|"help"=>println!(concat!("ATOM DB ",env!("CARGO_PKG_VERSION")," durable election control (Unix; no writable promotion).\nkey-public PRIVATE_DER NEW_PUBLIC\nmembership-sign OWNER_DER CLUSTER_HEX EPOCH NEW_MEMBERSHIP NODE_HEX NODE_PUBLIC ...\nCOMMON = MEMBERSHIP OWNER_PUBLIC CLUSTER_HEX EPOCH PIN_HEX NODE_HEX NODE_DER STATE_KEY STATE_DIR\nnode-init COMMON LAST_TERM:INDEX:DIGEST COMMITTED_TERM:INDEX:DIGEST NEW_FLOOR\nnode-start COMMON OLD_FLOOR NEW_REQUEST NEW_VOTE NEW_FLOOR\nnode-resume COMMON OLD_FLOOR NEW_REQUEST NEW_VOTE NEW_FLOOR\nnode-vote COMMON OLD_FLOOR REQUEST NEW_VOTE NEW_FLOOR\nnode-inspect COMMON OLD_FLOOR NEW_FLOOR\nnode-log-enable COMMON OLD_FLOOR NEW_FLOOR (empty genesis only; no native DB apply)\nnode-log-check COMMON OLD_FLOOR INDEX EXPECTED_FILE\nnode-raw-create COMMON OLD_FLOOR DB PASSWORD_FILE KEY_FILE_OR_NONE PAGE_SIZE\nnode-raw-apply COMMON OLD_FLOOR DB PASSWORD_FILE KEY_FILE_OR_NONE MAX_ENTRIES\nnode-raw-check COMMON OLD_FLOOR DB PASSWORD_FILE KEY_FILE_OR_NONE KEY EXPECTED_FILE_OR_ABSENT\ncertificate MEMBERSHIP OWNER_PUBLIC CLUSTER EPOCH PIN REQUEST NEW_CERTIFICATE VOTE ...\nverify-certificate MEMBERSHIP OWNER_PUBLIC CLUSTER EPOCH PIN CERTIFICATE\nserver-pq only: node-serve COMMON OLD_FLOOR ENDPOINTS ENDPOINTS_PIN TLS_CERT TLS_KEY FLOOR_DIR TIMEOUT_MS MAX_CONNECTIONS [--allow-remote]\nserver-pq only: node-serve-raw same arguments plus DB PASSWORD_FILE KEY_FILE_OR_NONE before optional --allow-remote. Add -auto to opt into supervised automatic election/contact. node-serve-raw-auto-client adds CLIENT_ADDR AUTH3_USERS AUDIT_FILE before optional --allow-remote. Separate strict-PQ native quorum listener. quorum-client-identity MEMBERSHIP_PIN; quorum-status/quorum-get/quorum-write/quorum-resolve ADDR HOST CA LEAF_PIN CLUSTER_ID USER PASSWORD_FILE PRIVATE_DER [KEY EXPECTED_FILE_OR_ABSENT | PREDECESSOR NONCE BATCH_FILE]. Persist the exact predecessor, nonce, and raw batch before sending a write; resolve original token after uncertain outcome, never automatically rebase.\nTrusted stdin: status, auto-status, auto-replicate<TAB>PAYLOAD_FILE, native-check<TAB>KEY<TAB>EXPECTED_FILE_OR_ABSENT, campaign<TAB>NEW_CERTIFICATE, resume<TAB>NEW_CERTIFICATE, replicate<TAB>CERT_FILE<TAB>PAYLOAD_FILE, replicate-resume<TAB>INDEX, resolve-inherited<TAB>CERT_FILE, heartbeat<TAB>CERT_FILE<TAB>SEQUENCE, heartbeat-status, catchup<TAB>PEER_HEX<TAB>START_INDEX<TAB>MAX_COUNT, stop.\nserver-pq only: network-request MEMBERSHIP OWNER_PUBLIC CLUSTER EPOCH PIN ENDPOINTS ENDPOINTS_PIN NODE_HEX REQUEST NEW_VOTE TIMEOUT_MS\nRetain latest floor independently. Certificate is historical evidence, not write authorization.")),
            _=>return Err(invalid("unknown election command"))
        }
        Ok(())
    }
}
#[cfg(unix)]
fn main(){let a:Vec<String>=std::env::args().collect();if a.len()==2 && matches!(a[1].as_str(),"--version"|"-V"|"version"){println!("ATOM DB election {}",env!("CARGO_PKG_VERSION"));return;}if let Err(e)=platform::run(&a){eprintln!("{e}");std::process::exit(1);}}
#[cfg(not(unix))]
fn main(){let a:Vec<String>=std::env::args().collect();if a.len()==2 && matches!(a[1].as_str(),"--version"|"-V"|"version"){println!("ATOM DB election {}",env!("CARGO_PKG_VERSION"));return;}eprintln!("election durable control is currently Unix-only");std::process::exit(1);}
