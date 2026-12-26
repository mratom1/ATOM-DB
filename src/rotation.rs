//! Explicit credential/KEK rewrap and torn-slot recovery. This does not
//! rotate or revoke a previously copied data-encryption key.
pub use crate::rotatable_envelope::CredentialStatus;
use crate::{Db,Error,Result,DEFAULT_CACHE,VERSION,REL_VERSION,encrypted_file::Backing};
use std::{collections::{BTreeMap,BTreeSet},path::Path};
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct CredentialSlotCandidate{
    pub slot:u8,pub generation:u64,pub mode:u32,pub page_size:u32,
}
pub fn inspect_slots(path:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)->Result<[Option<CredentialSlotCandidate>;2]>{
    let result=Backing::inspect_rotatable_slots(path.as_ref(),password,key)?;
    Ok([result[0].map(|m|CredentialSlotCandidate{slot:0,generation:m.generation,mode:m.mode,page_size:m.ps}),
        result[1].map(|m|CredentialSlotCandidate{slot:1,generation:m.generation,mode:m.mode,page_size:m.ps})])
}
#[derive(Clone,Copy,Debug)]
pub struct CredentialRecoveryReport{
    pub selected_slot:u8,pub selected_credential_generation:u64,pub selected_data_generation:u64,
    pub possible_later_loss:bool,pub copy:crate::compact::EncryptedCompactReport,
}
fn selected(source:&Path,mode:crate::recovery::DatabaseMode,slot:u8,generation:u64,data_generation:u64,password:&[u8],key:Option<&[u8;32]>)->Result<Db>{
    let native=match mode{crate::recovery::DatabaseMode::Raw=>VERSION,crate::recovery::DatabaseMode::Relational=>REL_VERSION};
    let mut file=Backing::open_rotatable_selected(source,native,password,key,slot,generation)?;
    let (_,candidates)=crate::recovery::inspect_file(&mut file,mode)?;
    let m=*candidates.iter().flatten().find(|m|m.generation==data_generation).ok_or(Error::Invalid("selected data generation not authenticated"))?;
    Ok(Db{file,m,poisoned:false,header_degraded:true,cache:BTreeMap::new(),cache_lru:BTreeSet::new(),cache_clock:0,
        cache_pages:DEFAULT_CACHE/m.ps as usize,dirty_budget_pages:DEFAULT_CACHE/m.ps as usize,cache_hits:0,cache_misses:0,
        #[cfg(unix)]
        pitr:None})
}
pub fn recover_raw(source:impl AsRef<Path>,destination:impl AsRef<Path>,slot:u8,credential_generation:u64,data_generation:u64,password:&[u8],key:Option<&[u8;32]>,dest_password:&[u8],dest_key:Option<&[u8;32]>)->Result<CredentialRecoveryReport>{
    crate::journal::ensure_no_pitr_association(source.as_ref())?;
    crate::backup::require_new(destination.as_ref())?;
    let mut db=selected(source.as_ref(),crate::recovery::DatabaseMode::Raw,slot,credential_generation,data_generation,password,key)?;
    crate::journal::ensure_no_pitr_association(source.as_ref())?;
    let copy=crate::compact::recover_raw_snapshot_rotatable(&mut db,destination.as_ref(),dest_password,dest_key)?;
    Ok(CredentialRecoveryReport{selected_slot:slot,selected_credential_generation:credential_generation,selected_data_generation:data_generation,possible_later_loss:true,copy})
}
pub fn recover_relational(source:impl AsRef<Path>,destination:impl AsRef<Path>,slot:u8,credential_generation:u64,data_generation:u64,password:&[u8],key:Option<&[u8;32]>,dest_password:&[u8],dest_key:Option<&[u8;32]>)->Result<CredentialRecoveryReport>{
    crate::journal::ensure_no_pitr_association(source.as_ref())?;
    crate::backup::require_new(destination.as_ref())?;
    let db=selected(source.as_ref(),crate::recovery::DatabaseMode::Relational,slot,credential_generation,data_generation,password,key)?;
    crate::journal::ensure_no_pitr_association(source.as_ref())?;
    let mut rel=crate::relational::RelDb::from_db(db)?;
    let copy=crate::compact::recover_relational_snapshot_rotatable(&mut rel,destination.as_ref(),dest_password,dest_key)?;
    Ok(CredentialRecoveryReport{selected_slot:slot,selected_credential_generation:credential_generation,selected_data_generation:data_generation,possible_later_loss:true,copy})
}
#[cfg(test)]
pub(crate) fn crash_at(stage:&str){
    if std::env::var("ATOMDB_ROTATION_TEST_CRASH").as_deref()==Ok(stage){std::process::abort();}
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::{fs,process::Command};
    const OLD:&[u8]=b"fixture old";
    const NEW:&[u8]=b"fixture new";
    #[test]
    #[ignore="intentional child abortion"]
    fn rotation_crash_child(){
        let p=std::env::var_os("ATOMDB_ROTATION_TEST_PATH").unwrap();
        let mut db=Db::open_encrypted(&p,OLD,None).unwrap();
        db.rotate_credentials(NEW,None).unwrap();
        panic!("crash not triggered");
    }
    #[test]
    fn actual_process_abort_after_first_and_second_synced_slot(){
        for stage in ["first_slot","second_slot"]{
            let dir=tempfile::tempdir().unwrap();let p=dir.path().join("rot.atomdb");
            let mut db=Db::create_encrypted_rotatable(&p,4096,OLD,None).unwrap();
            db.put(1,b"base").unwrap();let before_data=db.stats().unwrap().generation;drop(db);
            let before=fs::read(&p).unwrap();
            let rc=Command::new(std::env::current_exe().unwrap()).args(["--exact","rotation::tests::rotation_crash_child","--ignored"])
                .env("ATOMDB_ROTATION_TEST_PATH",&p).env("ATOMDB_ROTATION_TEST_CRASH",stage).current_dir(dir.path()).status().unwrap();
            assert!(!rc.success());
            let after=fs::read(&p).unwrap();assert_eq!(&before[4096..],&after[4096..]);
            assert!(Db::open_encrypted(&p,OLD,None).is_err());
            let mut db=Db::open_encrypted(&p,NEW,None).unwrap();
            assert_eq!(db.stats().unwrap().generation,before_data);
            let status=db.credential_status().unwrap().unwrap();assert_eq!(status.generation,1);
            assert_eq!(status.redundant,stage=="second_slot");
            assert_eq!(db.get(1).unwrap().unwrap(),b"base");
            if stage=="first_slot"{
                drop(db);
                let old_slots=inspect_slots(&p,OLD,None).unwrap();
                assert!(old_slots.iter().flatten().any(|m|m.generation==0));
                let mut db=Db::open_encrypted(&p,NEW,None).unwrap();
                let status=db.rotate_credentials(NEW,None).unwrap();
                assert_eq!(status.generation,2);assert!(status.redundant);drop(db);
                assert!(inspect_slots(&p,OLD,None).unwrap().iter().all(Option::is_none));
            }
        }
    }
}
