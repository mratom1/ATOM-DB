//! Unix CLI entry point for authenticated page redo archives.
use super::{arg,invalid,num,private_managed_secret,render_sql_event,Secrets};
use atomdb::{Error,Result,journal::JournalDb,pitr::{self,PitrCheckpoint,PITR_CHECKPOINT_BYTES},relational::RelDb};
use std::{fs,io::{self,Read,Write},path::Path};
use zeroize::Zeroizing;

fn key(path:&str)->Result<Zeroizing<[u8;32]>>{
    private_managed_secret(path)?;
    let mut key=Zeroizing::new([0u8;32]);
    let mut f=fs::File::open(path)?;
    f.read_exact(&mut *key)?;
    if f.read(&mut [0;1])?!=0{return Err(invalid("PITR archive key must contain exactly 32 bytes"));}
    Ok(key)
}
fn min_checkpoint(path:&str,permit_none:bool)->Result<Option<PitrCheckpoint>>{
    if path=="-"{
        if permit_none{eprintln!("WARNING: no independently trusted checkpoint; archive rollback cannot be detected");return Ok(None);}
        return Err(invalid("PITR write requires independently trusted checkpoint"));
    }
    let mut bytes=Vec::new();fs::File::open(path)?.take((PITR_CHECKPOINT_BYTES+1)as u64).read_to_end(&mut bytes)?;
    Ok(Some(PitrCheckpoint::from_bytes(&bytes)?))
}
fn hex(bytes:&[u8])->String{bytes.iter().map(|b|format!("{b:02x}")).collect()}
fn parent(path:&Path)->&Path{path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new("."))}
fn outside_archive(archive:&str,path:&Path)->Result<()>{
    let archive=Path::new(archive);
    let dir=match fs::canonicalize(archive){
        Ok(v)=>v,
        Err(e) if e.kind()==io::ErrorKind::NotFound=>{
            fs::canonicalize(parent(archive))?.join(archive.file_name().ok_or(invalid("archive directory filename"))?)
        },
        Err(e)=>return Err(e.into()),
    };
    let output_parent=fs::canonicalize(parent(path))?;
    if output_parent.starts_with(&dir){return Err(invalid("checkpoint/recovery output must be outside PITR archive directory"));}
    Ok(())
}
fn fresh_checkpoint(path:&Path)->Result<tempfile::NamedTempFile>{
    match fs::symlink_metadata(path){
        Ok(_)=>return Err(Error::Exists),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>(),
        Err(e)=>return Err(e.into()),
    }
    Ok(tempfile::NamedTempFile::new_in(parent(path))?)
}
fn save_checkpoint(mut tmp:tempfile::NamedTempFile,path:&Path,cp:PitrCheckpoint)->Result<()>{
    let result:Result<()>=(||{
        tmp.write_all(&cp.to_bytes())?;tmp.as_file().sync_all()?;
        tmp.persist_noclobber(path).map_err(|e|Error::Io(e.error))?;
        fs::File::open(parent(path))?.sync_all()?;
        Ok(())
    })();
    if result.is_err(){eprintln!("Archive state may already be durable. Inspect authenticated archive before attempting another write.");}
    result?;
    println!("checkpoint_generation={} archive_identity={} database_identity={} retain independently",cp.generation,hex(&cp.archive_identity),hex(&cp.database_identity));
    Ok(())
}
fn native_path(path:&str)->Result<&str>{
    if Path::new(path).extension().and_then(|v|v.to_str())!=Some("atomdb"){return Err(invalid("expected .atomdb extension"));}
    Ok(path)
}
fn independent(live:&Secrets,archive:&[u8;32])->Result<()>{
    if live.key().is_some_and(|k|k==archive){return Err(invalid("database and PITR archive keys must be independent"));}
    Ok(())
}

