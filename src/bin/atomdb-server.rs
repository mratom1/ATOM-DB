use atomdb::{Db,Error,Result,server::{self,Options,Role,Server,Users},snapshot::{SharedDb,SharedRelDb},relational::{RelDb,Value}};
use std::{fs::File,io::{Read,Write},net::SocketAddr,sync::{Arc,atomic::AtomicBool},path::Path,time::Duration};
use zeroize::Zeroizing;
fn arg(a:&[String],i:usize)->Result<&str>{a.get(i).map(String::as_str).ok_or(Error::Invalid("missing argument"))}
fn password(path:&str)->Result<Zeroizing<Vec<u8>>>{
    let mut b=Zeroizing::new(Vec::new());File::open(path)?.take(1025).read_to_end(&mut *b)?;
    if b.is_empty()||b.len()>1024{return Err(Error::Invalid("password file must be 1..1024 bytes"));}
    Ok(b)
}
fn key_file(path:&str)->Result<Zeroizing<[u8;32]>>{
    let mut key=Zeroizing::new([0;32]);let mut f=File::open(path)?;
    f.read_exact(&mut *key)?;let mut extra=Zeroizing::new([0]);if f.read(&mut *extra)?!=0{return Err(Error::Invalid("key file must contain exactly 32 bytes"));}
    Ok(key)
}
fn require_reply(r:server::Reply)->Result<Vec<u8>>{
    if r.status==server::OK{Ok(r.data)}else{
        Err(Error::Io(std::io::Error::other(format!("server status {}",r.status))))
    }
}
fn read_bounded(path:&str,max:usize)->Result<Vec<u8>>{
    let mut b=Vec::new();File::open(path)?.take(max as u64+1).read_to_end(&mut b)?;
    if b.len()>max{return Err(Error::Invalid("parameter file too large"));}
    Ok(b)
}
#[cfg(feature="server-pq")]
fn topology_hex<const N:usize>(s:&str)->Result<[u8;N]>{
    if s.len()!=N*2||!s.bytes().all(|b|b.is_ascii_hexdigit()){return Err(Error::Invalid("invalid topology hex length"));}
    let mut out=[0u8;N];for(i,x)in out.iter_mut().enumerate(){*x=u8::from_str_radix(&s[2*i..2*i+2],16).map_err(|_|Error::Invalid("invalid topology hex"))?;}Ok(out)
}
#[cfg(feature="server-pq")]
fn topology_hex_text(b:&[u8])->String{b.iter().map(|v|format!("{v:02x}")).collect()}
#[cfg(feature="server-pq")]
fn load_topology(file:&str,public:&str,cluster:&str,epoch:&str,digest:&str)->Result<atomdb::topology::VerifiedTopology>{
    let body=read_bounded(file,atomdb::topology::MAX_TOPOLOGY_BYTES)?;
    let public=read_bounded(public,atomdb::pq_identity::PUBLIC_KEY_BYTES)?;
    let epoch=epoch.parse::<u64>().map_err(|_|Error::Invalid("invalid topology epoch"))?;
    atomdb::topology::VerifiedTopology::verify(&body,&public,topology_hex(cluster)?,epoch,topology_hex(digest)?)
}
#[cfg(feature="server-pq")]
fn parse_identity(s:&str)->Result<[u8;16]>{
    if s.len()!=32||!s.bytes().all(|b|b.is_ascii_hexdigit()){return Err(Error::Invalid("expected database identity (32 hex digits)"));}
    let mut out=[0u8;16];for (i,x) in out.iter_mut().enumerate(){*x=u8::from_str_radix(&s[2*i..2*i+2],16).map_err(|_|Error::Invalid("invalid identity"))?;}Ok(out)
}
#[cfg(feature="server-pq")]
fn load_signer(path:&str)->Result<atomdb::pq_identity::OwnerSigningKey>{
    let m=std::fs::symlink_metadata(path)?;
    if !m.is_file()||m.len()>16384{return Err(Error::Invalid("signing key file type/size"));}
    #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;if m.permissions().mode()&0o077!=0{return Err(Error::Invalid("private signing key must not be group/world accessible"));}}
    let mut der=Zeroizing::new(Vec::new());File::open(path)?.take(16385).read_to_end(&mut *der)?;
    atomdb::pq_identity::OwnerSigningKey::from_pkcs8(&der)
}
#[cfg(feature="server-pq")]
fn write_new_public(path:&str,data:&[u8])->Result<()>{
    let path=Path::new(path);
    let parent=path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut f=tempfile::NamedTempFile::new_in(parent)?;
    f.write_all(data)?;f.as_file().sync_all()?;
    f.persist_noclobber(path).map_err(|e|Error::Io(e.error))?;
    #[cfg(unix)] File::open(parent)?.sync_all()?;
    Ok(())
}
#[cfg(feature="server-pq")]
fn parse_fingerprint(s:&str)->Result<[u8;32]>{
    if s.len()!=64||!s.bytes().all(|b|b.is_ascii_hexdigit()){return Err(Error::Invalid("expected AUTH3 fingerprint (64 hex digits)"));}
    let mut out=[0u8;32];for (i,x) in out.iter_mut().enumerate(){*x=u8::from_str_radix(&s[2*i..2*i+2],16).map_err(|_|Error::Invalid("invalid AUTH3 fingerprint"))?;}Ok(out)
}
#[cfg(feature="server-pq")]
fn fingerprint_text(bytes:[u8;32])->String{bytes.iter().map(|b|format!("{b:02x}")).collect()}
#[cfg(all(unix,feature="server-pq"))]
fn read_activation_checkpoint(p:&str)->Result<server::AccountActivationCheckpoint>{
    server::AccountActivationCheckpoint::from_bytes(&read_bounded(p,server::ACCOUNT_ACTIVATION_CHECKPOINT_BYTES)?)
}
#[cfg(all(unix,feature="server-pq"))]
fn export_activation_checkpoint(handle:&server::AccountReloadHandle,path:&str)->Result<u64>{
    let c=handle.durable_checkpoint()?.ok_or(Error::Invalid("durable account activation not enabled"))?;
    write_new_public(path,&c.to_bytes())?;Ok(c.epoch)
}
/// Explicitly trusted local process control stream; never accessible to a
/// remote client. Only enabled by the local operator's start-up flag.
#[cfg(feature="server-pq")]
fn account_control_loop(handle:server::AccountReloadHandle)->Result<()>{
    use std::io::BufRead;
    const MAX_LINE:usize=8192;
    let stdin=std::io::stdin();let mut input=stdin.lock();let mut line=Vec::new();
    loop{
        line.clear();
        let n=input.by_ref().take((MAX_LINE+1) as u64).read_until(b'\n',&mut line)?;
        if n==0{return Ok(());}
        if n>MAX_LINE||line.last()!=Some(&b'\n'){return Err(Error::Invalid("account control line bound or missing newline"));}
        line.pop();if line.last()==Some(&b'\r'){line.pop();}
        #[cfg(unix)]
        if let Ok(command)=std::str::from_utf8(&line){
            if let Some(path)=command.strip_prefix("checkpoint\t"){
                match export_activation_checkpoint(&handle,path){
                    Ok(epoch)=>println!("AUTH3-CONTROL CHECKPOINT epoch={epoch}"),
                    Err(e)=>println!("AUTH3-CONTROL ERROR {e}"),
                }
                std::io::stdout().flush()?;continue;
            }
        }
        let result=(||{
            let command=std::str::from_utf8(&line).map_err(|_|Error::Invalid("account control command UTF8"))?;
            if command=="status"{return handle.status();}
            let mut fields=command.splitn(3,'\t');
            if fields.next()!=Some("reload"){return Err(Error::Invalid("use status or reload<TAB>fingerprint<TAB>new-store-path"));}
            let expected=parse_fingerprint(fields.next().ok_or(Error::Invalid("missing expected fingerprint"))?)?;
            let path=fields.next().filter(|s|!s.is_empty()).ok_or(Error::Invalid("missing replacement AUTH3 path"))?;
            handle.reload_from_file(expected,path)
        })();
        match result{
            Ok(status)=>println!("AUTH3-CONTROL OK epoch={} fingerprint={}",status.epoch,fingerprint_text(status.fingerprint)),
            Err(e)=>println!("AUTH3-CONTROL ERROR {e}"),
        }
        std::io::stdout().flush()?;
    }
}
/// Trusted local PITR checkpoint controls, optionally multiplex AUTH3 controls.
#[cfg(all(unix,feature="server-pq"))]
fn pitr_control_loop(db:SharedRelDb,archive_dir:std::path::PathBuf,accounts:Option<server::AccountReloadHandle>)->Result<()>{
    use std::io::BufRead;
    const MAX_LINE:usize=8192;
    let stdin=std::io::stdin();let mut input=stdin.lock();let mut line=Vec::new();
    loop{
        line.clear();
        let n=input.by_ref().take((MAX_LINE+1) as u64).read_until(b'\n',&mut line)?;
        if n==0{return Ok(());}
        if n>MAX_LINE||line.last()!=Some(&b'\n'){return Err(Error::Invalid("PITR control line bound or missing newline"));}
        line.pop();if line.last()==Some(&b'\r'){line.pop();}
        let command=std::str::from_utf8(&line).map_err(|_|Error::Invalid("PITR control command UTF8"))?;
        let mut fields=command.split('\t');
        let op=fields.next().unwrap_or("");
        if matches!(op,"pitr-status"|"pitr-checkpoint"){
            let result=(||{
                let cp=db.pitr_checkpoint()?;
                if op=="pitr-checkpoint"{
                    let path=fields.next().filter(|p|!p.is_empty()).ok_or(Error::Invalid("missing checkpoint path"))?;
                    if fields.next().is_some(){return Err(Error::Invalid("unexpected PITR checkpoint field"));}
                    let parent=Path::new(path).parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new("."));
                    if std::fs::canonicalize(parent)?.starts_with(&archive_dir){return Err(Error::Invalid("PITR checkpoint output must be outside archive directory"));}
                    write_new_public(path,&cp.to_bytes())?;
                }else if fields.next().is_some(){return Err(Error::Invalid("unexpected PITR status field"));}
                Ok(cp.generation)
            })();
            match result{Ok(generation)=>println!("PITR-CONTROL OK generation={generation}"),Err(e)=>println!("PITR-CONTROL ERROR {e}"),}
        }else if op=="pitr-checkpoint-at"{
            let result=(||{
                let generation=fields.next().ok_or(Error::Invalid("missing archive generation"))?.parse::<u64>().map_err(|_|Error::Invalid("invalid archive generation"))?;
                let path=fields.next().filter(|p|!p.is_empty()).ok_or(Error::Invalid("missing checkpoint path"))?;
                if fields.next().is_some(){return Err(Error::Invalid("unexpected PITR checkpoint field"));}
                let parent=Path::new(path).parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new("."));
                if std::fs::canonicalize(parent)?.starts_with(&archive_dir){return Err(Error::Invalid("PITR checkpoint output must be outside archive directory"));}
                let cp=db.pitr_checkpoint_at(generation)?;write_new_public(path,&cp.to_bytes())?;Ok(cp.generation)
            })();
            match result{Ok(generation)=>println!("PITR-CONTROL OK generation={generation}"),Err(e)=>println!("PITR-CONTROL ERROR {e}"),}
        }else if op=="pitr-export-bundle"{
            let result=(||{
                let prior=fields.next().ok_or(Error::Invalid("missing predecessor checkpoint path"))?;
                let previous=if prior=="-"{None}else{Some(atomdb::pitr::PitrCheckpoint::from_bytes(&read_bounded(prior,atomdb::pitr::PITR_CHECKPOINT_BYTES)?)?)};
                let target=fields.next().ok_or(Error::Invalid("missing target checkpoint path"))?;
                let target=atomdb::pitr::PitrCheckpoint::from_bytes(&read_bounded(target,atomdb::pitr::PITR_CHECKPOINT_BYTES)?)?;
                let output=fields.next().filter(|p|!p.is_empty()).ok_or(Error::Invalid("missing bundle path"))?;
                let max=fields.next().ok_or(Error::Invalid("missing replica byte budget"))?.parse::<u64>().map_err(|_|Error::Invalid("invalid replica byte budget"))?;
                if fields.next().is_some(){return Err(Error::Invalid("unexpected PITR replica field"));}
                db.export_pitr_bundle(output,previous,target,max)
            })();
            match result{Ok(r)=>println!("PITR-CONTROL BUNDLE generation={} segments={} bytes={}",r.target.generation,r.segments,r.bundle_bytes),Err(e)=>println!("PITR-CONTROL ERROR {e}"),}
        }else if op=="checkpoint"{
            let result=(||{
                let h=accounts.as_ref().ok_or(Error::Invalid("account reload not enabled"))?;
                let path=fields.next().filter(|p|!p.is_empty()).ok_or(Error::Invalid("missing account checkpoint output"))?;
                if fields.next().is_some(){return Err(Error::Invalid("unexpected checkpoint field"));}
                export_activation_checkpoint(h,path)
            })();
            match result{Ok(epoch)=>println!("AUTH3-CONTROL CHECKPOINT epoch={epoch}"),Err(e)=>println!("AUTH3-CONTROL ERROR {e}"),}
        }else{
            let result=(||{
                let h=accounts.as_ref().ok_or(Error::Invalid("account reload not enabled"))?;
                if op=="status"&&fields.next().is_none(){return h.status();}
                if op!="reload"{return Err(Error::Invalid("use pitr-status/pitr-checkpoint/pitr-checkpoint-at/pitr-export-bundle or account status/reload/checkpoint"));}
                let expected=parse_fingerprint(fields.next().ok_or(Error::Invalid("missing expected fingerprint"))?)?;
                let path=fields.next().filter(|s|!s.is_empty()).ok_or(Error::Invalid("missing auth file"))?;
                if fields.next().is_some(){return Err(Error::Invalid("unexpected account reload field"));}
                h.reload_from_file(expected,path)
            })();
            match result{Ok(s)=>println!("AUTH3-CONTROL OK epoch={} fingerprint={}",s.epoch,fingerprint_text(s.fingerprint)),Err(e)=>println!("AUTH3-CONTROL ERROR {e}"),}
        }
        std::io::stdout().flush()?;
    }
}
#[cfg(unix)]
fn private_operator_file(path:&str)->Result<()>{
    use std::os::unix::fs::{MetadataExt,PermissionsExt};
    let m=std::fs::symlink_metadata(path)?;
    if !m.is_file()||m.file_type().is_symlink()||m.nlink()!=1||m.permissions().mode()&0o077!=0{
        return Err(Error::Invalid("managed operator secret must be a private regular single-link file"));
    }
    Ok(())
}
/// Trusted local process control for managed DEK rotation. Optionally shares
/// stdin with strict AUTH3 account reload; never accepts remote control frames.
#[cfg(all(unix,feature="server-pq"))]
fn managed_control_loop(mut manager:atomdb::managed_rotation::ManagedRelDb,accounts:Option<server::AccountReloadHandle>)->Result<()>{
    use std::io::BufRead;
    const MAX_LINE:usize=8192;
    let stdin=std::io::stdin();let mut input=stdin.lock();let mut line=Vec::new();
    loop{
        line.clear();
        let n=input.by_ref().take((MAX_LINE+1) as u64).read_until(b'\n',&mut line)?;
        if n==0{return Ok(());}
        if n>MAX_LINE||line.last()!=Some(&b'\n'){return Err(Error::Invalid("managed control line bound or missing newline"));}
        line.pop();if line.last()==Some(&b'\r'){line.pop();}
        let cmd=std::str::from_utf8(&line).map_err(|_|Error::Invalid("managed control command UTF8"))?;
        let mut fields=cmd.split('\t');
        let op=fields.next().unwrap_or("");
        if op=="checkpoint"{
            let result=(||{
                let h=accounts.as_ref().ok_or(Error::Invalid("account reload not enabled"))?;
                let path=fields.next().filter(|s|!s.is_empty()).ok_or(Error::Invalid("missing checkpoint output path"))?;
                if fields.next().is_some(){return Err(Error::Invalid("unexpected checkpoint field"));}
                export_activation_checkpoint(h,path)
            })();
            match result{Ok(epoch)=>println!("AUTH3-CONTROL CHECKPOINT epoch={epoch}"),Err(e)=>println!("AUTH3-CONTROL ERROR {e}"),}
        }else if matches!(op,"status"|"reload"){
            let result=(||{
                let h=accounts.as_ref().ok_or(Error::Invalid("account reload not enabled"))?;
                if op=="status"&&fields.next().is_none(){return h.status();}
                if op!="reload"{return Err(Error::Invalid("invalid status command"));}
                let expected=parse_fingerprint(fields.next().ok_or(Error::Invalid("missing expected fingerprint"))?)?;
                let path=fields.next().filter(|s|!s.is_empty()).ok_or(Error::Invalid("missing AUTH3 path"))?;
                if fields.next().is_some(){return Err(Error::Invalid("unexpected account reload field"));}
                h.reload_from_file(expected,path)
            })();
            match result{
                Ok(s)=>println!("AUTH3-CONTROL OK epoch={} fingerprint={}",s.epoch,fingerprint_text(s.fingerprint)),
                Err(e)=>println!("AUTH3-CONTROL ERROR {e}"),
            }
        }else{
            let result=(||{
                if op=="rekey-checkpoint"{
                    let path=fields.next().filter(|s|!s.is_empty()).ok_or(Error::Invalid("missing checkpoint path"))?;
                    if fields.next().is_some(){return Err(Error::Invalid("unexpected checkpoint field"));}
                    manager.shared().stats()?;
                    let c=manager.checkpoint();write_new_public(path,&c.to_bytes())?;
                    return Ok(format!("checkpoint_epoch={}",c.epoch));
                }
                if op=="rekey-status"&&fields.next().is_none(){
                    manager.shared().stats()?; // fail closed after uncertain publication
                    return Ok(format!("epoch={}",manager.checkpoint().epoch));
                }
                if op!="rekey"{return Err(Error::Invalid("use rekey-status or rekey<TAB>expected-epoch<TAB>new-password-file[<TAB>new-key-file]"));}
                let expected=fields.next().ok_or(Error::Invalid("missing expected epoch"))?.parse::<u64>().map_err(|_|Error::Invalid("invalid expected epoch"))?;
                if expected!=manager.checkpoint().epoch{return Err(Error::Invalid("managed epoch changed; inspect before retry"));}
                let pw=fields.next().filter(|s|!s.is_empty()).ok_or(Error::Invalid("missing replacement password file"))?;
                private_operator_file(pw)?;
                let secret=password(pw)?;
                let external=fields.next().map(|p|{private_operator_file(p)?;key_file(p)}).transpose()?;
                if fields.next().is_some(){return Err(Error::Invalid("unexpected data rekey field"));}
                let r=manager.rotate_data_key(&secret,external.as_ref().map(|k|&**k))?;
                Ok(format!("epoch={} data_generation={} credential_generation={} pages={} identity_preserved=true",r.current.epoch,r.generation,r.credential_generation,r.pages))
            })();
            match result{
                Ok(s)=>println!("DEK-CONTROL OK {s}"),
                Err(e)=>println!("DEK-CONTROL ERROR {e}"),
            }
        }
        std::io::stdout().flush()?;
    }
}
fn main_run(a:&[String])->Result<()>{
    // Client-only PQ PKI prefix, before optional key-login. A strict
    // certificate request never silently selects the legacy provider.
    let strict_client=a.get(1).is_some_and(|s|s=="--strict-pq-certs");
    if strict_client&&!cfg!(feature="server-pq"){return Err(Error::Invalid("strict PQ certificates require server-pq"));}
    let client_args=if strict_client{let mut v=vec![a[0].clone()];v.extend_from_slice(&a[2..]);v}else{a.to_vec()};
    let a=client_args.as_slice();
    // Client-only prefix: private key remains local, never in credentials sent.
    #[cfg(feature="server-pq")]
    let (normalized,login)=if a.get(1).is_some_and(|s|s=="--key-login"){
        let id=parse_identity(arg(a,2)?)?;let key=load_signer(arg(a,3)?)?;
        let mut v=vec![a[0].clone()];v.extend_from_slice(a.get(4..).ok_or(Error::Invalid("missing client command"))?);
        (v,Some((id,key)))
    }else{(a.to_vec(),None)};
    #[cfg(feature="server-pq")]
    let a=normalized.as_slice();
    #[cfg(feature="server-pq")]
    if login.is_some()&&!arg(a,1)?.starts_with("client-"){return Err(Error::Invalid("key-login is client only"));}
    if strict_client&&!arg(a,1)?.starts_with("client-"){return Err(Error::Invalid("strict-pq-certs prefix is client only"));}
    match arg(a,1)?{
        #[cfg(feature="server-pq")]
        "key-public"=>{
            let key=load_signer(arg(a,2)?)?;let public=key.public_key()?;
            let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(arg(a,3)?)?;
            f.write_all(&public)?;f.sync_all()?;println!("public key exported");
        }
        #[cfg(all(unix,feature="server-pq"))]
        "pitr-sign-target"=>{
            if a.len()!=6{return Err(Error::Invalid("pitr-sign-target AUTHORITY_PRIVATE_DER POLICY_HEX TRUSTED_CHECKPOINT PRIVATE_MANIFEST_DIR"));}
            let signer=load_signer(arg(a,2)?)?;
            let policy=topology_hex(arg(a,3)?)?;
            let target=atomdb::pitr::PitrCheckpoint::from_bytes(&read_bounded(arg(a,4)?,atomdb::pitr::PITR_CHECKPOINT_BYTES)?)?;
            let path=server::publish_replica_target(arg(a,5)?,&signer,policy,target)?;
            println!("replica_target_signed=true generation={} manifest={}",target.generation,path.display());
        }
        #[cfg(feature="server-pq")]
        "topology-sign"=>{
            if a.len()!=7{return Err(Error::Invalid("topology-sign PRIVATE_DER CLUSTER_HEX EPOCH ASSIGNMENTS_TEXT NEW_SIGNED_FILE"));}
            let signer=load_signer(arg(a,2)?)?;
            let cluster=topology_hex(arg(a,3)?)?;
            let epoch=arg(a,4)?.parse::<u64>().map_err(|_|Error::Invalid("invalid topology epoch"))?;
            let input=String::from_utf8(read_bounded(arg(a,5)?,256*1024)?).map_err(|_|Error::Invalid("topology text UTF8"))?;
            let mut partitions=Vec::new();
            for line in input.lines(){
                if line.trim().is_empty(){continue;}
                let f:Vec<_>=line.split_ascii_whitespace().collect();
                if f.len()!=4||partitions.len()>=atomdb::topology::MAX_PARTITIONS{return Err(Error::Invalid("topology lines: first last database_id leaf_digest"));}
                partitions.push(atomdb::topology::Partition{first:f[0].parse().map_err(|_|Error::Invalid("topology first"))?,last:f[1].parse().map_err(|_|Error::Invalid("topology last"))?,
                    database_identity:topology_hex(f[2])?,leaf_der_blake2b512:topology_hex(f[3])?});
            }
            let topology=atomdb::topology::Topology::new(cluster,epoch,partitions)?;
            let signed=topology.sign(&signer)?;
            write_new_public(arg(a,6)?,&signed)?;
            println!("topology_cluster={} epoch={} exact_digest={} partitions={}",topology_hex_text(&cluster),epoch,topology_hex_text(&atomdb::topology::Topology::artifact_digest(&signed)),topology.partitions().len());
            println!("Retain exact digest, epoch, cluster and topology authority public key independently.");
        }
        #[cfg(all(unix,feature="server-pq"))]
        "topology-enroll"|"topology-inspect"=>{
            if !(9..=10).contains(&a.len()){return Err(Error::Invalid("topology-enroll/topology-inspect DB PASSWORD_FILE SIGNED_TOPOLOGY PUBLIC_KEY CLUSTER EPOCH DIGEST [DB_KEY_FILE]"));}
            let password=password(arg(a,3)?)?;
            let key=a.get(9).map(|p|key_file(p)).transpose()?;
            let topology=load_topology(arg(a,4)?,arg(a,5)?,arg(a,6)?,arg(a,7)?,arg(a,8)?)?;
            let binding=if arg(a,1)?=="topology-enroll"{
                atomdb::topology::enroll(arg(a,2)?,&password,key.as_ref().map(|k|&**k),&topology)?
            }else{atomdb::topology::inspect_associated(arg(a,2)?,&password,key.as_ref().map(|k|&**k),&topology)?};
            println!("cluster={} epoch={} database={} first={} last={} digest={}",topology_hex_text(&binding.cluster),binding.epoch,topology_hex_text(&binding.partition.database_identity),binding.partition.first,binding.partition.last,topology_hex_text(&binding.digest));
        }
        #[cfg(feature="server-pq")]
        "identity-raw"|"identity-rel"=>{
            let pw=password(arg(a,3)?)?;let k=a.get(4).map(|s|key_file(s)).transpose()?;
            let id=if arg(a,1)?=="identity-raw"{
                Db::open_encrypted(arg(a,2)?,&pw,k.as_ref().map(|x|&**x))?.capture_rollback_anchor()?.identity()
            }else{RelDb::open_encrypted(arg(a,2)?,&pw,k.as_ref().map(|x|&**x))?.capture_rollback_anchor()?.identity()};
            for x in id{print!("{x:02x}");}println!();
        }
        #[cfg(feature="server-pq")]
        "users-create-key"|"users-create-rel-key"=>{
            let out=arg(a,2)?;let id=parse_identity(arg(a,3)?)?;
            let relational=arg(a,1)?=="users-create-rel-key";
            let n=if relational{5}else{4};
            if a.len()<4+n||(a.len()-4)%n!=0{return Err(Error::Invalid("provide account role [table ACL] password-file public-key-file groups"));}
            let mut users=Users::new()?;users.pin_database_identity(id)?;
            for c in a[4..].chunks_exact(n){
                let role=Role::parse(&c[1])?;
                if relational{
                    let tables:Vec<String>=if c[2]=="-"{vec![]}else{c[2].split(',').map(str::to_owned).collect()};
                    users.add_relational(&c[0],role,&password(&c[3])?,&tables)?;
                }else{users.add(&c[0],role,&password(&c[2])?)?;}
                users.require_signing_key(&c[0],&read_bounded(&c[n-1],atomdb::pq_identity::PUBLIC_KEY_BYTES)?)?;
            }
            users.save_new(out)?;println!("new strict public-key verifier store created");
        }
        #[cfg(feature="server-pq")]
        "users-key-request"=>{
            if a.len()!=7{return Err(Error::Invalid("users-key-request SOURCE_USERS add|rotate|recover USER NEW_PUBLIC NEW_REQUEST"));}
            let users=Users::load(arg(a,2)?)?;
            let change=server::AccountKeyChange::parse(arg(a,3)?)?;
            let public=read_bounded(arg(a,5)?,atomdb::pq_identity::PUBLIC_KEY_BYTES)?;
            let request=users.account_key_request(change,arg(a,4)?,&public)?;
            write_new_public(arg(a,6)?,&request)?;
            println!("new key request created; sign it on the new key owner's device");
        }
        #[cfg(feature="server-pq")]
        "key-sign-request"=>{
            if a.len()!=5{return Err(Error::Invalid("key-sign-request PRIVATE_DER REQUEST NEW_PROOF"));}
            let signer=load_signer(arg(a,2)?)?;
            let request=read_bounded(arg(a,3)?,atomdb::pq_identity::ACCOUNT_KEY_REQUEST_MAX)?;
            let proof=signer.sign_account_key_request(&request)?;
            write_new_public(arg(a,4)?,&proof)?;
            println!("new-key ownership proof created; keep private DER local");
        }
        #[cfg(feature="server-pq")]
        "users-rotate-key"|"users-recover-key"=>{
            let recover=arg(a,1)?=="users-recover-key";
            if a.len()!=8+usize::from(recover){return Err(Error::Invalid("users-rotate-key/users-recover-key SOURCE_USERS NEW_USERS USER [NEW_PASSWORD_FILE for recover only] NEW_PUBLIC REQUEST PROOF"));}
            let i=5+usize::from(recover);
            let mut users=Users::load(arg(a,2)?)?;
            let public=read_bounded(arg(a,i)?,atomdb::pq_identity::PUBLIC_KEY_BYTES)?;
            let request=read_bounded(arg(a,i+1)?,atomdb::pq_identity::ACCOUNT_KEY_REQUEST_MAX)?;
            let proof=read_bounded(arg(a,i+2)?,atomdb::pq_identity::SIGNATURE_BYTES)?;
            if recover{users.recover_account_key(arg(a,4)?,&password(arg(a,5)?)?,&public,&request,&proof)?;}
            else{users.rotate_account_key(arg(a,4)?,&public,&request,&proof)?;}
            users.save_new(arg(a,3)?)?;
            println!("new verifier store staged; activate explicitly via local account control or full stop/restart");
        }
        #[cfg(feature="server-pq")]
        "users-add-key"|"users-add-rel-key"=>{
            let rel=arg(a,1)?=="users-add-rel-key";
            if a.len()!=10+usize::from(rel){return Err(Error::Invalid("users-add-key/users-add-rel-key SOURCE_USERS NEW_USERS USER ROLE [TABLES_CSV for relational] PASSWORD_FILE NEW_PUBLIC REQUEST PROOF"));}
            let i=6+usize::from(rel);
            let mut users=Users::load(arg(a,2)?)?;let role=Role::parse(arg(a,5)?)?;
            let acl=if rel{Some(if arg(a,6)?=="-"{vec![]}else{arg(a,6)?.split(',').map(str::to_owned).collect::<Vec<_>>()})}else{None};
            let public=read_bounded(arg(a,i+1)?,atomdb::pq_identity::PUBLIC_KEY_BYTES)?;
            let request=read_bounded(arg(a,i+2)?,atomdb::pq_identity::ACCOUNT_KEY_REQUEST_MAX)?;
            let proof=read_bounded(arg(a,i+3)?,atomdb::pq_identity::SIGNATURE_BYTES)?;
            users.add_account_key(arg(a,4)?,role,&password(arg(a,i)?)?,acl.as_deref(),&public,&request,&proof)?;
            users.save_new(arg(a,3)?)?;
            println!("new verifier store staged; activate explicitly via local account control or full stop/restart");
        }
        #[cfg(feature="server-pq")]
        "users-revoke-key"=>{
            if a.len()!=5{return Err(Error::Invalid("users-revoke-key SOURCE_USERS NEW_USERS USER"));}
            let mut users=Users::load(arg(a,2)?)?;
            users.revoke_account_key(arg(a,4)?)?;
            users.save_new(arg(a,3)?)?;
            println!("new verifier store staged; revocation takes effect only after explicit activation");
        }
        #[cfg(feature="server-pq")]
        "users-config-fingerprint"=>{
            if a.len()!=3{return Err(Error::Invalid("users-config-fingerprint SOURCE_USERS"));}
            println!("{}",fingerprint_text(Users::load(arg(a,2)?)?.configuration_fingerprint()?));
        }
        "users-key-help"=>println!("AUTH3 offline lifecycle (server-pq only)\nusers-key-request SOURCE_USERS add|rotate|recover USER NEW_PUBLIC NEW_REQUEST\nkey-sign-request PRIVATE_DER REQUEST NEW_PROOF\nusers-rotate-key SOURCE_USERS NEW_USERS USER NEW_PUBLIC REQUEST PROOF\nusers-recover-key SOURCE_USERS NEW_USERS USER NEW_PASSWORD_FILE NEW_PUBLIC REQUEST PROOF\nusers-add-key SOURCE_USERS NEW_USERS USER ROLE PASSWORD_FILE NEW_PUBLIC REQUEST PROOF\nusers-add-rel-key SOURCE_USERS NEW_USERS USER ROLE TABLES_CSV PASSWORD_FILE NEW_PUBLIC REQUEST PROOF\nusers-revoke-key SOURCE_USERS NEW_USERS USER\nusers-config-fingerprint SOURCE_USERS\nAll replacement stores are staged, never overwritten. Either activate using --account-reload-stdin (trusted operator stream) or stop and restart with the new store and --require-owner-keys."),
        "users-create"=>{
            let out=arg(a,2)?;
            if a.len()<6||(a.len()-3)%3!=0{return Err(Error::Invalid("provide username role password-file triples"));}
            let mut users=Users::new()?;
            for chunk in a[3..].chunks_exact(3){users.add(&chunk[0],Role::parse(&chunk[1])?,&password(&chunk[2])?)?;}
            users.save_new(out)?;println!("new private verifier store created");
        }
        "users-create-rel"=>{
            let out=arg(a,2)?;
            if a.len()<7||(a.len()-3)%4!=0{return Err(Error::Invalid("provide username role tables-csv password-file groups"));}
            let mut users=Users::new()?;
            for c in a[3..].chunks_exact(4){
                let tables:Vec<String>=if c[2]=="-"{vec![]}else{c[2].split(',').map(str::to_owned).collect()};
                users.add_relational(&c[0],Role::parse(&c[1])?,&password(&c[3])?,&tables)?;
            }
            users.save_new(out)?;println!("new private relational verifier store created");
        }
        #[cfg(all(unix,feature="server-pq"))]
        "account-activation-init"=>{
            if a.len()!=6{return Err(Error::Invalid("account-activation-init NEW_DIR USERS_FILE MANAGEMENT_KEY_FILE NEW_CHECKPOINT_FILE"));}
            private_operator_file(arg(a,4)?)?;
            let key=key_file(arg(a,4)?)?;
            let cp=server::create_account_activation_journal(arg(a,2)?,arg(a,3)?,&key)?;
            write_new_public(arg(a,5)?,&cp.to_bytes())?;
            println!("activation_journal_created=true epoch={} fingerprint={}",cp.epoch,fingerprint_text(cp.fingerprint));
        }
        #[cfg(all(unix,feature="server-pq"))]
        "account-activation-inspect"=>{
            if !(5..=6).contains(&a.len()){return Err(Error::Invalid("account-activation-inspect DIR MANAGEMENT_KEY_FILE NEW_CHECKPOINT_FILE [TRUSTED_MINIMUM_CHECKPOINT_FILE]"));}
            private_operator_file(arg(a,3)?)?;
            let key=key_file(arg(a,3)?)?;
            let minimum=a.get(5).map(|p|read_activation_checkpoint(p)).transpose()?;
            let cp=server::inspect_account_activation_journal(arg(a,2)?,&key,minimum)?;
            write_new_public(arg(a,4)?,&cp.to_bytes())?;
            println!("activation_verified=true epoch={} fingerprint={}",cp.epoch,fingerprint_text(cp.fingerprint));
        }
        "serve"|"serve-rel"=>{
            let dbfile=arg(a,2)?;let pw=password(arg(a,3)?)?;
            let users=Users::load(arg(a,4)?)?;let relational=arg(a,1)?=="serve-rel";
            let audit=arg(a,7)?;
            // Local-only default. Explicit non-loopback opt-in requires
            // final --allow-remote argument; no implicit public binding.
            let addr=a.get(8).map(String::as_str).unwrap_or("127.0.0.1:7040").parse::<SocketAddr>().map_err(|_|Error::Invalid("invalid listen address"))?;
            let mut options=Options::default();let mut session_idle_timeout=None;let mut db_key=None;let mut rel_journal=false;let mut flags=a.iter().skip(9);
            #[cfg(unix)]
            let mut managed_key=None;
            #[cfg(unix)]
            let mut managed_minimum=None;
            #[cfg(unix)]
            let mut db_key_path=None;
            #[cfg(all(unix,feature="server-pq"))]
            let mut dek_control=false;
            #[cfg(feature="server-pq")]
            let mut strict_server=false;
            #[cfg(feature="server-pq")]
            let mut account_control=false;
            #[cfg(all(unix,feature="server-pq"))]
            let(mut activation_dir,mut activation_key,mut activation_minimum)=(None,None,None);
            #[cfg(all(unix,feature="server-pq"))]
            let(mut pitr_dir,mut pitr_key,mut pitr_minimum,mut pitr_control)=(None,None,None,false);
            #[cfg(all(unix,feature="server-pq"))]
            let mut pitr_shared=None;
            #[cfg(all(unix,feature="server-pq"))]
            let mut replica_pull=None;
            #[cfg(all(unix,feature="server-pq"))]
            let mut partition_topology=None;
            while let Some(flag)=flags.next(){match flag.as_str(){
                "--allow-remote"=>options.allow_remote=true,
                #[cfg(all(unix,feature="server-pq"))]
                "--partition-topology"=>{
                    if partition_topology.is_some(){return Err(Error::Invalid("duplicate partition topology option"));}
                    let mut next=||flags.next().ok_or(Error::Invalid("partition topology requires file, public key, cluster hex, epoch, digest"));
                    let file=next()?;let public=next()?;let cluster=next()?;let epoch=next()?;let digest=next()?;
                    partition_topology=Some(load_topology(file,public,cluster,epoch,digest)?);
                },

                "--require-owner-keys"=>options.require_owner_keys=true,
                #[cfg(feature="server-pq")]
                "--strict-pq-certs"=>strict_server=true,
                #[cfg(feature="server-pq")]
                "--account-reload-stdin"=>account_control=true,
                #[cfg(all(unix,feature="server-pq"))]
                "--account-activation-dir"=>activation_dir=Some(flags.next().ok_or(Error::Invalid("missing activation directory"))?),
                #[cfg(all(unix,feature="server-pq"))]
                "--account-activation-key-file"=>{
                    let path=flags.next().ok_or(Error::Invalid("missing activation key file"))?;
                    private_operator_file(path)?;activation_key=Some(key_file(path)?);
                },
                #[cfg(all(unix,feature="server-pq"))]
                "--account-activation-minimum-file"=>activation_minimum=Some(read_activation_checkpoint(flags.next().ok_or(Error::Invalid("missing activation checkpoint file"))?)?),
                #[cfg(all(unix,feature="server-pq"))]
                "--pitr-archive-dir"=>pitr_dir=Some(flags.next().ok_or(Error::Invalid("missing PITR archive directory"))?),
                #[cfg(all(unix,feature="server-pq"))]
                "--pitr-key-file"=>{let path=flags.next().ok_or(Error::Invalid("missing PITR archive key"))?;private_operator_file(path)?;pitr_key=Some(key_file(path)?);},
                #[cfg(all(unix,feature="server-pq"))]
                "--pitr-minimum-file"=>pitr_minimum=Some(atomdb::pitr::PitrCheckpoint::from_bytes(&read_bounded(flags.next().ok_or(Error::Invalid("missing PITR minimum checkpoint"))?,atomdb::pitr::PITR_CHECKPOINT_BYTES)?)?),
                #[cfg(all(unix,feature="server-pq"))]
                "--pitr-checkpoint-stdin"=>pitr_control=true,
                #[cfg(all(unix,feature="server-pq"))]
                "--replica-pull"=>{
                    if replica_pull.is_some(){return Err(Error::Invalid("duplicate replica pull configuration"));}
                    let account=flags.next().ok_or(Error::Invalid("replica pull needs authorized account"))?.clone();
                    let spool_directory=std::path::PathBuf::from(flags.next().ok_or(Error::Invalid("replica pull needs private spool directory"))?);
                    let max_bundle_bytes=flags.next().ok_or(Error::Invalid("replica pull needs max bytes"))?.parse::<u64>().map_err(|_|Error::Invalid("invalid replica pull budget"))?;
                    replica_pull=Some(server::ReplicaPullOptions{account,spool_directory,max_bundle_bytes});
                },
                "--rel-journal"=>rel_journal=true,
                #[cfg(unix)]
                "--managed-key-file"=>{
                    let path=flags.next().ok_or(Error::Invalid("missing management key file"))?;
                    private_operator_file(path)?;managed_key=Some(key_file(path)?);
                },
                #[cfg(unix)]
                "--managed-minimum-checkpoint-file"=>{
                    let path=flags.next().ok_or(Error::Invalid("missing managed minimum checkpoint file"))?;
                    managed_minimum=Some(atomdb::managed_rotation::ManagedCheckpoint::from_bytes(&read_bounded(path,24)?)?);
                },
                #[cfg(all(unix,feature="server-pq"))]
                "--data-key-rotation-stdin"=>dek_control=true,
                "--session-idle-ms"=>session_idle_timeout=Some(Duration::from_millis(flags.next().ok_or(Error::Invalid("missing session idle timeout"))?.parse::<u64>().map_err(|_|Error::Invalid("invalid session idle timeout"))?)),
                "--query-timeout-ms"=>options.query_timeout=Duration::from_millis(flags.next().ok_or(Error::Invalid("missing query timeout"))?.parse::<u64>().map_err(|_|Error::Invalid("invalid query timeout"))?),
                "--max-query-work"=>options.max_query_work=flags.next().ok_or(Error::Invalid("missing query work budget"))?.parse::<u64>().map_err(|_|Error::Invalid("invalid query work budget"))?,
                "--db-key-file"=>{
                    let path=flags.next().ok_or(Error::Invalid("missing database key file"))?;
                    db_key=Some(key_file(path)?);
                    #[cfg(unix)] {db_key_path=Some(path.clone());}
                },
                _=>return Err(Error::Invalid("unknown server option")),
            }}
            if rel_journal&&!relational{return Err(Error::Invalid("--rel-journal requires serve-rel"));}
            #[cfg(all(unix,feature="server-pq"))]
            if partition_topology.is_some()&&(relational||!strict_server||!options.require_owner_keys){
                return Err(Error::Invalid("signed topology requires raw serve, strict PQ certificates and owner-key authentication"));
            }
            #[cfg(unix)]
            if managed_key.is_some()&&!relational||managed_minimum.is_some()&&managed_key.is_none(){return Err(Error::Invalid("managed database requires serve-rel and management key"));}
            #[cfg(all(unix,feature="server-pq"))]
            if dek_control&&(managed_key.is_none()||!options.require_owner_keys||!strict_server){
                return Err(Error::Invalid("live DEK operator control requires managed relational, strict owner keys and strict PQ certificates"));
            }
            #[cfg(feature="server-pq")]
            if account_control&&!options.require_owner_keys{return Err(Error::Invalid("--account-reload-stdin requires --require-owner-keys"));}
            #[cfg(feature="server-pq")]
            let tls=match (relational,strict_server){
                (true,true)=>server::tls_config_relational_strict_pq(arg(a,5)?,arg(a,6)?)?,
                (false,true)=>server::tls_config_strict_pq(arg(a,5)?,arg(a,6)?)?,
                (true,false)=>server::tls_config_relational(arg(a,5)?,arg(a,6)?)?,
                (false,false)=>server::tls_config(arg(a,5)?,arg(a,6)?)?,
            };
            #[cfg(not(feature="server-pq"))]
            let tls=if relational{server::tls_config_relational(arg(a,5)?,arg(a,6)?)?}else{server::tls_config(arg(a,5)?,arg(a,6)?)?};
            #[cfg(feature="server-pq")]
            let profile=if strict_server{atomdb::pq_tls_policy::PROFILE}else{server::TLS_SECURITY_PROFILE};
            #[cfg(not(feature="server-pq"))]
            let profile=server::TLS_SECURITY_PROFILE;
            #[cfg(all(unix,feature="server-pq"))]
            {
                if activation_dir.is_some()!=activation_key.is_some()||activation_minimum.is_some()&&activation_dir.is_none(){
                    return Err(Error::Invalid("activation directory and independent key required; minimum optional"));
                }
                if activation_dir.is_some()&&!options.require_owner_keys{
                    return Err(Error::Invalid("durable activation requires strict owner keys"));
                }
                if activation_key.as_ref().is_some_and(|a|db_key.as_ref().is_some_and(|b|**a==**b)||managed_key.as_ref().is_some_and(|b|**a==**b)){
                    return Err(Error::Invalid("activation key must be distinct from database and managed DEK keys"));
                }
            }
            #[cfg(all(unix,feature="server-pq"))]
            {
                let requested=pitr_dir.is_some()||pitr_key.is_some()||pitr_minimum.is_some()||pitr_control||replica_pull.is_some();
                if requested&&(!relational||!rel_journal||pitr_dir.is_none()||pitr_key.is_none()||pitr_minimum.is_none()||
                    !options.require_owner_keys||!strict_server||managed_key.is_some()||dek_control){
                    return Err(Error::Invalid("PITR requires journaled relational server, archive/key/minimum, strict PQ owner authentication; managed DEK not combined"));
                }
                if let Some(key)=pitr_key.as_ref(){
                    if db_key.as_ref().is_some_and(|k|**k==**key)||activation_key.as_ref().is_some_and(|k|**k==**key){
                        return Err(Error::Invalid("PITR archive key must be independent of database/activation keys"));
                    }
                    private_operator_file(arg(a,3)?)?;
                    if let Some(path)=&db_key_path{private_operator_file(path)?;}
                }
            }
            #[cfg(unix)]
            let mut manager=if let Some(key)=managed_key{
                private_operator_file(arg(a,3)?)?;if let Some(p)=&db_key_path{private_operator_file(p)?;}
                Some(atomdb::managed_rotation::ManagedRelDb::open_with_checkpoint(Path::new(dbfile),&pw,db_key.as_ref().map(|k|&**k),&key,managed_minimum)?)
            }else{None};
            #[allow(unused_mut)]
            let mut server=if relational{
                #[cfg(unix)]
                let managed=manager.as_ref().map(|m|m.shared());
                #[cfg(not(unix))]
                let managed:Option<SharedRelDb>=None;
                let db=if let Some(db)=managed{db}else{
                    let open_native=||if rel_journal{
                        RelDb::open_encrypted_journaled(Path::new(dbfile),&pw,db_key.as_ref().map(|k|&**k))
                    }else{RelDb::open_encrypted(Path::new(dbfile),&pw,db_key.as_ref().map(|k|&**k))};
                    #[cfg(all(unix,feature="server-pq"))]
                    if let (Some(dir),Some(key),Some(minimum))=(pitr_dir,pitr_key,pitr_minimum){
                        let native=atomdb::pitr::open_relational_database(Path::new(dbfile),&pw,db_key.as_ref().map(|k|&**k),dir,&key,Some(minimum))?;
                        let shared=SharedRelDb::new(native)?;
                        pitr_shared=Some((shared.clone(),std::fs::canonicalize(dir)?));
                        shared
                    }else{SharedRelDb::new(open_native()?)?}
                    #[cfg(not(all(unix,feature="server-pq")))]
                    SharedRelDb::new(open_native()?)?
                };
                #[cfg(all(unix,feature="server-pq"))]
                if let Some(pull)=replica_pull{
                    Server::bind_relational_replica(addr,db,users,arg(a,5)?,arg(a,6)?,audit,options,pull)?
                }else{Server::bind_relational(addr,db,users,tls,audit,options)?}
                #[cfg(not(all(unix,feature="server-pq")))]
                Server::bind_relational(addr,db,users,tls,audit,options)?
            }else{
                #[cfg(all(unix,feature="server-pq"))]
                if let Some(topology)=partition_topology{
                    Server::bind_partition(addr,Path::new(dbfile),&pw,db_key.as_ref().map(|k|&**k),&topology,users,arg(a,5)?,arg(a,6)?,audit,options)?
                }else{
                    let db=SharedDb::new(Db::open_encrypted(Path::new(dbfile),&pw,db_key.as_ref().map(|k|&**k))?)?;
                    Server::bind(addr,db,users,tls,audit,options)?
                }
                #[cfg(not(all(unix,feature="server-pq")))]
                {
                    let db=SharedDb::new(Db::open_encrypted(Path::new(dbfile),&pw,db_key.as_ref().map(|k|&**k))?)?;
                    Server::bind(addr,db,users,tls,audit,options)?
                }
            };drop(pw);drop(db_key);
            #[cfg(all(unix,feature="server-pq"))]
            let activation=if let (Some(dir),Some(key))=(activation_dir,activation_key){
                Some(server.enable_durable_account_activation(dir,&key,activation_minimum)?)
            }else{None};
            // Validate account control before announcing listener.
            #[cfg(feature="server-pq")]
            let mut account_handle=if account_control{Some(server.account_reload_handle()?)}else{None};
            if let Some(timeout)=session_idle_timeout{server.set_relational_idle_timeout(timeout)?;}
            println!("ATOM DB TLS server listening at {} ({}, authentication required)",server.local_addr()?,profile);
            #[cfg(all(unix,feature="server-pq"))]
            if let Some(cp)=activation{println!("AUTH3-ACTIVATION READY epoch={} fingerprint={}",cp.epoch,fingerprint_text(cp.fingerprint));}
            #[cfg(feature="server-pq")]
            if let Some(handle)=&account_handle{
                let status=handle.status()?;
                println!("AUTH3-CONTROL READY epoch={} fingerprint={}",status.epoch,fingerprint_text(status.fingerprint));
            }
            #[cfg(all(unix,feature="server-pq"))]
            if dek_control{
                let m=manager.take().ok_or(Error::Invalid("missing managed owner"))?;
                println!("DEK-CONTROL READY epoch={}",m.checkpoint().epoch);
                let accounts=account_handle.take();
                std::thread::Builder::new().name("atomdb-local-managed-control".into()).spawn(move||{
                    if let Err(e)=managed_control_loop(m,accounts){eprintln!("DEK-CONTROL stopped: {e}");}
                })?;
            }
            #[cfg(all(unix,feature="server-pq"))]
            if let Some((shared,archive_dir))=pitr_shared{
                println!("PITR READY generation={}",shared.pitr_checkpoint()?.generation);
                if pitr_control{
                    let accounts=account_handle.take();
                    std::thread::Builder::new().name("atomdb-local-pitr-control".into()).spawn(move||{
                        if let Err(e)=pitr_control_loop(shared,archive_dir,accounts){eprintln!("PITR-CONTROL stopped: {e}");}
                    })?;
                }
            }
            #[cfg(feature="server-pq")]
            if let Some(handle)=account_handle{
                std::thread::Builder::new().name("atomdb-local-account-control".into()).spawn(move||{
                    if let Err(e)=account_control_loop(handle){eprintln!("AUTH3-CONTROL stopped: {e}");}
                })?;
            }
            std::io::stdout().flush()?;

            server.serve(Arc::new(AtomicBool::new(false)))?;
        }
        #[cfg(all(unix,feature="server-pq"))]
        "client-pitr-pull"=>{
            if a.len()!=13||!strict_client{return Err(Error::Invalid("client-pitr-pull requires --strict-pq-certs --key-login DB_ID PRIVATE_DER; ADDR HOST CA USER PASSWORD_FILE LEAF_BLAKE2B512_HEX PREVIOUS_OR_- TARGET_CHECKPOINT REPLICA ARCHIVE_KEY_FILE MAX_BYTES"));}
            let (database,signer)=login.as_ref().ok_or(Error::Invalid("replica pull requires AUTH3 key login"))?;
            let addr=arg(a,2)?.parse::<SocketAddr>().map_err(|_|Error::Invalid("invalid server address"))?;
            let after=if arg(a,8)?=="-"{None}else{Some(atomdb::pitr::PitrCheckpoint::from_bytes(&read_bounded(arg(a,8)?,atomdb::pitr::PITR_CHECKPOINT_BYTES)?)?)};
            let target=atomdb::pitr::PitrCheckpoint::from_bytes(&read_bounded(arg(a,9)?,atomdb::pitr::PITR_CHECKPOINT_BYTES)?)?;
            let max=arg(a,12)?.parse::<u64>().map_err(|_|Error::Invalid("replica pull byte budget"))?;
            private_operator_file(arg(a,11)?)?;
            let archive_key=key_file(arg(a,11)?)?;
            let client=server::ReplicaClient::connect(addr,arg(a,3)?,arg(a,4)?,Duration::from_secs(60),topology_hex(arg(a,7)?)?,arg(a,5)?,&password(arg(a,6)?)?,*database,signer)?;
            let report=client.pull(arg(a,10)?,&archive_key,after,target,max)?;
            println!("replica_pull_verified=true generation={} segments={} bytes={}",report.target.generation,report.segments,report.bundle_bytes);
        }
        #[cfg(all(unix,feature="server-pq"))]
        "client-pitr-follow"=>{
            if a.len()!=17||!strict_client{return Err(Error::Invalid("client-pitr-follow requires --strict-pq-certs --key-login DB_ID PRIVATE_DER; ADDR HOST CA USER PW_FILE LEAF_BLAKE2B512_HEX POLICY_HEX AUTHORITY_PUBLIC TRUSTED_FLOOR MANIFEST_DIR REPLICA ARCHIVE_KEY_FILE MAX_BYTES POLL_SECONDS MAX_POLLS"));}
            let (database,signer)=login.as_ref().ok_or(Error::Invalid("replica follower requires AUTH3 key login"))?;
            let addr=arg(a,2)?.parse::<SocketAddr>().map_err(|_|Error::Invalid("invalid server address"))?;
            let leaf=topology_hex(arg(a,7)?)?;
            let authority=read_bounded(arg(a,9)?,atomdb::pq_identity::PUBLIC_KEY_BYTES)?;
            if authority==signer.public_key()?.as_slice(){return Err(Error::Invalid("replica authority must differ from AUTH3 login key"));}
            let floor=atomdb::pitr::PitrCheckpoint::from_bytes(&read_bounded(arg(a,10)?,atomdb::pitr::PITR_CHECKPOINT_BYTES)?)?;
            if floor.database_identity!=*database{return Err(Error::Invalid("replica trusted floor differs from AUTH3 database identity"));}
            let policy=server::ReplicaFollowPolicy::new(topology_hex(arg(a,8)?)?,&authority,floor)?;
            let max=arg(a,14)?.parse::<u64>().map_err(|_|Error::Invalid("replica follower byte budget"))?;
            let seconds=arg(a,15)?.parse::<u64>().map_err(|_|Error::Invalid("replica follower poll interval"))?;
            let max_polls=arg(a,16)?.parse::<u64>().map_err(|_|Error::Invalid("replica follower poll count"))?;
            if !(1..=3600).contains(&seconds)||max_polls>1_000_000||!(256..=atomdb::pitr::MAX_BUNDLE_BYTES).contains(&max){
                return Err(Error::Invalid("replica follower poll or byte budget"));
            }
            private_operator_file(arg(a,13)?)?;
            let key=key_file(arg(a,13)?)?;
            let secret=password(arg(a,6)?)?;
            let mut follower=server::ReplicaFollower::open(arg(a,12)?,arg(a,11)?,&key,policy)?;
            println!("replica_follow_ready=true generation={}",follower.head().generation);std::io::stdout().flush()?;
            let mut polls=0u64;let mut retries=0u8;
            loop{
                polls=polls.checked_add(1).ok_or(Error::Invalid("replica poll count overflow"))?;
                match follower.step(max,||server::ReplicaClient::connect(addr,arg(a,3)?,arg(a,4)?,Duration::from_secs(60),leaf,arg(a,5)?,&secret,*database,signer)){
                    Ok(server::ReplicaFollowStep::Idle{..})=>retries=0,
                    Ok(server::ReplicaFollowStep::Applied(report))=>{
                        retries=0;println!("replica_follow_applied=true generation={} segments={} bytes={}",report.target.generation,report.segments,report.bundle_bytes);
                        std::io::stdout().flush()?;
                    }
                    Err(error) if server::retryable_replica_follow_error(&error)&&retries<3=>{
                        retries+=1;println!("replica_follow_retry={} last_verified_generation={}",retries,follower.head().generation);
                        std::io::stdout().flush()?;
                    }
                    Err(error)=>return Err(error),
                }
                if max_polls!=0&&polls>=max_polls{
                    if retries!=0{return Err(Error::Invalid("replica follower poll limit reached after a transient failure"));}
                    println!("replica_follow_stopped=true last_verified_generation={}",follower.head().generation);break;
                }
                std::thread::sleep(Duration::from_secs(seconds));
            }
        }
        #[cfg(all(unix,feature="server-pq"))]
        "client-pitr-authority"=>{
            if a.len()!=17||!strict_client{return Err(Error::Invalid("client-pitr-authority requires --strict-pq-certs --key-login DB_ID LOGIN_PRIVATE_DER; ADDR HOST CA USER PW_FILE LEAF_BLAKE2B512_HEX POLICY_HEX AUTHORITY_PRIVATE_DER TRUSTED_FLOOR MANIFEST_DIR AUTHORITY_ARCHIVE ARCHIVE_KEY_FILE MAX_BYTES POLL_SECONDS MAX_POLLS"));}
            let (database,login_signer)=login.as_ref().ok_or(Error::Invalid("replica authority requires AUTH3 key login"))?;
            let addr=arg(a,2)?.parse::<SocketAddr>().map_err(|_|Error::Invalid("invalid server address"))?;
            let leaf=topology_hex(arg(a,7)?)?;
            private_operator_file(arg(a,9)?)?;
            let authority=load_signer(arg(a,9)?)?;
            if authority.public_key()?==login_signer.public_key()?{return Err(Error::Invalid("replica authority must differ from AUTH3 login key"));}
            let floor=atomdb::pitr::PitrCheckpoint::from_bytes(&read_bounded(arg(a,10)?,atomdb::pitr::PITR_CHECKPOINT_BYTES)?)?;
            if floor.database_identity!=*database{return Err(Error::Invalid("replica authority floor differs from AUTH3 database identity"));}
            let max=arg(a,14)?.parse::<u64>().map_err(|_|Error::Invalid("replica authority byte budget"))?;
            let seconds=arg(a,15)?.parse::<u64>().map_err(|_|Error::Invalid("replica authority poll interval"))?;
            let max_polls=arg(a,16)?.parse::<u64>().map_err(|_|Error::Invalid("replica authority poll count"))?;
            // Discovery authenticates each time (unlike an idle follower).
            // Default server AUTH3 rate window is 5 attempts/60 seconds.
            if !(15..=3600).contains(&seconds)||max_polls>1_000_000||!(256..=atomdb::pitr::MAX_BUNDLE_BYTES).contains(&max){
                return Err(Error::Invalid("replica authority poll or byte budget"));
            }
            private_operator_file(arg(a,13)?)?;
            let key=key_file(arg(a,13)?)?;
            let secret=password(arg(a,6)?)?;
            let mut authority=server::ReplicaAuthority::open(arg(a,12)?,arg(a,11)?,&key,authority,login_signer.public_key()?,topology_hex(arg(a,8)?)?,floor)?;
            println!("replica_authority_ready=true generation={}",authority.last_signed().generation);std::io::stdout().flush()?;
            let mut polls=0u64;let mut retries=0u8;
            loop{
                polls=polls.checked_add(1).ok_or(Error::Invalid("replica authority poll count overflow"))?;
                match authority.step(max,||server::ReplicaClient::connect(addr,arg(a,3)?,arg(a,4)?,Duration::from_secs(60),leaf,arg(a,5)?,&secret,*database,login_signer)){
                    Ok(server::ReplicaAuthorityStep::Idle{..})=>retries=0,
                    Ok(server::ReplicaAuthorityStep::Published{target,imported})=>{
                        retries=0;println!("replica_authority_published=true generation={} imported={}",target.generation,imported);
                        std::io::stdout().flush()?;
                    }
                    Err(error) if server::retryable_replica_follow_error(&error)&&retries<3=>{
                        retries+=1;println!("replica_authority_retry={} last_signed_generation={}",retries,authority.last_signed().generation);
                        std::io::stdout().flush()?;
                    }
                    Err(error)=>return Err(error),
                }
                if max_polls!=0&&polls>=max_polls{
                    if retries!=0{return Err(Error::Invalid("replica authority poll limit reached after a transient failure"));}
                    println!("replica_authority_stopped=true last_signed_generation={}",authority.last_signed().generation);break;
                }
                std::thread::sleep(Duration::from_secs(seconds));
            }
        }
        "client-sql"=>{
            let addr=arg(a,2)?.parse::<SocketAddr>().map_err(|_|Error::Invalid("invalid server address"))?;
            let secret=password(arg(a,6)?)?;
            let sql=String::from_utf8(read_bounded(arg(a,7)?,1024*1024)?).map_err(|_|Error::Invalid("SQL must be UTF-8"))?;
            if a.len()>1032{return Err(Error::Invalid("too many parameters"));}
            let mut params=Vec::new();let mut budget=sql.len();
            for p in &a[8..]{
                let v=if p=="null"{Value::Null}else{
                    let (ty,x)=p.split_once(':').ok_or(Error::Invalid("typed parameter expected"))?;
                    match ty{
                        "i64"=>Value::Integer(x.parse().map_err(|_|Error::Invalid("invalid i64"))?),
                        "u64"=>Value::Unsigned(x.parse().map_err(|_|Error::Invalid("invalid u64"))?),
                        "real"=>Value::Real(x.parse().map_err(|_|Error::Invalid("invalid real"))?),
                        "bool"=>Value::Boolean(x.parse().map_err(|_|Error::Invalid("invalid bool"))?),
                        "uuid"=>Value::Uuid(atomdb::relational::parse_uuid(x)?),
                        "decimal"=>Value::Decimal(atomdb::relational::Decimal::parse(x)?),
                        "date"=>Value::Date(atomdb::relational::Date::parse(x)?),
                        "time"=>Value::Time(atomdb::relational::Time::parse(x)?),
                        "timestamp"=>Value::Timestamp(atomdb::relational::Timestamp::parse(x)?),
                        "json"=>Value::Json(atomdb::relational::Json::parse(x)?),
                        "text-file"|"blob-file"=>{
                            let b=read_bounded(x,(16*1024*1024usize).saturating_sub(budget))?;
                            budget+=b.len();
                            if ty=="text-file"{Value::Text(String::from_utf8(b).map_err(|_|Error::Invalid("text must be UTF-8"))?)}else{Value::Blob(b)}
                        }
                        _=>return Err(Error::Invalid("unknown parameter type")),
                    }
                };params.push(v);
            }
            #[cfg(feature="server-pq")]
            let mut client=if strict_client{server::RelClient::connect_with_pq_cert(addr,arg(a,3)?,arg(a,4)?,Duration::from_secs(10))?}else{server::RelClient::connect(addr,arg(a,3)?,arg(a,4)?,Duration::from_secs(10))?};
            #[cfg(not(feature="server-pq"))]
            let mut client=server::RelClient::connect(addr,arg(a,3)?,arg(a,4)?,Duration::from_secs(10))?;
            #[cfg(feature="server-pq")]
            if let Some((id,key))=&login{require_reply(client.authenticate_with_key(arg(a,5)?,&secret,*id,key)?)?;}else{require_reply(client.authenticate(arg(a,5)?,&secret)?)?;}
            #[cfg(not(feature="server-pq"))]
            require_reply(client.authenticate(arg(a,5)?,&secret)?)?;
            drop(secret);
            let status=client.execute(&sql,&params,1000,4*1024*1024,|event|{println!("{event:?}");Ok(true)})?;
            require_reply(server::Reply{status,data:vec![]})?;println!("statement completed");
            require_reply(client.quit()?)?;
        }
        "client-get"|"client-put"|"client-delete"|"client-check"=>{
            let cmd=arg(a,1)?;let addr=arg(a,2)?.parse::<SocketAddr>().map_err(|_|Error::Invalid("invalid server address"))?;
            let hostname=arg(a,3)?;let ca=arg(a,4)?;let user=arg(a,5)?;let secret=password(arg(a,6)?)?;
            #[cfg(feature="server-pq")]
            let mut client=if strict_client{server::Client::connect_with_pq_cert(addr,hostname,ca,Duration::from_secs(10))?}else{server::Client::connect(addr,hostname,ca,Duration::from_secs(10))?};
            #[cfg(not(feature="server-pq"))]
            let mut client=server::Client::connect(addr,hostname,ca,Duration::from_secs(10))?;
            #[cfg(feature="server-pq")]
            if let Some((id,key))=&login{require_reply(client.authenticate_with_key(user,&secret,*id,key)?)?;}else{require_reply(client.authenticate(user,&secret)?)?;}
            #[cfg(not(feature="server-pq"))]
            require_reply(client.authenticate(user,&secret)?)?;
            drop(secret);
            let key=||arg(a,7)?.parse::<u64>().map_err(|_|Error::Invalid("invalid record ID"));
            match cmd{
                "client-get"=>{
                    let bytes=Zeroizing::new(require_reply(client.get(key()?)?)?);let out=std::io::stdout();let mut out=out.lock();
                    for x in bytes.iter(){write!(out,"{x:02x}")?;}writeln!(out)?;
                }
                "client-put"=>{
                    let mut bytes=Zeroizing::new(Vec::new());File::open(arg(a,8)?)?.take(16*1024*1024+1).read_to_end(&mut *bytes)?;
                    if bytes.len()>16*1024*1024{return Err(Error::Invalid("value file exceeds 16 MiB"));}
                    require_reply(client.put(key()?,&bytes)?)?;println!("committed");
                }
                "client-delete"=>{require_reply(client.delete(key()?)?)?;println!("deleted");}
                _=>{
                    let r=require_reply(client.check()?)?;
                    let count=u64::from_le_bytes(r.as_slice().try_into().map_err(|_|Error::Invalid("invalid check response length"))?);
                    println!("verified_records={count}");
                }
            }
            require_reply(client.quit()?)?;
        }
        "help"|"--help"=>println!(concat!("ATOM DB ",env!("CARGO_PKG_VERSION")," experimental raw/relational TLS server\nusers-create NEW_USERS_FILE USER ROLE PASSWORD_FILE [USER ROLE PASSWORD_FILE ...]\nserve DB.atomdb DB_PASSWORD_FILE USERS_FILE TLS_CERT_PEM TLS_KEY_PEM AUDIT_FILE [LISTEN_ADDR] [--allow-remote] [--db-key-file KEY_FILE]\nclient-get ADDR HOSTNAME CA_FILE USER PASSWORD_FILE KEY\nclient-put ADDR HOSTNAME CA_FILE USER PASSWORD_FILE KEY VALUE_FILE\nclient-delete ADDR HOSTNAME CA_FILE USER PASSWORD_FILE KEY\nclient-check ADDR HOSTNAME CA_FILE USER PASSWORD_FILE\nusers-create-rel NEW_USERS_FILE USER ROLE TABLES_CSV PASSWORD_FILE [USER ROLE TABLES_CSV PASSWORD_FILE ...]\nserve-rel same arguments as serve [--rel-journal Unix-only opt-in] [--managed-key-file MANAGEMENT_KEY_FILE] [--managed-minimum-checkpoint-file TRUSTED_CHECKPOINT] (DIR instead of DB.atomdb; managed mode always journaled). Strict PQ managed operator: --data-key-rotation-stdin --require-owner-keys --strict-pq-certs (Unix only).\nUnix strict PQ signed raw topology: topology-sign PRIVATE_DER CLUSTER_HEX EPOCH ASSIGNMENTS_TEXT NEW_SIGNED_FILE; topology-enroll/topology-inspect DB PASSWORD_FILE SIGNED_TOPOLOGY PUBLIC_KEY CLUSTER EPOCH DIGEST [DB_KEY_FILE]; serve --partition-topology SIGNED_FILE PUBLIC_KEY CLUSTER EPOCH DIGEST --require-owner-keys --strict-pq-certs.\nUnix strict PQ relational PITR: --rel-journal --pitr-archive-dir DIR --pitr-key-file KEY --pitr-minimum-file TRUSTED_CHECKPOINT --require-owner-keys --strict-pq-certs [--pitr-checkpoint-stdin]; local pitr-status, pitr-checkpoint<TAB>NEW_FILE, pitr-checkpoint-at<TAB>GENERATION<TAB>NEW_FILE or pitr-export-bundle<TAB>PREVIOUS_OR_-<TAB>TARGET_CHECKPOINT<TAB>NEW_BUNDLE<TAB>MAX_BYTES; managed DEK combination unavailable.\nOpt-in remote pull: server adds --replica-pull AUTH3_ADMIN PRIVATE_EMPTY_SPOOL MAX_BYTES. Client: --strict-pq-certs --key-login DB_ID PRIVATE_DER client-pitr-pull ADDR HOST CA USER PW_FILE LEAF_BLAKE2B512_HEX PREVIOUS_OR_- TARGET_CHECKPOINT REPLICA ARCHIVE_KEY_FILE MAX_BYTES.\nIndependent checkpoint authority: pitr-sign-target AUTHORITY_PRIVATE_DER POLICY_HEX TRUSTED_CHECKPOINT PRIVATE_MANIFEST_DIR. Already enrolled follower: --strict-pq-certs --key-login DB_ID PRIVATE_DER client-pitr-follow ADDR HOST CA USER PW_FILE LEAF_BLAKE2B512_HEX POLICY_HEX AUTHORITY_PUBLIC TRUSTED_FLOOR MANIFEST_DIR REPLICA ARCHIVE_KEY_FILE MAX_BYTES POLL_SECONDS MAX_POLLS (0 means continuous).\nIndependent automatic authority: --strict-pq-certs --key-login DB_ID LOGIN_PRIVATE_DER client-pitr-authority ADDR HOST CA USER PW_FILE LEAF_BLAKE2B512_HEX POLICY_HEX AUTHORITY_PRIVATE_DER TRUSTED_FLOOR MANIFEST_DIR AUTHORITY_ARCHIVE ARCHIVE_KEY_FILE MAX_BYTES POLL_SECONDS MAX_POLLS (15..3600 seconds, 0 polls continuous; already enrolled verification archive required).\nclient-sql ADDR HOSTNAME CA_FILE USER PASSWORD_FILE SQL_FILE [null|i64:N|u64:N|real:N|bool:true|uuid:VALUE|decimal:VALUE|date:VALUE|time:VALUE|timestamp:VALUE|text-file:PATH|blob-file:PATH ...]\nDefault 127.0.0.1:7040. Roles readonly/writer/admin. No anonymous access.\nserver-pq only: identity-raw/identity-rel DB PASSWORD_FILE [DB_KEY_FILE]; key-public PRIVATE_DER NEW_PUBLIC_FILE; users-create-key NEW_FILE DB_ID USER ROLE PW_FILE PUB_FILE [...]; users-create-rel-key NEW_FILE DB_ID USER ROLE TABLES_CSV PW_FILE PUB_FILE [...]; serve/serve-rel --require-owner-keys; prefix --key-login DB_ID PRIVATE_DER before any client command. Unix durable account activation: account-activation-init NEW_DIR USERS_FILE MANAGEMENT_KEY_FILE NEW_CHECKPOINT_FILE; account-activation-inspect DIR MANAGEMENT_KEY_FILE NEW_CHECKPOINT_FILE [TRUSTED_MINIMUM]; serve flags --account-activation-dir DIR --account-activation-key-file FILE [--account-activation-minimum-file CHECKPOINT] --require-owner-keys. Trusted stdin checkpoint<TAB>NEW_FILE. Strict PQ certificate policy: serve/serve-rel [LISTEN_ADDR] --strict-pq-certs; client prefix --strict-pq-certs before optional --key-login.")),
        _=>return Err(Error::Invalid("unknown server command")),
    }
    Ok(())
}
fn main(){
    let args:Vec<String>=std::env::args().collect();
    if args.len()==2 && matches!(args[1].as_str(), "--version" | "-V" | "version") { println!("ATOM DB server {}",env!("CARGO_PKG_VERSION")); return; }
    let result=atomdb::process_hardening::apply_from_environment().and_then(|status|{
        if let Some(s)=status{eprintln!("ATOM DB hardening: core protection active, memory_locked={}",s.memory_locked);}
        main_run(&args)
    });
    if let Err(e)=result{eprintln!("ATOM DB server: {e}");std::process::exit(1);}
}
