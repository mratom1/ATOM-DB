//! Explicit trusted-local AUTH3 activation barrier. Neither a remote database
//! administrator nor a login key implicitly obtains this operator capability.
use super::{State,Backend,Role,Users,Error,Result,hex_auth};
use aws_lc_rs::digest::{SHA256,digest};
use std::{collections::{BTreeMap,BTreeSet},net::{IpAddr,Ipv4Addr},path::Path,sync::{Arc,Weak,TryLockError,atomic::{AtomicBool,Ordering}},thread,time::{Duration,Instant}};

#[cfg(unix)]
use super::account_activation::{AccountActivationCheckpoint,AccountActivationJournal,PersistError,MAX_PREVIOUS_CONFIGURATIONS,MAX_RETIRED_KEYS};
#[cfg(not(unix))]
const MAX_PREVIOUS_CONFIGURATIONS:usize=65_536;
#[cfg(not(unix))]
const MAX_RETIRED_KEYS:usize=65_536;

/// Canonical AUTH3 configuration and session epoch. With optional durable
/// activation, the epoch survives a verified restart; otherwise process-local.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct AccountConfigurationStatus{
    pub epoch:u64,
    pub fingerprint:[u8;32],
}
/// Capability handed only to the trusted process operator. It cannot be
/// acquired by a remote client and does not retain the database after close.
#[derive(Clone)]
pub struct AccountReloadHandle{state:Weak<State>}

struct Pending<'a>(&'a AtomicBool);
impl Drop for Pending<'_>{fn drop(&mut self){self.0.store(false,Ordering::Release);}}