pub(super) const HELP:&str="Unix generation/recorded-time PITR (physical authenticated redo, not logical SQL WAL):\n  pitr-key-generate NEW_ARCHIVE_KEY_FILE\n  pitr-inspect ARCHIVE KEY_FILE TRUSTED_MINIMUM_OR_-\n  pitr-select-time ARCHIVE KEY_FILE UNIX_MILLISECONDS TRUSTED_MINIMUM_OR_-\n  pitr-checkpoint-at ARCHIVE KEY_FILE TRUSTED_MINIMUM GENERATION NEW_CHECKPOINT\n  pitr-export-bundle ARCHIVE KEY_FILE PREVIOUS_CHECKPOINT_OR_- TARGET_CHECKPOINT NEW_BUNDLE MAX_BYTES\n  pitr-import-bundle REPLICA KEY_FILE PREVIOUS_CHECKPOINT_OR_- TARGET_CHECKPOINT BUNDLE MAX_BYTES\n  pitr-checkpoint ARCHIVE KEY_FILE TRUSTED_MINIMUM_OR_- NEW_CHECKPOINT\n  --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] pitr-init FILE ARCHIVE KEY_FILE NEW_CHECKPOINT\n  --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] rel-pitr-init FILE ARCHIVE KEY_FILE NEW_CHECKPOINT\n  --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] pitr-put FILE ARCHIVE KEY_FILE MINIMUM NEW_CHECKPOINT KEY UTF8_VALUE\n  --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] pitr-delete FILE ARCHIVE KEY_FILE MINIMUM NEW_CHECKPOINT KEY\n  --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] rel-pitr-sql FILE ARCHIVE KEY_FILE MINIMUM NEW_CHECKPOINT SQL\n  --encrypted SOURCE_PASSWORD_FILE [--key-file SOURCE_KEY_FILE] rel-pitr-sql-file FILE ARCHIVE KEY_FILE MINIMUM NEW_CHECKPOINT SCRIPT_FILE\n  --encrypted DEST_PASSWORD_FILE [--key-file DEST_KEY_FILE] pitr-recover ARCHIVE KEY_FILE GENERATION NEW_FILE TRUSTED_MINIMUM_OR_-\n  --encrypted DEST_PASSWORD_FILE [--key-file DEST_KEY_FILE] pitr-recover-time ARCHIVE KEY_FILE UNIX_MILLISECONDS NEW_FILE TRUSTED_MINIMUM_OR_-\nMinimum checkpoint is an independently saved trusted file; '-' explicitly disables rollback detection on read/recover only. Never mutate an archive-enabled source through non-PITR commands. Recovery always creates a new independently encrypted database.";

