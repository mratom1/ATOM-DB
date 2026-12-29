#![cfg(target_os="linux")]
use atomdb::process_hardening::{self,Policy};
use std::process::Command;

#[test]
#[ignore="explicitly invoked in isolated subprocess"]
fn hardening_child(){
    let mode=std::env::var("ATOMDB_TEST_HARDENING_MODE").unwrap();
    match mode.as_str(){
        "core"=>{
            let s=process_hardening::apply_from_environment().unwrap().unwrap();
            assert!(s.core_limit_zero&&s.not_dumpable&&!s.memory_locked);
            let mut limit=std::mem::MaybeUninit::<libc::rlimit>::uninit();
            assert_eq!(unsafe{libc::getrlimit(libc::RLIMIT_CORE,limit.as_mut_ptr())},0);
            let limit=unsafe{limit.assume_init()};assert_eq!(limit.rlim_cur,0);assert_eq!(limit.rlim_max,0);
            assert_eq!(unsafe{libc::prctl(libc::PR_GET_DUMPABLE,0 as libc::c_ulong,0 as libc::c_ulong,0 as libc::c_ulong,0 as libc::c_ulong)},0);
            println!("verified kernel core limit and dumpability");
        }
        "strict-denied"=>{
            // Set the subprocess's soft and hard limit to zero to make the
            // failure deterministic without modifying any host settings.
            let limit=libc::rlimit{rlim_cur:0,rlim_max:0};
            assert_eq!(unsafe{libc::setrlimit(libc::RLIMIT_MEMLOCK,&limit)},0);
            assert!(process_hardening::apply(Policy::Strict{minimum_locked_bytes:128*1024*1024}).is_err());
            println!("strict denied; no successful memory lock claimed");
        }
        _=>panic!("unknown fixture"),
    }
}
#[test]
fn process_hardening_kernel_controls_and_strict_fail_closed(){
    for mode in ["core","strict-denied"]{
        let output=Command::new(std::env::current_exe().unwrap()).args(["--exact","hardening_child","--ignored","--nocapture"])
            .env("ATOMDB_TEST_HARDENING_MODE",mode).env("ATOMDB_PROCESS_HARDENING","core")
            .output().unwrap();
        assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));
        println!("{}",String::from_utf8_lossy(&output.stdout));
    }
}