fn require_admin(users:&Users)->Result<()>{
    users.validate_key_store(true)?;
    if !users.users.values().any(|u|u.role==Role::Admin){
        return Err(Error::Invalid("live AUTH3 configuration requires at least one administrator"));
    }
    Ok(())
}
fn keys(users:&Users)->Result<BTreeMap<[u8;32],String>>{
    let mut result=BTreeMap::new();
    for (name,user) in &users.users{
        let key=user.signing_key.as_ref().ok_or(Error::Invalid("missing AUTH3 login key"))?;
        let hash:[u8;32]=digest(&SHA256,key).as_ref().try_into().unwrap();
        if result.insert(hash,name.clone()).is_some(){return Err(Error::Invalid("duplicate AUTH3 key fingerprint"));}
    }
    Ok(result)
}
#[cfg(unix)]
pub(super) fn attach_durable(state:&Arc<State>,dir:&Path,key:&[u8;32],minimum:Option<AccountActivationCheckpoint>)->Result<AccountActivationCheckpoint>{
    let _serial=state.auth.reload_lock.lock().map_err(|_|Error::Poisoned)?;
    if state.auth.failed_closed.load(Ordering::Acquire)||state.auth.stopped.load(Ordering::Acquire){return Err(Error::Poisoned);}
    state.auth.pending.store(true,Ordering::Release);let _pending=Pending(&state.auth.pending);
    let mut g=state.auth.current.write().map_err(|_|Error::Poisoned)?;
    require_admin(&g.users)?;
    if g.epoch!=1||!g.previous.is_empty()||!g.retired_keys.is_empty()||g.durable.is_some(){
        return Err(Error::Invalid("attach durable AUTH3 activation before any other activation"));
    }
    let (journal,history)=AccountActivationJournal::open(dir,key,minimum,&g.users)?;
    let head=journal.checkpoint();
    // Active keys must not have been retired in any durable predecessor.
    if keys(&g.users)?.keys().any(|k|history.retired_keys.contains(k)){
        return Err(Error::Corrupt("AUTH3 activation head contains retired login key"));
    }
    g.epoch=head.epoch;g.previous=history.previous;g.retired_keys=history.retired_keys;g.durable=Some(journal);
    Ok(head)
}
impl AccountReloadHandle{
    pub(super) fn new(state:&Arc<State>)->Result<Self>{
        if state.auth.failed_closed.load(Ordering::Acquire){return Err(Error::Poisoned);}
        let g=state.auth.current.read().map_err(|_|Error::Poisoned)?;
        require_admin(&g.users)?;
        Ok(Self{state:Arc::downgrade(state)})
    }
    /// Observe the exact currently active state, not a pending replacement.
    pub fn status(&self)->Result<AccountConfigurationStatus>{
        let state=self.state.upgrade().ok_or(Error::Invalid("server no longer running"))?;
        let g=state.auth.current.read().map_err(|_|Error::Poisoned)?;
        if state.auth.failed_closed.load(Ordering::Acquire){return Err(Error::Poisoned);}
        Ok(AccountConfigurationStatus{epoch:g.epoch,fingerprint:g.users.configuration_fingerprint()?})
    }
    /// Independently retain the latest authenticated chain record after
    /// successful activation. None means this server is ephemeral.
    #[cfg(unix)]
    pub fn durable_checkpoint(&self)->Result<Option<AccountActivationCheckpoint>>{
        let state=self.state.upgrade().ok_or(Error::Invalid("server no longer running"))?;
        let g=state.auth.current.read().map_err(|_|Error::Poisoned)?;
        if state.auth.failed_closed.load(Ordering::Acquire){return Err(Error::Poisoned);}
        Ok(g.durable.as_ref().map(|journal|journal.checkpoint()))
    }
    /// True after uncertain durable publication. All remote admissions are
    /// rejected until explicit stop/reopen using the authenticated head.
    pub fn is_failed_closed(&self)->bool{
        self.state.upgrade().is_some_and(|s|s.auth.failed_closed.load(Ordering::Acquire))
    }
    /// Indicates a reload barrier in progress; advisory observation only.
    /// A successful reload result, not this flag, acknowledges activation.
    pub fn is_pending(&self)->bool{
        self.state.upgrade().is_some_and(|s|s.auth.pending.load(Ordering::Acquire))
    }
    /// Advisory number of in-flight authentication acknowledgements and
    /// database operations holding this barrier. Not a durable authorization
    /// decision; use reload's success result for the revocation boundary.
    pub fn inflight(&self)->usize{
        self.state.upgrade().map_or(0,|s|s.auth.active.load(Ordering::Acquire))
    }
    /// Stage/activate a validated no-clobber file created by the account
    /// lifecycle tools, using compare-and-swap against the active fingerprint.
    /// The trusted operator is responsible for protecting the path, keeping
    /// its durable deployment configuration current and authenticating who is
    /// allowed to decide on new roles and credentials. No remote authority.
    ///
    /// New admissions are barred, all previous commands drain through their
    /// commit/response boundary, then the epoch and configuration change
    /// together. Old sessions and old in-progress key proofs cannot write
    /// after acknowledgement. Validation/drain/prepublication failure preserves
    /// the active configuration; uncertain durable publication poisons all
    /// admission until restart against the verified journal head.
    pub fn reload_from_file(&self,expected:[u8;32],replacement:impl AsRef<Path>)->Result<AccountConfigurationStatus>{
        self.reload_from_file_with_timeout(expected,replacement,Duration::from_secs(60))
    }
    /// Explicit drain timeout. No success or state change on timeout. An
    /// old command admitted before the failed attempt may still finish.
    pub fn reload_from_file_with_timeout(&self,expected:[u8;32],replacement:impl AsRef<Path>,drain_timeout:Duration)->Result<AccountConfigurationStatus>{
        if drain_timeout<Duration::from_millis(1)||drain_timeout>Duration::from_secs(3600){
            return Err(Error::Invalid("account reload drain timeout outside bounds"));
        }
        let state=self.state.upgrade().ok_or(Error::Invalid("server no longer running"))?;
        if state.auth.failed_closed.load(Ordering::Acquire){return Err(Error::Poisoned);}
        if state.auth.stopped.load(Ordering::Acquire){return Err(Error::Invalid("server stopped"));}
        let _serialized=match state.auth.reload_lock.try_lock(){
            Ok(lock)=>lock,
            Err(TryLockError::WouldBlock)=>return Err(Error::Invalid("another account reload is pending")),
            Err(TryLockError::Poisoned(_))=>return Err(Error::Poisoned),
        };
        if state.auth.failed_closed.load(Ordering::Acquire){return Err(Error::Poisoned);}
        let mut candidate=Users::load(replacement)?;
        require_admin(&candidate)?;
        let fingerprint=candidate.configuration_fingerprint()?;
        let candidate_keys=keys(&candidate)?;
        state.auth.pending.store(true,Ordering::Release);
        let _pending=Pending(&state.auth.pending);
        // The write lock waits for *all* commands that had already obtained
        // admission. No reads of subsequent network frames hold this lock.
        let deadline=Instant::now().checked_add(drain_timeout).ok_or(Error::Invalid("account reload deadline overflow"))?;
        let mut active=loop{
            if state.auth.stopped.load(Ordering::Acquire){return Err(Error::Invalid("server stopped during account reload"));}
            if Instant::now()>=deadline{return Err(Error::Invalid("account reload drain timeout; not activated"));}
            match state.auth.current.try_write(){
                Ok(g)=>break g,
                Err(TryLockError::Poisoned(_))=>return Err(Error::Poisoned),
                Err(TryLockError::WouldBlock)=>{
                    let remaining=deadline.checked_duration_since(Instant::now()).ok_or(Error::Invalid("account reload drain timeout; not activated"))?;
                    if remaining.is_zero(){return Err(Error::Invalid("account reload drain timeout; not activated"));}
                    thread::sleep(remaining.min(Duration::from_millis(5)));
                }
            }
        };
        if state.auth.stopped.load(Ordering::Acquire){return Err(Error::Invalid("server stopped during account reload"));}
        require_admin(&active.users)?;
        let old_fingerprint=active.users.configuration_fingerprint()?;
        if old_fingerprint!=expected{return Err(Error::Invalid("stale active AUTH3 fingerprint"));}
        if fingerprint==old_fingerprint||active.previous.contains(&fingerprint){
            return Err(Error::Invalid("previous or unchanged AUTH3 configuration"));
        }
        if candidate.db_identity!=active.users.db_identity{
            return Err(Error::Invalid("replacement AUTH3 store pinned to a different database"));
        }
        match &state.db{
            Backend::Raw(_) if candidate.users.values().any(|u|!u.tables.is_empty())=>
                return Err(Error::Invalid("relational ACL store not valid for raw server")),
            Backend::Relational(db)=>{
                if candidate.users.values().any(|u|u.role!=Role::Admin&&u.tables.is_empty()){
                    return Err(Error::Invalid("relational replacement requires explicit non-admin ACLs"));
                }
                // Resolve the ACL against actual stable table IDs while old
                // remote commands cannot mutate schema or use the database.
                candidate.resolve_tables(db)?;
            }
            Backend::Raw(_)=>(),
            #[cfg(all(unix,feature="server-pq"))]
            Backend::QuorumRaw(_) if candidate.users.values().any(|u|!u.tables.is_empty())=>
                return Err(Error::Invalid("relational ACL store not valid for quorum raw server")),
            #[cfg(all(unix,feature="server-pq"))]
            Backend::QuorumRaw(_)=>(),
        }
        let old_keys=keys(&active.users)?;
        // Detect moved keys in the same transition. Retired keys cannot be
        // reactivated by constructing a different AUTH3 file in this process.
        for (key,account) in &candidate_keys{
            if active.retired_keys.contains(key)||old_keys.get(key).is_some_and(|old|old!=account){
                return Err(Error::Invalid("retired or reassigned AUTH3 login key"));
            }
        }
        let retiring:BTreeSet<[u8;32]>=old_keys.keys().filter(|key|!candidate_keys.contains_key(*key)).copied().collect();
        if active.previous.len()>=MAX_PREVIOUS_CONFIGURATIONS||
            active.retired_keys.len().checked_add(retiring.len()).is_none_or(|n|n>MAX_RETIRED_KEYS){
            return Err(Error::Invalid("account reload history bound reached; maintain externally trusted state"));
        }
        let epoch=active.epoch.checked_add(1).ok_or(Error::Invalid("account epoch exhausted"))?;
        if state.auth.stopped.load(Ordering::Acquire){return Err(Error::Invalid("server stopped during account reload"));}
        // Audit is required before the all-or-nothing in-memory publication.
        // It contains no password verifiers, keys, SQL or user data.
        state.audit.log(IpAddr::V4(Ipv4Addr::LOCALHOST),"-","auth_reload",
            &format!("activate_epoch={epoch},fingerprint={}",hex_auth(&fingerprint)))?;
        #[cfg(unix)]
        if let Some(journal)=active.durable.as_mut(){
            match journal.append(old_fingerprint,epoch,fingerprint,&retiring){
                Ok(_)=>(),
                Err(PersistError::Before(e))=>return Err(e),
                Err(PersistError::Uncertain)=>{
                    // Disk head may have advanced; never re-admit old state.
                    state.auth.failed_closed.store(true,Ordering::Release);
                    let _=state.audit.log(IpAddr::V4(Ipv4Addr::LOCALHOST),"-","auth_reload","durable_publication_uncertain");
                    return Err(Error::Poisoned);
                },
            }
        }
        active.previous.insert(old_fingerprint);
        active.retired_keys.extend(retiring);
        active.users=Arc::new(candidate);active.epoch=epoch;
        Ok(AccountConfigurationStatus{epoch,fingerprint})
    }
}