pub(super) fn run(a:&[String],live:Option<&Secrets>)->Result<()>{
    let cmd=arg(a,1)?;
    match cmd{
        "pitr-key-generate"=>{
            if live.is_some()||a.len()!=3{return Err(invalid("pitr-key-generate NEW_ARCHIVE_KEY_FILE"));}
            // Existing audited random private-file helper; no overwrite.
            super::managed_key_generate(arg(a,2)?)
        },
        "pitr-inspect"|"pitr-checkpoint"=>{
            let expected=if cmd=="pitr-inspect"{5}else{6};
            if live.is_some()||a.len()!=expected{return Err(invalid("pitr-inspect/checkpoint ARCHIVE KEY_FILE MINIMUM_OR_- [NEW_CHECKPOINT]"));}
            let archive=arg(a,2)?;let k=key(arg(a,3)?)?;let min=min_checkpoint(arg(a,4)?,true)?;
            let i=pitr::inspect(archive,&k,min)?;
            println!("base_generation={} head_generation={} archive_identity={} database_identity={} segments={} page_size={} pages={} archive_bytes={} format_version={}",i.base_generation,i.head.generation,hex(&i.head.archive_identity),hex(&i.head.database_identity),i.segments,i.page_size,i.pages,i.archive_bytes,i.format_version);
            if let (Some(base),Some(head))=(i.base_recorded_ms,i.head_recorded_ms){println!("base_recorded_ms={base} head_recorded_ms={head} archive_format=ATPITR02");}
            else{println!("archive_format=ATPITR01 recorded_time=unavailable");}
            if cmd=="pitr-checkpoint"{let path=Path::new(arg(a,5)?);outside_archive(archive,path)?;save_checkpoint(fresh_checkpoint(path)?,path,i.head)?;}
            Ok(())
        },
        "pitr-checkpoint-at"=>{
            if live.is_some()||a.len()!=7{return Err(invalid("pitr-checkpoint-at ARCHIVE KEY_FILE TRUSTED_MINIMUM GENERATION NEW_CHECKPOINT"));}
            let archive=arg(a,2)?;let k=key(arg(a,3)?)?;
            let min=min_checkpoint(arg(a,4)?,false)?.ok_or(invalid("independent checkpoint required"))?;
            let generation=num(a.get(5))?;let path=Path::new(arg(a,6)?);outside_archive(archive,path)?;
            let staged=fresh_checkpoint(path)?;let cp=pitr::archive_checkpoint_at(archive,&k,min,generation)?;
            save_checkpoint(staged,path,cp)
        },
        "pitr-export-bundle"|"pitr-import-bundle"=>{
            if live.is_some()||a.len()!=8{return Err(invalid("pitr-export/import-bundle ARCHIVE_OR_REPLICA KEY_FILE PREVIOUS_OR_- TARGET_CHECKPOINT BUNDLE MAX_BYTES"));}
            let dir=arg(a,2)?;let k=key(arg(a,3)?)?;
            let previous=if arg(a,4)?=="-"{None}else{min_checkpoint(arg(a,4)?,false)?};
            let target=min_checkpoint(arg(a,5)?,false)?.ok_or(invalid("independent target checkpoint required"))?;
            let bundle=arg(a,6)?;let max_bytes=num(a.get(7))?;
            let report=if cmd=="pitr-export-bundle"{pitr::export_archive_bundle(dir,bundle,&k,previous,target,max_bytes)?}
                else{pitr::import_archive_bundle(dir,bundle,&k,previous,target,max_bytes)?};
            println!("replica_target_generation={} segments={} bundle_bytes={} archive_identity={} database_identity={}",
                report.target.generation,report.segments,report.bundle_bytes,hex(&report.target.archive_identity),hex(&report.target.database_identity));
            Ok(())
        },
        "pitr-select-time"=>{
            if live.is_some()||a.len()!=6{return Err(invalid("pitr-select-time ARCHIVE KEY_FILE UNIX_MILLISECONDS MINIMUM_OR_-"));}
            let archive=arg(a,2)?;let k=key(arg(a,3)?)?;let target=num(a.get(4))?;let min=min_checkpoint(arg(a,5)?,true)?;
            let r=pitr::select_recorded_time(archive,&k,min,target)?;
            println!("selected_generation={} selected_recorded_ms={} base_recorded_ms={} head_generation={} head_recorded_ms={}",
                r.selected.generation,r.selected_recorded_ms,r.base_recorded_ms,r.head.generation,r.head_recorded_ms);
            Ok(())
        },
        "pitr-recover"|"pitr-recover-time"=>{
            if a.len()!=7{return Err(invalid("pitr-recover[-time] ARCHIVE KEY_FILE GENERATION_OR_UNIX_MILLISECONDS NEW_FILE MINIMUM_OR_-; encrypted prefix is destination credential"));}
            let dst=live.ok_or(invalid("encrypted destination prefix required"))?;
            let archive=arg(a,2)?;let k=key(arg(a,3)?)?;independent(dst,&k)?;
            let generation=num(a.get(4))?;let destination=native_path(arg(a,5)?)?;outside_archive(archive,Path::new(destination))?;let min=min_checkpoint(arg(a,6)?,true)?;
            let r=if cmd=="pitr-recover-time"{pitr::recover_recorded_time(archive,destination,generation,&k,min,&dst.password,dst.key())?}
                else{pitr::recover(archive,destination,generation,&k,min,&dst.password,dst.key())?};
            println!("recovered_generation={} archive_head={} verified_tables={} verified_rows={} destination_identity={} logical_bytes={} physical_bytes={}; NEW database only",r.selected.generation,r.archive_head.generation,r.tables,r.records,hex(&r.destination_identity),r.logical_bytes,r.physical_bytes);
            if let (Some(selected),Some(head))=(r.selected_recorded_ms,r.head_recorded_ms){println!("selected_recorded_ms={selected} head_recorded_ms={head}");}
            Ok(())
        },
        "pitr-init"|"rel-pitr-init"=>{
            if a.len()!=6{return Err(invalid("pitr-init FILE ARCHIVE KEY_FILE NEW_CHECKPOINT"));}
            let live=live.ok_or(invalid("encrypted source prefix required"))?;
            let file=native_path(arg(a,2)?)?;let archive=arg(a,3)?;let k=key(arg(a,4)?)?;independent(live,&k)?;
            let path=Path::new(arg(a,5)?);outside_archive(archive,path)?;let staged=fresh_checkpoint(path)?;
            let cp=if cmd=="pitr-init"{
                let mut db=JournalDb::open(file,&live.password,live.key())?;
                pitr::create_raw_archive(&mut db,archive,&k)?
            }else{
                let mut db=RelDb::open_encrypted_journaled(file,&live.password,live.key())?;
                pitr::create_relational_archive(&mut db,archive,&k)?
            };
            save_checkpoint(staged,path,cp)
        },
        "pitr-put"|"pitr-delete"|"rel-pitr-sql"|"rel-pitr-sql-file"=>{
            let expected=if cmd=="pitr-put"{9}else{8};
            if a.len()!=expected{return Err(invalid("PITR write FILE ARCHIVE KEY_FILE MINIMUM NEW_CHECKPOINT ARG [VALUE]"));}
            let live=live.ok_or(invalid("encrypted source prefix required"))?;
            let file=native_path(arg(a,2)?)?;let archive=arg(a,3)?;let k=key(arg(a,4)?)?;independent(live,&k)?;
            let minimum=min_checkpoint(arg(a,5)?,false)?;
            let path=Path::new(arg(a,6)?);outside_archive(archive,path)?;let staged=fresh_checkpoint(path)?;
            let cp=if cmd.starts_with("rel-"){
                let script=if cmd=="rel-pitr-sql"{arg(a,7)?.to_owned()}else{
                    let mut s=String::new();fs::File::open(arg(a,7)?)?.take(1024*1024+1).read_to_string(&mut s)?;
                    if s.len()>1024*1024{return Err(invalid("SQL script exceeds 1 MiB"));}s
                };
                let mut db=pitr::open_relational_database(file,&live.password,live.key(),archive,&k,minimum)?;
                let stdout=io::stdout();let mut out=stdout.lock();
                // Don't report transaction success before independently saved
                // checkpoint publication; the post-commit callback is advisory.
                atomdb::sql::execute_script(&mut db,&script,|event|{
                    if matches!(event,atomdb::sql::Event::Transaction(_)){Ok(())}else{render_sql_event(&mut out,event)}
                })?;
                pitr::relational_checkpoint(&db)?
            }else{
                let id=num(a.get(7))?;
                let mut db=pitr::open_raw_database(file,&live.password,live.key(),archive,&k,minimum)?;
                if cmd=="pitr-put"{db.put(id,arg(a,8)?.as_bytes())?;}else{db.delete(id)?;}
                pitr::raw_checkpoint(&db)?
            };
            save_checkpoint(staged,path,cp)
        },
        _=>Err(invalid("unknown PITR command")),
    }
}
