//! Executable two-shard application example. Configuration is provided as
//! eight-line, operator-controlled text files; credentials/key data are read
//! from independently protected files, never embedded in source or args.
#[cfg(feature="server-pq")]
mod example{
    use atomdb::{distributed::{Router,ShardCredentials,ShardMap,ShardSpec,Health},pq_identity::OwnerSigningKey,topology::{VerifiedTopology,MAX_TOPOLOGY_BYTES}};
    use std::{error::Error,fs::File,io::{self,Read,Write},path::{Path,PathBuf},time::Duration};
    use zeroize::Zeroizing;
    type Result<T>=std::result::Result<T,Box<dyn Error>>;
    fn err(message:&'static str)->Box<dyn Error>{io::Error::other(message).into()}

    fn read(path:&Path,max:usize,secret:bool)->Result<Vec<u8>>{
        // The config and credential paths are trusted operator inputs. Still
        // reject symlinks/non-files, check Unix secret perms and bound reads.
        let meta=std::fs::symlink_metadata(path)?;
        if !meta.is_file()||meta.len()>max as u64{return Err(err("invalid or oversized input file"));}
        #[cfg(unix)]
        if secret{
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode()&0o077!=0{return Err(err("credential file must not be group/world accessible"));}
        }
        #[cfg(not(unix))]
        let _=secret; // Operator must enforce platform ACLs.
        let mut data=Zeroizing::new(Vec::new());
        File::open(path)?.take(max as u64+1).read_to_end(&mut data)?;
        if data.len()>max{return Err(err("input over limit"));}
        Ok(std::mem::take(&mut *data))
    }
    fn fixed_hex<const N:usize>(text:&str)->Result<[u8;N]>{
        if text.len()!=N*2||!text.bytes().all(|b|b.is_ascii_hexdigit()){return Err(err("invalid database ID or certificate digest hex length"));}
        let mut data=[0;N];
        for(i,x)in data.iter_mut().enumerate(){*x=u8::from_str_radix(&text[i*2..i*2+2],16)?;}
        Ok(data)
    }
    fn load(path:&Path,first:u64,last:u64)->Result<(ShardSpec,ShardCredentials)>{
        let text=String::from_utf8(read(path,65_536,false)?)?;
        let lines=text.lines().collect::<Vec<_>>();
        if lines.len()!=8||lines.iter().any(|s|s.is_empty()){return Err(err("expected eight nonempty config lines"));}
        let id=fixed_hex::<16>(lines[0])?;
        let relative=|s:&str|->PathBuf{path.parent().unwrap_or_else(||Path::new(".")).join(s)};
        let ca=relative(lines[3]);
        let leaf_der_blake2b512=fixed_hex::<64>(lines[4])?;
        let mut password=Zeroizing::new(read(&relative(lines[6]),1024,true)?);
        let key=Zeroizing::new(read(&relative(lines[7]),16_384,true)?);
        let signer=OwnerSigningKey::from_pkcs8(&key)?;
        let cred=ShardCredentials::new(id,lines[5],std::mem::take(&mut *password),signer)?;
        let spec=ShardSpec{first,last,database_id:id,address:lines[1].parse()?,
            tls_hostname:lines[2].to_owned(),trusted_ca:ca,leaf_der_blake2b512};
        Ok((spec,cred))
    }
    pub fn run()->Result<()>{
        // SPLIT is inclusive last key for A. B covers SPLIT+1 through MAX.
        let raw_args=std::env::args_os().skip(1).collect::<Vec<_>>();
        let (args,verified)=if raw_args.first().is_some_and(|x|x=="--signed-topology"){
            if raw_args.len()<11{return Err(err("signed topology requires SIGNED_FILE PUBLIC_KEY CLUSTER EPOCH DIGEST before normal arguments"));}
            let signed=read(Path::new(&raw_args[1]),MAX_TOPOLOGY_BYTES,false)?;
            let public=read(Path::new(&raw_args[2]),16384,false)?;
            let cluster=fixed_hex::<32>(raw_args[3].to_str().ok_or_else(||err("invalid cluster"))?)?;
            let epoch=raw_args[4].to_str().ok_or_else(||err("invalid epoch"))?.parse()?;
            let digest=fixed_hex::<64>(raw_args[5].to_str().ok_or_else(||err("invalid digest"))?)?;
            (&raw_args[6..],Some(VerifiedTopology::verify(&signed,&public,cluster,epoch,digest)?))
        }else{(&raw_args[..],None)};
        if args.len()<5||args.len()>6{return Err(err("usage: distributed_client SPLIT A.conf B.conf get|put|delete|probe KEY [VALUE_FILE]"));}
        let split:u64=args[0].to_str().ok_or_else(||err("invalid split"))?.parse()?;
        let next=split.checked_add(1).ok_or_else(||err("split must be below u64::MAX"))?;
        let k:u64=args[4].to_str().ok_or_else(||err("invalid key"))?.parse()?;
        let (a,ac)=load(Path::new(&args[1]),0,split)?;
        let (b,bc)=load(Path::new(&args[2]),next,u64::MAX)?;
        let map=ShardMap::new(vec![a,b],1)?;
        let mut router=if let Some(topology)=verified{
            Router::new_with_topology(map,&topology,vec![ac,bc],2,Duration::from_secs(8))?
        }else{Router::new(map,vec![ac,bc],2,Duration::from_secs(8))?};
        match (args[3].to_str().ok_or_else(||err("invalid operation"))?,args.len()){
            ("get",5)=>{
                let data=router.get(k)?.ok_or_else(||err("record not found"))?;
                io::stdout().lock().write_all(&data)?;
            },
            ("put",6)=>{
                let value=Zeroizing::new(read(Path::new(&args[5]),16*1024*1024,false)?);
                router.put(k,&value)?;
                println!("committed to routed shard");
            },
            ("delete",5)=>println!("deleted={}",router.delete(k)?),
            ("probe",5)=>{
                let id=router.map().route(k).database_id;
                match router.probe(id)?{
                    Health::BoundaryPresent=>println!("healthy: boundary present"),
                    Health::BoundaryAbsent=>println!("healthy: boundary absent"),
                }
            },
            _=>return Err(err("invalid operation or argument count")),
        }
        Ok(())
    }
}
#[cfg(feature="server-pq")]
fn main(){
    if let Err(e)=example::run(){eprintln!("{e}");std::process::exit(1);}
}
#[cfg(not(feature="server-pq"))]
fn main(){
    eprintln!("distributed_client requires --features server-pq");std::process::exit(2);
}
