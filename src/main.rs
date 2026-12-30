use atomdb::{Db, Error};
#[cfg(unix)]
mod pitr_cli;
use std::{
    env,
    io::{self, Write},
    path::Path,
    time::Instant,
};
fn invalid(s: &'static str) -> Error {
    Error::Invalid(s)
}
fn num(s: Option<&String>) -> atomdb::Result<u64> {
    s.ok_or(invalid("missing number"))?
        .parse()
        .map_err(|_| invalid("expected unsigned integer"))
}
fn arg<'a>(a: &'a [String], i: usize) -> atomdb::Result<&'a str> {
    a.get(i)
        .map(String::as_str)
        .ok_or(invalid("missing argument"))
}
fn output(k: u64, b: &[u8]) -> atomdb::Result<()> {
    let stdout = io::stdout();
    let mut w = stdout.lock();
    write!(w, "{k}\t")?;
    for x in b {
        write!(w, "{x:02x}")?;
    }
    writeln!(w)?;
    Ok(())
}
fn bench(path: &str, n: u64, batch: u64, queries: u64) -> atomdb::Result<()> {
    if n == 0 || batch == 0 || queries == 0 || queries > 1_000_000 {
        return Err(invalid("positive records/batch, queries <= 1000000"));
    }
    let mut db = Db::create(path, 4096)?;
    let started = Instant::now();
    if batch == u64::MAX {
        let mut tx = db.transaction()?;
        tx.bulk_load_sorted((0..n).map(|k| {
            let mut val = [0u8; 64];
            val[..8].copy_from_slice(&k.to_le_bytes());
            Ok((k, val))
        }))?;
        tx.commit()?;
    } else {
        let mut key = 0;
        while key < n {
            let mut tx = db.transaction()?;
            let end = key.saturating_add(batch).min(n);
            while key < end {
                let mut val = [0u8; 64];
                val[..8].copy_from_slice(&key.to_le_bytes());
                tx.put(key, &val)?;
                key += 1;
            }
            tx.commit()?;
        }
    }
    let elapsed = started.elapsed().as_secs_f64();
    let stats = db.stats()?;
    drop(db);
    let opened = Instant::now();
    let mut db = Db::open(path)?;
    let reopen_us = opened.elapsed().as_micros();
    let mut state = 0x9e3779b97f4a7c15u64;
    let mut samples = Vec::with_capacity(queries as usize);
    for _ in 0..queries {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let k = state % n;
        let t = Instant::now();
        let v = db
            .get(k)?
            .ok_or(Error::Corrupt("benchmark missing record"))?;
        samples.push(t.elapsed().as_nanos());
        if v.len() != 64 || v[..8] != k.to_le_bytes() || v[8..].iter().any(|b| *b != 0) {
            return Err(Error::Corrupt("benchmark incorrect record"));
        }
    }
    samples.sort_unstable();
    let pct = |p: usize| samples[((samples.len() * p).div_ceil(100)).saturating_sub(1)];
    let cached = db.stats()?;
    let t = Instant::now();
    let mut key = 0u64;
    let verified = db.verify_each(|k, v| {
        if k != key || v.len() != 64 || v[..8] != k.to_le_bytes() || v[8..].iter().any(|x| *x != 0)
        {
            return Err(Error::Corrupt("full benchmark value mismatch"));
        }
        key += 1;
        Ok(())
    })?;
    if key != n || verified != n {
        return Err(Error::Corrupt("full benchmark count mismatch"));
    }
    let scan_sec = t.elapsed().as_secs_f64();
    println!(
        "records={n}\nrecord_bytes=64\npage_size=4096\nbatch={batch}\nqueries={queries}\ninsert_seconds={elapsed:.6}\ninserts_per_second={:.2}\nlookup_p50_us={:.3}\nlookup_p95_us={:.3}\nlookup_p99_us={:.3}\nlookup_max_us={:.3}\nreopen_us={reopen_us}\nverified_records={verified}\nverify_scan_seconds={scan_sec:.6}\ncommitted_bytes={}\nfile_bytes={}\ncommits={}\ncache_hits={}\ncache_misses={}\ncached_pages={}\n",
        n as f64 / elapsed,
        pct(50) as f64 / 1000.,
        pct(95) as f64 / 1000.,
        pct(99) as f64 / 1000.,
        *samples.last().unwrap() as f64 / 1000.,
        stats.committed_bytes,
        stats.file_bytes,
        stats.generation,
        cached.cache_hits,
        cached.cache_misses,
        cached.cached_pages
    );
    Ok(())
}
struct Secrets {
    password: zeroize::Zeroizing<Vec<u8>>,
    key: Option<zeroize::Zeroizing<[u8;32]>>,
}
impl Secrets {
    fn read(password_file:&str,key_file:Option<&str>)->atomdb::Result<Self>{
        use std::io::Read;
        use zeroize::Zeroizing;
        let mut password=Zeroizing::new(Vec::with_capacity(1025));
        std::fs::File::open(password_file)?.take(1025).read_to_end(&mut password)?;
        if password.is_empty()||password.len()>1024{return Err(invalid("password file must contain 1..1024 exact bytes"));}
        let key=if let Some(name)=key_file{
            let mut key=Zeroizing::new([0;32]);
            let mut f=std::fs::File::open(name)?;
            f.read_exact(&mut *key)?;
            let mut extra=Zeroizing::new([0u8;1]);
            if f.read(&mut *extra)?!=0{return Err(invalid("key file must contain exactly 32 bytes"));}
            Some(key)
        }else{None};
        Ok(Self{password,key})
    }
    fn key(&self)->Option<&[u8;32]>{self.key.as_ref().map(|k|&**k)}
}
fn run(a:&[String])->atomdb::Result<()>{
    if a.get(1).map(String::as_str)==Some("--encrypted"){
        let password=arg(a,2)?;
        let with_key=a.get(3).map(String::as_str)==Some("--key-file");
        let key=if with_key{Some(arg(a,4)?)}else{None};
        #[cfg(unix)]
        if a.get(if with_key{5}else{3}).is_some_and(|s|s.starts_with("managed-rel-")||s.starts_with("pitr-")||s.starts_with("rel-pitr-")){
            private_managed_secret(password)?;
            if let Some(p)=key{private_managed_secret(p)?;}
        }
        let secrets=Secrets::read(password,key)?;
        let mut shortened=vec![a[0].clone()];
        shortened.extend_from_slice(a.get(if with_key{5..}else{3..}).ok_or(invalid("missing encrypted command"))?);
        run_command(&shortened,Some(&secrets))
    }else{run_command(a,None)}
}
fn render_sql_event(out:&mut impl Write,ev:atomdb::sql::Event)->atomdb::Result<()>{
    use atomdb::relational::Value;
    use atomdb::sql::Event;
    match ev {
        Event::Columns(c) => writeln!(out, "{}", c.join("\t"))?,
        Event::Affected(n) => writeln!(out, "affected={n}")?,
        Event::Transaction(s) => writeln!(out, "transaction={s}")?,
        Event::Row(v) => {
            for (i, v) in v.into_iter().enumerate() {
                if i > 0 {
                    write!(out, "\t")?;
                }
                match v {
                    Value::Null => write!(out, "NULL")?,
                    Value::Integer(x) => write!(out, "{x}")?,
                    Value::Unsigned(x) => write!(out, "{x}")?,
                    Value::Real(x) => write!(out, "{x}")?,
                    Value::Boolean(x) => write!(out, "{x}")?,
                    Value::Text(s) => write!(
                        out,
                        "{}",
                        s.replace('\\', "\\\\")
                            .replace('\t', "\\t")
                            .replace('\n', "\\n")
                            .replace('\r', "\\r")
                    )?,
                    Value::Uuid(b)=>write!(out,"{}",atomdb::relational::format_uuid(&b))?,
                    Value::Decimal(d)=>write!(out,"{d}")?,
                    Value::Date(d)=>write!(out,"{d}")?,
                    Value::Time(d)=>write!(out,"{d}")?,
                    Value::Timestamp(d)=>write!(out,"{d}")?,
                    Value::Json(j)=>write!(out,"{j}")?,
                    Value::Blob(b) => {
                        write!(out, "0x")?;
                        for x in b {
                            write!(out, "{x:02x}")?;
                        }
                    }
                }
            }
            writeln!(out)?;
        }
    }
    Ok(())
}
#[cfg(unix)]
fn private_managed_secret(path:&str)->atomdb::Result<()>{
    use std::os::unix::fs::{MetadataExt,PermissionsExt};
    let m=std::fs::symlink_metadata(path)?;
    if !m.is_file()||m.file_type().is_symlink()||m.nlink()!=1||m.permissions().mode()&0o077!=0{
        return Err(invalid("managed secret must be a private regular single-link file"));
    }
    Ok(())
}
#[cfg(unix)]
fn managed_key_generate(path:&str)->atomdb::Result<()>{
    use std::os::unix::fs::OpenOptionsExt;
    let mut key=zeroize::Zeroizing::new([0u8;32]);
    getrandom::getrandom(&mut *key).map_err(|_|invalid("secure randomness unavailable"))?;
    let mut f=std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    f.write_all(&*key)?;f.sync_all()?;
    let parent=Path::new(path).parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::File::open(parent)?.sync_all()?;
    println!("created private management key file; retain independently from database credentials");
    Ok(())
}
#[cfg(unix)]
fn managed_command(a:&[String],live:&Secrets)->atomdb::Result<()>{
    use atomdb::managed_rotation::ManagedRelDb;
    use std::io::Read;
    use zeroize::Zeroizing;
    let cmd=arg(a,1)?;let dir=arg(a,2)?;
    let key_path=arg(a,3)?;private_managed_secret(key_path)?;
    let mut management=Zeroizing::new([0u8;32]);
    let mut f=std::fs::File::open(key_path)?;
    f.read_exact(&mut *management)?;
    if f.read(&mut [0u8;1])?!=0{return Err(invalid("management key file must contain exactly 32 bytes"));}
    if cmd=="managed-rel-inspect"{
        if a.len()!=4{return Err(invalid("managed-rel-inspect DIR MANAGEMENT_KEY_FILE"));}
        let i=ManagedRelDb::inspect_pending(dir,&live.password,live.key(),&management)?;
        let identity=i.checkpoint.identity.iter().map(|b|format!("{b:02x}")).collect::<String>();
        println!("identity={identity} epoch={} intended_generation={} records={} tables={} state={:?}",i.checkpoint.epoch,i.intent.intended_generation,i.intent.records,i.intent.tables,i.intent.state);
        return Ok(());
    }
    if cmd=="managed-rel-recover"{
        if !(8..=9).contains(&a.len()){return Err(invalid("managed-rel-recover DIR MANAGEMENT_KEY_FILE IDENTITY EXPECTED_EPOCH INTENDED_GENERATION NEW_PASSWORD_FILE [NEW_KEY_FILE]"));}
        let hex=arg(a,4)?;if hex.len()!=32||!hex.bytes().all(|b|b.is_ascii_hexdigit()){return Err(invalid("expected 16-byte identity hex"));}
        let mut identity=[0;16];for(i,b)in identity.iter_mut().enumerate(){*b=u8::from_str_radix(&hex[2*i..2*i+2],16).map_err(|_|invalid("invalid identity"))?;}
        let epoch=num(a.get(5))?;let generation=num(a.get(6))?;
        private_managed_secret(arg(a,7)?)?;if let Some(p)=a.get(8){private_managed_secret(p)?;}
        let new=Secrets::read(arg(a,7)?,a.get(8).map(String::as_str))?;
        let r=ManagedRelDb::recover_pending(dir,atomdb::managed_rotation::ManagedCheckpoint{identity,epoch},generation,&live.password,live.key(),&management,&new.password,new.key())?;
        println!("recovered_intended_generation={} new_epoch={} new_generation={} verified_tables={} verified_records={} identity_preserved=true; previous database and WAL preserved",r.inspection.intent.intended_generation,r.rotation.current.epoch,r.rotation.generation,r.inspection.intent.tables,r.inspection.intent.records);
        return Ok(());
    }
    if cmd=="managed-rel-verify-checkpoint"{
        if a.len()!=5{return Err(invalid("managed-rel-verify-checkpoint DIR MANAGEMENT_KEY_FILE TRUSTED_MINIMUM_FILE"));}
        let mut b=Vec::new();std::fs::File::open(arg(a,4)?)?.take(25).read_to_end(&mut b)?;
        let min=atomdb::managed_rotation::ManagedCheckpoint::from_bytes(&b)?;
        let db=ManagedRelDb::open_with_checkpoint(dir,&live.password,live.key(),&management,Some(min))?;
        let (t,r)=db.shared().check()?;println!("verified_epoch={} verified_tables={t} verified_rows={r}",db.checkpoint().epoch);
        return Ok(());
    }
    let mut db=match cmd{
        "managed-rel-create"=>{
            if !(4..=5).contains(&a.len()){return Err(invalid("managed-rel-create DIR MANAGEMENT_KEY_FILE [PAGE_SIZE]"));}
            let ps=a.get(4).map(|v|v.parse::<u32>().map_err(|_|invalid("invalid page size"))).transpose()?.unwrap_or(4096);
            ManagedRelDb::create(dir,ps,&live.password,live.key(),&management)?
        },
        "managed-rel-import"=>{
            if !(6..=7).contains(&a.len()){return Err(invalid("managed-rel-import SOURCE MANAGEMENT_KEY_FILE NEW_DIR NEW_PASSWORD_FILE [NEW_KEY_FILE]"));}
            private_managed_secret(arg(a,5)?)?;if let Some(p)=a.get(6){private_managed_secret(p)?;}
            let new=Secrets::read(arg(a,5)?,a.get(6).map(String::as_str))?;
            ManagedRelDb::import_existing(dir,arg(a,4)?,&live.password,live.key(),&new.password,new.key(),&management)?
        },
        _=>ManagedRelDb::open(dir,&live.password,live.key(),&management)?,
    };
    match cmd{
        "managed-rel-create"|"managed-rel-import"|"managed-rel-status"=>{
            if cmd=="managed-rel-status"&&a.len()!=4{return Err(invalid("managed-rel-status DIR MANAGEMENT_KEY_FILE"));}
            let checkpoint=db.checkpoint();
            let identity=checkpoint.identity.iter().map(|b|format!("{b:02x}")).collect::<String>();
            println!("identity={identity} epoch={} active={}",checkpoint.epoch,db.active_path().display());
        },
        "managed-rel-checkpoint"=>{
            use std::os::unix::fs::OpenOptionsExt;
            if a.len()!=5{return Err(invalid("managed-rel-checkpoint DIR MANAGEMENT_KEY_FILE NEW_CHECKPOINT_FILE"));}
            let path=arg(a,4)?;db.shared().stats()?;
            let mut f=std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
            f.write_all(&db.checkpoint().to_bytes())?;f.sync_all()?;
            let parent=Path::new(path).parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new("."));
            std::fs::File::open(parent)?.sync_all()?;
            println!("checkpoint_epoch={}; retain independently",db.checkpoint().epoch);
        },
        "managed-rel-check"=>{
            if a.len()!=4{return Err(invalid("managed-rel-check DIR MANAGEMENT_KEY_FILE"));}
            let (tables,rows)=db.shared().check()?;
            println!("verified_tables={tables} verified_rows={rows}");
        },
        "managed-rel-sql"|"managed-rel-sql-file"=>{
            if a.len()!=5{return Err(invalid("managed-rel-sql DIR MANAGEMENT_KEY_FILE SQL"));}
            let script=if cmd=="managed-rel-sql"{arg(a,4)?.to_owned()}else{
                let mut s=String::new();std::fs::File::open(arg(a,4)?)?.take(1024*1024+1).read_to_string(&mut s)?;s
            };
            let stdout=io::stdout();let mut out=stdout.lock();
            db.shared().sql(&script,|ev|render_sql_event(&mut out,ev))?;
        },
        "managed-rel-rekey"=>{
            if !(5..=6).contains(&a.len()){return Err(invalid("managed-rel-rekey DIR MANAGEMENT_KEY_FILE NEW_PASSWORD_FILE [NEW_KEY_FILE]"));}
            private_managed_secret(arg(a,4)?)?;if let Some(p)=a.get(5){private_managed_secret(p)?;}
            let new=Secrets::read(arg(a,4)?,a.get(5).map(String::as_str))?;
            let r=db.rotate_data_key(&new.password,new.key())?;
            println!("rotated_data_key identity_preserved=true epoch={} old_generation={} new_generation={} credential_generation={} pages={} physical_bytes={}\nactive={}\nretired={}",r.current.epoch,r.previous_generation,r.generation,r.credential_generation,r.pages,r.physical_bytes,r.active_path.display(),r.previous_path.display());
        },
        _=>return Err(invalid("unknown managed command")),
    }
    Ok(())
}

