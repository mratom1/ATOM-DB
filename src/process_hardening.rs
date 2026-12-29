//! Explicit process bootstrap hardening. Hostile privileged administrators,
//! hibernation, DMA and physical compromise are outside this boundary.
//! Apply before loading credentials or starting any worker threads.
use crate::{Error,Result};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Policy{
    /// Linux core dump limit zero and process dumpability disabled.
    Core,
    /// Also lock current and future pages; fail closed on insufficient
    /// RLIMIT_MEMLOCK or kernel refusal. Configure budget for actual workload.
    Strict { minimum_locked_bytes:u64 },
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Status{
    pub core_limit_zero:bool,
    pub not_dumpable:bool,
    pub memory_locked:bool,
}
pub const DEFAULT_MINIMUM_LOCKED_BYTES:u64=128*1024*1024;

#[cfg(target_os="linux")]
fn os_error()->Error{Error::Io(std::io::Error::last_os_error())}

#[cfg(target_os="linux")]
pub fn apply(policy:Policy)->Result<Status>{
    // Preflight before any irreversible process-local limit change.
    if let Policy::Strict{minimum_locked_bytes}=policy{
        if minimum_locked_bytes<DEFAULT_MINIMUM_LOCKED_BYTES{
            return Err(Error::Invalid("strict memory lock budget must be at least 128 MiB"));
        }
        let mut limit=std::mem::MaybeUninit::<libc::rlimit>::uninit();
        // SAFETY: initialized by successful kernel call.
        if unsafe{libc::getrlimit(libc::RLIMIT_MEMLOCK,limit.as_mut_ptr())}!=0{return Err(os_error());}
        let limit=unsafe{limit.assume_init()};
        if (limit.rlim_cur as u128)<minimum_locked_bytes as u128{
            return Err(Error::Invalid("insufficient RLIMIT_MEMLOCK for requested strict policy"));
        }
    }
    let zero=libc::rlimit{rlim_cur:0,rlim_max:0};
    // SAFETY: fixed scalar arguments and pointer to correctly initialized struct.
    if unsafe{libc::setrlimit(libc::RLIMIT_CORE,&zero)}!=0{return Err(os_error());}
    if unsafe{libc::prctl(libc::PR_SET_DUMPABLE,0 as libc::c_ulong,0 as libc::c_ulong,0 as libc::c_ulong,0 as libc::c_ulong)}!=0{return Err(os_error());}
    let mut core=std::mem::MaybeUninit::<libc::rlimit>::uninit();
    if unsafe{libc::getrlimit(libc::RLIMIT_CORE,core.as_mut_ptr())}!=0{return Err(os_error());}
    let core=unsafe{core.assume_init()};
    if core.rlim_cur!=0||core.rlim_max!=0||unsafe{libc::prctl(libc::PR_GET_DUMPABLE,0 as libc::c_ulong,0 as libc::c_ulong,0 as libc::c_ulong,0 as libc::c_ulong)}!=0{
        return Err(Error::Invalid("failed to verify process dump protection"));
    }
    let memory_locked=matches!(policy,Policy::Strict{..});
    if memory_locked&&unsafe{libc::mlockall(libc::MCL_CURRENT|libc::MCL_FUTURE)}!=0{
        // Core protection remains enabled, but caller must not continue a
        // service under a partially applied strict policy.
        return Err(os_error());
    }
    Ok(Status{core_limit_zero:true,not_dumpable:true,memory_locked})
}
#[cfg(not(target_os="linux"))]
pub fn apply(_policy:Policy)->Result<Status>{Err(Error::Invalid("process hardening policy currently supported on Linux only"))}

/// Server CLI calls this before credentials. No environment variable means
/// no policy change, to preserve embedded/server compatibility. Unknown
/// or unsupported explicit policies are errors, never silent downgrade.
pub fn apply_from_environment()->Result<Option<Status>>{
    let value=match std::env::var("ATOMDB_PROCESS_HARDENING"){
        Ok(v)=>v,Err(std::env::VarError::NotPresent)=>return Ok(None),
        Err(_)=>return Err(Error::Invalid("invalid process hardening environment")),
    };
    let policy=match value.as_str(){
        "core"=>Policy::Core,
        "strict"=>{
            let minimum=match std::env::var("ATOMDB_MIN_MEMLOCK_BYTES"){
                Ok(v)=>v.parse().map_err(|_|Error::Invalid("invalid memlock byte budget"))?,
                Err(std::env::VarError::NotPresent)=>DEFAULT_MINIMUM_LOCKED_BYTES,
                Err(_)=>return Err(Error::Invalid("invalid memlock environment")),
            };
            Policy::Strict{minimum_locked_bytes:minimum}
        }
        _=>return Err(Error::Invalid("process hardening must be core or strict")),
    };
    apply(policy).map(Some)
}