fn run_command(a: &[String],live:Option<&Secrets>) -> atomdb::Result<()> {
    use atomdb::resource::ResourceProfile;
    let profile=match env::var("ATOMDB_RESOURCE_PROFILE"){
        Ok(value)=>Some(ResourceProfile::parse(&value)?),Err(env::VarError::NotPresent)=>None,Err(_)=>return Err(invalid("invalid resource profile environment"))
    };
    let open_raw=|file:&str|->atomdb::Result<Db>{let mut db=match live {Some(s)=>Db::open_encrypted(file,&s.password,s.key())?,None=>Db::open(file)?};if let Some(p)=profile{p.configure_raw(&mut db)?;}Ok(db)};
    let create_raw=|file:&str,ps:u32|->atomdb::Result<Db>{let mut db=match live{Some(s)=>Db::create_encrypted(file,ps,&s.password,s.key())?,None=>Db::create(file,ps)?};if let Some(p)=profile{p.configure_raw(&mut db)?;}Ok(db)};
    let open_rel=|file:&str|->atomdb::Result<atomdb::relational::RelDb>{let mut db=match live{Some(s)=>atomdb::relational::RelDb::open_encrypted(file,&s.password,s.key())?,None=>atomdb::relational::RelDb::open(file)?};if let Some(p)=profile{p.configure_relational(&mut db)?;}Ok(db)};
    let create_rel=|file:&str,ps:u32|->atomdb::Result<atomdb::relational::RelDb>{let mut db=match live{Some(s)=>atomdb::relational::RelDb::create_encrypted(file,ps,&s.password,s.key())?,None=>atomdb::relational::RelDb::create(file,ps)?};if let Some(p)=profile{p.configure_relational(&mut db)?;}Ok(db)};


    let cmd = arg(a, 1)?;
    if cmd == "help" || cmd == "--help" {
        println!(
            concat!("ATOM DB ",env!("CARGO_PKG_VERSION")," (experimental)\nOptional prefix: --encrypted PASSWORD_FILE [--key-file KEY_FILE] COMMAND ...\nWith encrypted prefix: encrypt-copy PLAIN_FILE NEW_ENCRYPTED_FILE; rel-encrypt-copy PLAIN_FILE NEW_ENCRYPTED_FILE\nUnix managed journaled DEK rotation: managed-key-generate NEW_KEY_FILE (no encrypted prefix); managed-rel-create DIR MANAGEMENT_KEY_FILE [PAGE_SIZE]; managed-rel-import SOURCE MANAGEMENT_KEY_FILE NEW_DIR NEW_PASSWORD_FILE [NEW_KEY_FILE]; managed-rel-status/check DIR MANAGEMENT_KEY_FILE; managed-rel-checkpoint DIR MANAGEMENT_KEY_FILE NEW_CHECKPOINT_FILE; managed-rel-verify-checkpoint DIR MANAGEMENT_KEY_FILE TRUSTED_MINIMUM_FILE; managed-rel-sql DIR MANAGEMENT_KEY_FILE SQL; managed-rel-rekey DIR MANAGEMENT_KEY_FILE NEW_PASSWORD_FILE [NEW_KEY_FILE]; managed-rel-inspect DIR MANAGEMENT_KEY_FILE; managed-rel-recover DIR MANAGEMENT_KEY_FILE IDENTITY EXPECTED_EPOCH INTENDED_GENERATION NEW_PASSWORD_FILE [NEW_KEY_FILE]\ncompact-encrypted FILE NEW_FILE DEST_PASSWORD_FILE [DEST_KEY_FILE]\nrel-compact-encrypted FILE NEW_FILE DEST_PASSWORD_FILE [DEST_KEY_FILE]\nrotatable-create FILE [PAGE_SIZE]\nrel-rotatable-create FILE [PAGE_SIZE]\ncredential-status FILE\nrel-credential-status FILE\nrotate-credentials FILE NEW_PASSWORD_FILE [NEW_KEY_FILE]\nrel-rotate-credentials FILE NEW_PASSWORD_FILE [NEW_KEY_FILE]\nrotatable-copy FILE NEW_FILE DEST_PASSWORD_FILE [DEST_KEY_FILE]\nrel-rotatable-copy FILE NEW_FILE DEST_PASSWORD_FILE [DEST_KEY_FILE]\ncredential-inspect FILE\ncredential-recover FILE NEW_FILE SLOT CREDENTIAL_GENERATION DATA_GENERATION DEST_PASSWORD_FILE [DEST_KEY_FILE]\nrel-credential-recover FILE NEW_FILE SLOT CREDENTIAL_GENERATION DATA_GENERATION DEST_PASSWORD_FILE [DEST_KEY_FILE]\njournal-create FILE [PAGE_SIZE]\njournal-put FILE KEY UTF8_VALUE\njournal-delete FILE KEY\njournal-inspect FILE\njournal-recover FILE NEW_FILE GENERATION DEST_PASSWORD_FILE [DEST_KEY_FILE]\nrel-journal-create FILE [PAGE_SIZE]\nrel-journal-sql FILE SQL_SCRIPT\nrel-journal-sql-file FILE SCRIPT_PATH\nrel-journal-inspect FILE\nrel-journal-recover FILE NEW_FILE GENERATION DEST_PASSWORD_FILE [DEST_KEY_FILE]\nanchor-capture FILE\nrel-anchor-capture FILE\nanchor-verify FILE TRUSTED_ANCHOR_HEX_FILE\nrel-anchor-verify FILE TRUSTED_ANCHOR_HEX_FILE\ninspect-recovery FILE\nrel-inspect-recovery FILE\nrecover-encrypted FILE NEW_FILE GENERATION DEST_PASSWORD_FILE [DEST_KEY_FILE]\nrel-recover-encrypted FILE NEW_FILE GENERATION DEST_PASSWORD_FILE [DEST_KEY_FILE]\ncreate FILE [PAGE_SIZE]\nrel-create FILE [PAGE_SIZE]\nrel-check FILE\nrel-space FILE [BITMAP_BYTE_BUDGET]\nsql FILE SQL_SCRIPT\nsql-file FILE SCRIPT_PATH\nput FILE KEY UTF8_VALUE\nget FILE KEY\ndelete FILE KEY\nscan FILE START END [LIMIT]\ncheck FILE\nexport FILE NEW_STREAM\nimport NEW_FILE STREAM\ncompact FILE NEW_FILE\nbackup FILE NEW_ARCHIVE PASSWORD_FILE [KEY_FILE]\nrel-backup FILE NEW_ARCHIVE PASSWORD_FILE [KEY_FILE]\nrestore NEW_FILE ARCHIVE PASSWORD_FILE [KEY_FILE]\nverify-backup ARCHIVE PASSWORD_FILE [KEY_FILE]\nstats FILE\nbench NEW_FILE RECORDS BATCH QUERIES (BATCH=18446744073709551615 for sorted bulk)\nOptional environment ATOMDB_RESOURCE_PROFILE=mobile|desktop|server|high-performance|enterprise-cluster for local raw/relational/dense reads and ordinary SQL query budgets. Not an OS-wide memory quota. Dense mode4 (encrypted prefix required): dense-import-fixed NEW_FILE SOURCE WIDTH START_ID [PAGE_SIZE]; dense-check FILE; dense-get FILE KEY; dense-scan FILE START END [LIMIT]; dense-stats FILE. packed-create FILE [PAGE_SIZE]\npacked-copy RAW_SOURCE NEW_FILE\npacked-put FILE KEY UTF8_VALUE\npacked-get FILE KEY\npacked-delete FILE KEY\npacked-scan FILE START END [LIMIT]\npacked-check FILE\npacked-stats FILE\npacked-compact FILE NEW_FILE (same-format non-destructive copy)\ncompressed-create/copy/compact/put/get/delete/scan/check/stats (same arguments; explicit mode6 record compression)\nValues in get/scan are printed as hex.")
        );
        #[cfg(unix)] println!("{}\n",pitr_cli::HELP);
        return Ok(());
    }
    if cmd.starts_with("pitr-")||cmd.starts_with("rel-pitr-"){
        #[cfg(unix)] {return pitr_cli::run(a,live);}
        #[cfg(not(unix))] {return Err(invalid("PITR archive requires Unix directory durability"));}
    }
    if cmd=="managed-key-generate"{
        #[cfg(unix)] {
            if a.len()!=3||live.is_some(){return Err(invalid("managed-key-generate NEW_KEY_FILE"));}
            return managed_key_generate(arg(a,2)?);
        }
        #[cfg(not(unix))] {return Err(invalid("managed DEK rotation requires Unix directory durability"));}
    }
    if cmd.starts_with("managed-rel-"){
        #[cfg(unix)] {return managed_command(a,live.ok_or(invalid("encrypted prefix required"))?);}
        #[cfg(not(unix))] {return Err(invalid("managed DEK rotation requires Unix directory durability"));}
    }
    let file = arg(a, 2)?;
    if cmd != "verify-backup" && Path::new(file).extension().and_then(|s| s.to_str()) != Some("atomdb") {
        return Err(invalid("expected .atomdb extension"));
    }
    if cmd.starts_with("packed-")||cmd.starts_with("compressed-"){
        use atomdb::packed_raw::{CompactRawDb,copy_to_compact,copy_to_compressed};
        let compressed=cmd.starts_with("compressed-");
        let normalized=if compressed{format!("packed-{}",&cmd["compressed-".len()..])}else{cmd.to_string()};
        let cmd=normalized.as_str();
        let open=|file:&str|match (live,compressed){
            (Some(s),true)=>CompactRawDb::open_compressed_encrypted(file,&s.password,s.key()),
            (None,true)=>CompactRawDb::open_compressed(file),
            (Some(s),false)=>CompactRawDb::open_encrypted(file,&s.password,s.key()),
            (None,false)=>CompactRawDb::open(file)};
        if cmd=="packed-create"{
            if !(3..=4).contains(&a.len()){return Err(invalid("packed-create FILE [PAGE_SIZE]"));}
            let ps=u32::try_from(a.get(3).map_or(Ok(4096),|_|num(a.get(3)))?).map_err(|_|invalid("page size"))?;
            let db=match (live,compressed){
                (Some(s),true)=>CompactRawDb::create_compressed_encrypted(file,ps,&s.password,s.key())?,
                (None,true)=>CompactRawDb::create_compressed(file,ps)?,
                (Some(s),false)=>CompactRawDb::create_encrypted(file,ps,&s.password,s.key())?,
                (None,false)=>CompactRawDb::create(file,ps)?};
            println!("{:#?}",db.stats()?);return Ok(())
        }
        if cmd=="packed-copy"{
            if a.len()!=4{return Err(invalid("packed-copy RAW_SOURCE NEW_FILE"));}
            let dest=arg(a,3)?;if Path::new(dest).extension().and_then(|s|s.to_str())!=Some("atomdb"){return Err(invalid("expected .atomdb extension"));}
            let mut src=open_raw(file)?;let cred=live.map(|s|(&s.password[..],s.key()));
            let r=if compressed{copy_to_compressed(&mut src,dest,cred)?}else{copy_to_compact(&mut src,dest,cred)?};
            println!("records={} source_bytes={} destination_bytes={}",r.records,r.source_bytes,r.destination_bytes);return Ok(())
        }
        let mut db=open(file)?;
        if cmd=="packed-compact"{
            if a.len()!=4{return Err(invalid("packed-compact FILE NEW_FILE"));}
            let dest=arg(a,3)?;
            if Path::new(dest).extension().and_then(|s|s.to_str())!=Some("atomdb"){return Err(invalid("expected .atomdb extension"));}
            let cred=live.map(|s|(&s.password[..],s.key()));
            let r=db.compact_copy(dest,cred)?;
            println!("records={} source_bytes={} destination_bytes={}",r.records,r.source_bytes,r.destination_bytes);return Ok(())
        }
        match cmd{
            "packed-put" if a.len()==5=>{let mut t=db.transaction()?;t.put(num(a.get(3))?,arg(a,4)?.as_bytes())?;t.commit()?;},
            "packed-get" if a.len()==4=>{let k=num(a.get(3))?;match db.get(k)?{Some(v)=>output(k,&v)?,None=>return Err(Error::NotFound)}},
            "packed-delete" if a.len()==4=>{let mut t=db.transaction()?;let found=t.delete(num(a.get(3))?)?;t.commit()?;println!("deleted={found}");},
            "packed-scan" if (5..=6).contains(&a.len())=>{let mut left=a.get(5).map_or(Ok(1000),|_|num(a.get(5)))?;if left>0{db.scan(num(a.get(3))?,num(a.get(4))?,|k,v|{output(k,v)?;left-=1;Ok(left>0)})?;}},
            "packed-check" if a.len()==3=>println!("records={}",db.check()?),
            "packed-stats" if a.len()==3=>println!("{:#?}",db.stats()?),
            _=>return Err(invalid("unknown packed command or argument count"))
        }
        return Ok(());
    }
    match cmd {
        "dense-import-fixed"=>{
            let s=live.ok_or(invalid("encrypted prefix required for dense snapshot"))?;
            if a.len()!=6&&a.len()!=7{return Err(invalid("dense-import-fixed NEW_FILE SOURCE WIDTH START_ID [PAGE_SIZE]"));}
            let width=u32::try_from(num(a.get(4))?).map_err(|_|invalid("dense width bound"))?;
            let ps=if a.len()==7{u32::try_from(num(a.get(6))?).map_err(|_|invalid("page size"))?}else{65536};
            let stats=atomdb::dense::import_fixed_file(arg(a,3)?,file,ps,width,num(a.get(5))?,&s.password,s.key())?;
            println!("verified_dense_records={} physical_bytes={} encrypted={}",stats.record_count,stats.physical_file_bytes,stats.encrypted);
        }
        "dense-check"|"dense-get"|"dense-scan"|"dense-stats"=>{
            let s=live.ok_or(invalid("encrypted prefix required for dense snapshot"))?;
            let mut db=atomdb::dense::DenseDb::open_encrypted(file,&s.password,s.key())?;
            if let Some(p)=profile{p.configure_dense(&mut db)?;}
            match cmd{
                "dense-check" if a.len()==3=>println!("verified_dense_records={}",db.check()?),
                "dense-stats" if a.len()==3=>println!("{:#?}",db.stats()?),
                "dense-get" if a.len()==4=>{let k=num(a.get(3))?;output(k,&db.get(k)?.ok_or(Error::NotFound)?)?;},
                "dense-scan" if a.len()==5||a.len()==6=>{
                    let limit=if a.len()==6{num(a.get(5))?}else{100};
                    let mut count=0;if limit>0{db.scan(num(a.get(3))?,num(a.get(4))?,|k,v|{output(k,v)?;count+=1;Ok(count<limit)})?;}
                },
                _=>return Err(invalid("invalid dense command shape"))
            }
        }
        "backup" | "rel-backup" | "restore" | "verify-backup" => {
            let verify = cmd == "verify-backup";
            let offset = if verify { 0 } else { 1 };
            if a.len() != 4+offset && a.len() != 5+offset {
                return Err(invalid("expected database, archive, password file and optional key file"));
            }
            let archive = if verify { file } else { arg(a,3)? };
            let credentials=Secrets::read(arg(a,3+offset)?,a.get(4+offset).map(String::as_str))?;
            let password=&credentials.password;
            let key_file=credentials.key();
            if verify {
                let (mode, bytes) = atomdb::backup::verify(archive, &password, key_file)?;
                println!("verified_backup_format={mode} database_bytes={bytes}");
                return Ok(());
            }
            let result = match cmd {
                "backup" => atomdb::backup::raw(&mut open_raw(file)?, archive, &password, key_file)?,
                "rel-backup" => atomdb::backup::relational(&mut open_rel(file)?, archive, &password, key_file)?,
                _ => match live{
                   Some(s)=>atomdb::backup::restore_encrypted(archive,file,password,key_file,&s.password,s.key())?,
                   None=>atomdb::backup::restore(archive,file,password,key_file)?,
                },
            };
            println!("{result:#?}");
        }
        "rotatable-create" | "rel-rotatable-create" => {
            let s=live.ok_or(invalid("encrypted prefix required"))?;
            let ps=a.get(3).map(|v|v.parse::<u32>().map_err(|_|invalid("invalid page size"))).transpose()?.unwrap_or(4096);
            if cmd=="rotatable-create"{drop(Db::create_encrypted_rotatable(file,ps,&s.password,s.key())?);}
            else{drop(atomdb::relational::RelDb::create_encrypted_rotatable(file,ps,&s.password,s.key())?);}
            println!("created ATOMENC2 credential-rotatable encrypted database");
        }
        "credential-status" | "rel-credential-status" => {
            if live.is_none(){return Err(invalid("encrypted prefix required"));}
            let status=if cmd=="credential-status"{open_raw(file)?.credential_status()?}else{open_rel(file)?.credential_status()?};
            match status{Some(v)=>println!("ATOMENC2 credential_generation={} redundant_slots={}",v.generation,v.redundant),None=>println!("ATOMENC1; encrypted copy/rekey required, no online rewrap")}
        }
        "rotate-credentials" | "rel-rotate-credentials" => {
            if live.is_none(){return Err(invalid("encrypted prefix required for old credentials"));}
            let new=Secrets::read(arg(a,3)?,a.get(4).map(String::as_str))?;
            let result=if cmd=="rotate-credentials"{open_raw(file)?.rotate_credentials(&new.password,new.key())?}else{open_rel(file)?.rotate_credentials(&new.password,new.key())?};
            println!("credential generation={} redundant_slots={}; data key unchanged; refresh external anchor",result.generation,result.redundant);
        }
        "rotatable-copy" | "rel-rotatable-copy" => {
            if live.is_none(){return Err(invalid("encrypted prefix required"));}
            let dest=arg(a,3)?;let out=Secrets::read(arg(a,4)?,a.get(5).map(String::as_str))?;
            let result=if cmd=="rotatable-copy"{atomdb::compact::encrypted_raw_rotatable(&mut open_raw(file)?,dest,&out.password,out.key())?}else{atomdb::compact::encrypted_relational_rotatable(&mut open_rel(file)?,dest,&out.password,out.key())?};
            println!("verified copy to NEW rotatable encrypted file; records={} tables={}",result.records,result.tables);
        }
        "credential-inspect" => {
            let s=live.ok_or(invalid("encrypted prefix required"))?;
            let result=atomdb::rotation::inspect_slots(file,&s.password,s.key())?;
            for (i,slot) in result.iter().enumerate(){match slot{
                Some(v)=>println!("slot={} authenticated credential_generation={} mode={} page_size={}",v.slot,v.generation,v.mode,v.page_size),
                None=>println!("slot={i} not authenticated with given credentials"),
            }}
            println!("No slot automatically selected. Explicit NEW_FILE recovery only.");
        }
        "credential-recover" | "rel-credential-recover" => {
            let s=live.ok_or(invalid("encrypted prefix required"))?;
            let dest=arg(a,3)?;let slot=u8::try_from(num(a.get(4))?).map_err(|_|invalid("slot must be 0 or 1"))?;
            let credential=num(a.get(5))?;let data=num(a.get(6))?;
            let out=Secrets::read(arg(a,7)?,a.get(8).map(String::as_str))?;
            let r=if cmd=="credential-recover"{atomdb::rotation::recover_raw(file,dest,slot,credential,data,&s.password,s.key(),&out.password,out.key())?}else{atomdb::rotation::recover_relational(file,dest,slot,credential,data,&s.password,s.key(),&out.password,out.key())?};
            println!("verified NEW encrypted rotatable recovery; slot={} credential_generation={} data_generation={} records={}; possible later loss; source unchanged",r.selected_slot,r.selected_credential_generation,r.selected_data_generation,r.copy.records);
        }
        "rel-journal-create" => {
            let s=live.ok_or(invalid("encrypted prefix required"))?;
            let ps=a.get(3).map(|v|v.parse::<u32>().map_err(|_|invalid("invalid page size"))).transpose()?.unwrap_or(4096);
            let _db=atomdb::relational::RelDb::create_encrypted_journaled(file,ps,&s.password,s.key())?;
            println!("created encrypted relational journal-capable database; opt in per opened handle");
        }
        "rel-journal-inspect" => {
            let s=live.ok_or(invalid("encrypted prefix required"))?;
            let r=atomdb::journal::inspect_relational(file,&s.password,s.key())?;
            println!("previous_generation={} intended_generation={} tables={} records={} state={:?}",r.previous_generation,r.intended_generation,r.tables,r.records,r.state);
        }
        "rel-journal-recover" => {
            let s=live.ok_or(invalid("encrypted prefix required"))?;
            let dest=arg(a,3)?;let generation=num(a.get(4))?;
            let output=Secrets::read(arg(a,5)?,a.get(6).map(String::as_str))?;
            let r=atomdb::journal::recover_relational(file,dest,generation,&s.password,s.key(),&output.password,output.key())?;
            println!("recovered intended generation={} exact tables={} records={} into NEW encrypted file; source and journal unchanged",r.inspection.intended_generation,r.copy.tables,r.copy.records);
        }
        "journal-create" => {
            let s=live.ok_or(invalid("encrypted prefix required"))?;
            let ps=a.get(3).map(|v|v.parse::<u32>().map_err(|_|invalid("invalid page size"))).transpose()?.unwrap_or(4096);
            let _db=atomdb::journal::JournalDb::create(file,ps,&s.password,s.key())?;
            println!("created encrypted raw journal-capable database; journal opt-in per transaction");
        }
        "journal-put" | "journal-delete" => {
            let s=live.ok_or(invalid("encrypted prefix required"))?;
            let mut db=atomdb::journal::JournalDb::open(file,&s.password,s.key())?;
            let key=num(a.get(3))?;
            if cmd=="journal-put"{db.put(key,arg(a,4)?.as_bytes())?;}else{db.delete(key)?;}
            println!("committed with authenticated intent journal");
        }
        "journal-inspect" => {
            let s=live.ok_or(invalid("encrypted prefix required"))?;
            let r=atomdb::journal::inspect(file,&s.password,s.key())?;
            println!("previous_generation={} intended_generation={} records={} state={:?}",r.previous_generation,r.intended_generation,r.records,r.state);
            println!("Read-only inspection; explicit journal-recover to NEW_FILE required, no source changes.");
        }
        "journal-recover" => {
            let s=live.ok_or(invalid("encrypted prefix required"))?;
            let dest=arg(a,3)?;let generation=num(a.get(4))?;
            let output=Secrets::read(arg(a,5)?,a.get(6).map(String::as_str))?;
            let r=atomdb::journal::recover_raw(file,dest,generation,&s.password,s.key(),&output.password,output.key())?;
            println!("recovered intended generation={} exact records={} into NEW encrypted file; source and journal unchanged",r.inspection.intended_generation,r.copy.records);
        }
        "anchor-capture" | "rel-anchor-capture" => {
            if live.is_none(){return Err(invalid("encrypted prefix required"));}
            if a.len()!=3{return Err(invalid("anchor capture takes one database file"));}
            // Output only: caller must save checkpoint in independent trusted store.
            let anchor=if cmd=="anchor-capture"{open_raw(file)?.capture_rollback_anchor()?}else{open_rel(file)?.capture_rollback_anchor()?};
            println!("{}",anchor.to_hex());
        }
        "anchor-verify" | "rel-anchor-verify" => {
            let s=live.ok_or(invalid("encrypted prefix required"))?;
            if a.len()!=4{return Err(invalid("trusted anchor hex file required"));}
            let anchor=atomdb::rollback_anchor::RollbackAnchor::read_hex_file(arg(a,3)?)?;
            if cmd=="anchor-verify"{
                let _db=Db::open_encrypted_anchored(file,&s.password,s.key(),&anchor)?;
            }else{
                let _db=atomdb::relational::RelDb::open_encrypted_anchored(file,&s.password,s.key(),&anchor)?;
            }
            println!("trusted exact checkpoint verified; generation={} committed_ciphertext_bytes={}",anchor.generation(),anchor.physical_bytes());
        }
        "inspect-recovery" | "rel-inspect-recovery" => {
            let s=live.ok_or(invalid("encrypted prefix required for source credentials"))?;
            if a.len()!=3{return Err(invalid("expected source only"));}
            let mode=if cmd=="inspect-recovery"{atomdb::recovery::DatabaseMode::Raw}else{atomdb::recovery::DatabaseMode::Relational};
            let report=atomdb::recovery::inspect(file,mode,&s.password,s.key())?;
            println!("{report:#?}");
            if report.pending_journal{println!("WARNING: pending encrypted commit journal may contain a newer intended commit; inspect journal first.");}
            println!("Candidate headers are authenticated metadata only; recovery verifies every reachable value. No generation is selected automatically.");
        }
        "recover-encrypted" | "rel-recover-encrypted" => {
            let s=live.ok_or(invalid("encrypted prefix required for source credentials"))?;
            if !matches!(a.len(),6|7){return Err(invalid("expected source, new destination, explicit generation, destination password and optional key file"));}
            let dest=arg(a,3)?;
            if Path::new(dest).extension().and_then(|s|s.to_str())!=Some("atomdb"){return Err(invalid("expected .atomdb destination"));}
            let generation=num(a.get(4))?;
            let output=Secrets::read(arg(a,5)?,a.get(6).map(String::as_str))?;
            let report=if cmd=="recover-encrypted"{
                atomdb::recovery::raw(file,dest,generation,&s.password,s.key(),&output.password,output.key())?
            }else{atomdb::recovery::relational(file,dest,generation,&s.password,s.key(),&output.password,output.key())?};
            println!("{report:#?}");
            println!("Recovered only explicitly selected generation. Later commits may be lost; source remains untouched. No adversarial rollback guarantee.");
        }
        "compact-encrypted" | "rel-compact-encrypted" => {
            if live.is_none(){return Err(invalid("encrypted prefix required for source credentials"));}
            if !matches!(a.len(),5|6){return Err(invalid("expected source, new destination, destination password file and optional key file"));}
            let dest=arg(a,3)?;
            if Path::new(dest).extension().and_then(|s|s.to_str())!=Some("atomdb"){return Err(invalid("expected .atomdb destination"));}
            let output=Secrets::read(arg(a,4)?,a.get(5).map(String::as_str))?;
            let result=if cmd=="compact-encrypted"{
                atomdb::compact::encrypted_raw(&mut open_raw(file)?,dest,&output.password,output.key())?
            }else{atomdb::compact::encrypted_relational(&mut open_rel(file)?,dest,&output.password,output.key())?};
            println!("{result:#?}");
        }
        "encrypt-copy" | "rel-encrypt-copy" => {
            let s=live.ok_or(invalid("encrypted prefix required for destination credentials"))?;
            let dest=arg(a,3)?;
            if Path::new(dest).extension().and_then(|s|s.to_str())!=Some("atomdb"){return Err(invalid("expected .atomdb destination"));}
            let result=if cmd=="encrypt-copy"{
                atomdb::encryption::copy_raw(&mut Db::open(file)?,dest,&s.password,s.key())?
            }else{atomdb::encryption::copy_relational(&mut atomdb::relational::RelDb::open(file)?,dest,&s.password,s.key())?};
            println!("{result:#?}");
        }
        "rel-create" => {
            let ps = a
                .get(3)
                .map(|s| s.parse::<u32>())
                .transpose()
                .map_err(|_| invalid("page size"))?
                .unwrap_or(4096);
            create_rel(file,ps)?;
            println!("created relational database {file}");
        }
        "rel-space" => {
            let budget=a.get(3).map(|x|x.parse::<usize>()).transpose().map_err(|_|invalid("bitmap byte budget"))?.unwrap_or(8*1024*1024);
            println!("{:#?}",open_rel(file)?.space_report(budget)?);
        }
        "rel-check" => {
            let mut db = open_rel(file)?;
            let (t, r) = db.check()?;
            println!("verified_tables={t} verified_rows={r}");
        }
        "sql" | "sql-file" | "rel-journal-sql" | "rel-journal-sql-file" => {
            use std::io::Read;
            let mut db=if matches!(cmd,"rel-journal-sql"|"rel-journal-sql-file"){
                let s=live.ok_or(invalid("encrypted prefix required"))?;
                atomdb::relational::RelDb::open_encrypted_journaled(file,&s.password,s.key())?
            }else{open_rel(file)?};
            let script = if matches!(cmd,"sql"|"rel-journal-sql") {
                arg(a, 3)?.to_owned()
            } else {
                let mut text = String::new();
                std::fs::File::open(arg(a, 3)?)?
                    .take(1024 * 1024 + 1)
                    .read_to_string(&mut text)?;
                text
            };
            let stdout = io::stdout();
            let mut out = stdout.lock();
            if let Some(p)=profile{
                p.configure_relational(&mut db)?;
                atomdb::sql::execute_script_controlled(&mut db,&script,&mut p.query_control(None)?,|ev|render_sql_event(&mut out,ev))?;
            }else{atomdb::sql::execute_script(&mut db,&script,|ev|render_sql_event(&mut out,ev))?;}
        }
        "create" => {
            let ps = a
                .get(3)
                .map(|s| s.parse::<u32>())
                .transpose()
                .map_err(|_| invalid("page size"))?
                .unwrap_or(4096);
            create_raw(file,ps)?;
            println!("created {file}");
        }
        "import" => {
            let src = std::fs::File::open(arg(a, 3)?)?;
            let mut db = create_raw(file,4096)?;
            let n = atomdb::record_stream::import(&mut db, io::BufReader::new(src))?;
            println!("imported_records={n}");
        }
        "bench" => {if live.is_some(){return Err(invalid("encrypted benchmark CLI not implemented"));} bench(file, num(a.get(3))?, num(a.get(4))?, num(a.get(5))?)?;},
        _ => {
            let mut db = open_raw(file)?;
            if db.stats()?.header_degraded {
                eprintln!(
                    "WARNING: only one valid superblock; prior snapshot may have been recovered; inspect/backup before writing."
                );
            }
            match cmd {
                "put" => {
                    db.put(num(a.get(3))?, arg(a, 4)?.as_bytes())?;
                    println!("committed")
                }
                "get" => {
                    let key = num(a.get(3))?;
                    output(key, &db.get(key)?.ok_or(Error::NotFound)?)?
                }
                "delete" => println!("deleted={}", db.delete(num(a.get(3))?)?),
                "scan" => {
                    let mut n = 0u64;
                    let limit = if a.get(5).is_some() {
                        num(a.get(5))?
                    } else {
                        100
                    };
                    if limit > 0 {
                        db.scan(num(a.get(3))?, num(a.get(4))?, |k, v| {
                            output(k, v)?;
                            n += 1;
                            Ok(n < limit)
                        })?;
                    }
                }
                "export" => {
                    if db.stats()?.encrypted{return Err(invalid("plaintext export of encrypted database disabled"));}
                    if db.stats()?.header_degraded {
                        return Err(invalid(
                            "degraded header; use Rust API after explicit recovery decision",
                        ));
                    }
                    let mut dest = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(arg(a, 3)?)?;
                    let n = atomdb::record_stream::export(&mut db, io::BufWriter::new(&mut dest))?;
                    dest.sync_all()?;
                    println!("exported_records={n}");
                }
                "compact" => {
                    let dest = arg(a, 3)?;
                    if Path::new(dest).extension().and_then(|s| s.to_str()) != Some("atomdb") {
                        return Err(invalid("expected .atomdb extension"));
                    }
                    let result = atomdb::compact::copy_to_new(&mut db, dest)?;
                    println!("{result:#?}");
                }
                "check" => println!("verified_records={}", db.check()?),
                "stats" => println!("{:#?}", db.stats()?),
                _ => return Err(invalid("unknown command; use help")),
            }
        }
    }
    Ok(())
}
fn main() {
    let a: Vec<_> = env::args().collect();
    if a.len()==2 && matches!(a[1].as_str(), "--version" | "-V" | "version") { println!("ATOM DB {}",env!("CARGO_PKG_VERSION")); return; }
    if let Err(e) = run(&a) {
        eprintln!("ATOM DB: {e}");
        std::process::exit(1)
    }
}
