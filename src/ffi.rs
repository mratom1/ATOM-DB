//! Stable C ABI v1 for the independent embedded engine.
//! C callers must supply valid pointers for the explicitly declared lengths;
//! opaque numeric handles are registry tokens, never native pointers.
use crate::{Db, Error, MAX_VALUE, relational::{RelDb,Value}, sql::{self,Event}};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::c_void,
    panic::{catch_unwind,AssertUnwindSafe},
    ptr,
    slice,
    str,
    sync::{Arc,Mutex,OnceLock,TryLockError,atomic::{AtomicU64,Ordering}},
};

pub const ABI_VERSION:u32=1;
pub const OK:i32=0;
pub const NOT_FOUND:i32=1;
pub const INVALID:i32=2;
pub const IO:i32=3;
pub const CORRUPT:i32=4;
pub const EXISTS:i32=5;
pub const BUSY:i32=6;
pub const PANIC:i32=7;
pub const CANCELLED:i32=8;
pub const POISONED:i32=9;
pub const DENIED:i32=10;
pub const AUTH_REQUIRED:i32=11;
pub const RATE_LIMITED:i32=12;
pub const LIMIT:i32=13;
pub const CONFLICT:i32=14;

pub const CREATE:u32=1;
pub const RELATIONAL:u32=2;
pub const ENCRYPTED:u32=4;
pub const JOURNALED:u32=8;
pub const NULL:u32=0;
pub const INTEGER:u32=1;
pub const UNSIGNED:u32=2;
pub const REAL:u32=3;
pub const BOOLEAN:u32=4;
pub const TEXT:u32=5;
pub const BLOB:u32=6;
pub const UUID:u32=7;
pub const DECIMAL:u32=8;
pub const DATE:u32=9;
pub const TIME:u32=10;
pub const TIMESTAMP:u32=11;
pub const JSON:u32=12;
pub const BASE_TYPES:u64=0x7f;
pub const UUID_TYPES:u64=0xff;
pub const DECIMAL_TYPES:u64=0x1ff;
pub const TEMPORAL_TYPES:u64=0xfff;
pub const SUPPORTED_TYPES:u64=0x1fff;
fn allowed(mask:u64,tag:u32)->bool{1u64.checked_shl(tag).is_some_and(|bit|mask&bit!=0)}
pub const COLUMNS:u32=1;
pub const ROW:u32=2;
pub const AFFECTED:u32=3;
pub const TRANSACTION:u32=4;
const MAX_PATH:usize=32768;
const MAX_SQL:usize=1024*1024;
const MAX_PARAMS:usize=100000;

/// Values in callbacks borrow native bytes until callback returns.
/// Input values similarly borrow caller-owned bytes only during the call.
#[repr(C)]
#[derive(Clone,Copy)]
pub struct AtomValue{
    pub tag:u32,
    pub reserved:u32,
    pub integer:i64,
    pub unsigned:u64,
    pub real:f64,
    pub bytes:*const u8,
    pub len:usize,
}
impl AtomValue{
    fn new(tag:u32)->Self{Self{tag,reserved:0,integer:0,unsigned:0,real:0.0,bytes:ptr::null(),len:0}}
    fn text(s:&str)->Self{Self::bytes(TEXT,s.as_bytes())}
    fn bytes(tag:u32,b:&[u8])->Self{let mut x=Self::new(tag);x.bytes=b.as_ptr();x.len=b.len();x}
    fn from_value(v:&Value)->Self{
        match v{
            Value::Null=>Self::new(NULL),
            Value::Integer(n)=>{let mut x=Self::new(INTEGER);x.integer=*n;x},
            Value::Unsigned(n)=>{let mut x=Self::new(UNSIGNED);x.unsigned=*n;x},
            Value::Real(n)=>{let mut x=Self::new(REAL);x.real=*n;x},
            Value::Boolean(n)=>{let mut x=Self::new(BOOLEAN);x.unsigned=u64::from(*n);x},
            Value::Text(s)=>Self::text(s),
            Value::Blob(b)=>Self::bytes(BLOB,b),
            Value::Uuid(b)=>Self::bytes(UUID,b),
            Value::Decimal(d)=>Self::bytes(DECIMAL,d.as_bytes()),
            Value::Date(d)=>{let mut x=Self::new(DATE);x.integer=i64::from(d.days());x},
            Value::Time(d)=>{let mut x=Self::new(TIME);x.unsigned=d.micros();x},
            Value::Timestamp(d)=>{let mut x=Self::new(TIMESTAMP);x.integer=d.micros();x},
            Value::Json(j)=>Self::bytes(JSON,j.as_bytes()),
        }
    }
}
#[repr(C)]
pub struct AtomEvent{
    pub kind:u32,
    pub reserved:u32,
    pub values:*const AtomValue,
    pub count:usize,
    pub affected:u64,
}
pub type RawCallback=Option<unsafe extern "C" fn(*mut std::ffi::c_void,u64,*const u8,usize)->i32>;
pub type SqlCallback=Option<unsafe extern "C" fn(*mut std::ffi::c_void,*const AtomEvent)->i32>;

#[derive(Debug)]
struct FfiError{code:i32,detail:String}
type FResult<T>=std::result::Result<T,FfiError>;
fn failure(code:i32,detail:&str)->FfiError{FfiError{code,detail:detail.into()}}
impl From<Error> for FfiError{
    fn from(e:Error)->Self{
        let code=match &e{
            Error::NotFound=>NOT_FOUND,Error::Exists=>EXISTS,
            Error::Invalid(s) if *s=="database already locked"=>BUSY,
            Error::Invalid(_)=>INVALID,Error::Corrupt(_)=>CORRUPT,
            Error::Io(e) if e.kind()==std::io::ErrorKind::WouldBlock=>BUSY,
            Error::Io(_)=>IO,Error::Poisoned=>POISONED,
        };
        Self{code,detail:e.to_string()}
    }
}
thread_local!{static LAST_ERROR:RefCell<String>=const{RefCell::new(String::new())};}
fn set_error(s:String){LAST_ERROR.with(|e|*e.borrow_mut()=s.replace('\0'," "));}
fn boundary(op:impl FnOnce()->FResult<()>)->i32{
    match catch_unwind(AssertUnwindSafe(op)){
        Ok(Ok(()))=>{set_error(String::new());OK},
        Ok(Err(e))=>{set_error(e.detail);e.code},
        Err(_)=>{set_error("internal Rust panic; close the affected handle".into());PANIC},
    }
}

/// Handles are process-local monotonically allocated tokens. Registry lookup
/// never dereferences caller-provided handle values. In-flight operations keep
/// their Arc when close removes a token; concurrent use of the same handle
/// is refused with BUSY, including callback re-entry.
enum Database{Raw(Db),Rel(RelDb),#[cfg(unix)] Managed(crate::managed_rotation::ManagedRelDb),#[cfg(feature="server")] Remote(crate::server::RelClient)}
type Shared=Arc<Mutex<Database>>;
static REGISTRY:OnceLock<Mutex<BTreeMap<u64,Shared>>>=OnceLock::new();
static NEXT:AtomicU64=AtomicU64::new(1);
fn registry()->&'static Mutex<BTreeMap<u64,Shared>>{REGISTRY.get_or_init(||Mutex::new(BTreeMap::new()))}
fn register(db:Database)->FResult<u64>{
    let id=NEXT.fetch_update(Ordering::Relaxed,Ordering::Relaxed,|n|n.checked_add(1)).map_err(|_|failure(INVALID,"handle IDs exhausted"))?;
    let mut registry=registry().lock().map_err(|_|failure(PANIC,"handle registry poisoned"))?;
    registry.insert(id,Arc::new(Mutex::new(db)));Ok(id)
}
fn with_db<T>(handle:u64,op:impl FnOnce(&mut Database)->FResult<T>)->FResult<T>{
    let shared=registry().lock().map_err(|_|failure(PANIC,"handle registry poisoned"))?.get(&handle).cloned().ok_or_else(||failure(INVALID,"invalid or closed handle"))?;
    let mut db=match shared.try_lock(){
        Ok(guard)=>guard,
        Err(TryLockError::WouldBlock)=>return Err(failure(BUSY,"database handle busy")),
        Err(TryLockError::Poisoned(_))=>return Err(failure(POISONED,"database handle poisoned; close and reopen")),
    };
    op(&mut db)
}
fn with_raw<T>(handle:u64,op:impl FnOnce(&mut Db)->FResult<T>)->FResult<T>{
    with_db(handle,|db|match db{Database::Raw(d)=>op(d),_=>Err(failure(INVALID,"raw database handle required"))})
}
fn with_rel<T>(handle:u64,op:impl FnOnce(&mut RelDb)->FResult<T>)->FResult<T>{
    with_db(handle,|db|match db{Database::Rel(d)=>op(d),#[cfg(unix)] Database::Managed(m)=>m.shared().managed_access_fallible(op),_=>Err(failure(INVALID,"relational database handle required"))})
}
unsafe fn read_bytes<'a>(p:*const u8,n:usize,max:usize)->FResult<&'a [u8]>{
    if n>max||n>isize::MAX as usize{return Err(failure(INVALID,"input byte length exceeds bound"));}
    if n==0{return Ok(&[]);}
    if p.is_null(){return Err(failure(INVALID,"null input buffer"));}
    Ok(unsafe{slice::from_raw_parts(p,n)})
}
unsafe fn read_utf8<'a>(p:*const u8,n:usize,max:usize)->FResult<&'a str>{
    str::from_utf8(unsafe{read_bytes(p,n,max)?}).map_err(|_|failure(INVALID,"input is not valid UTF-8"))
}

#[unsafe(no_mangle)]
pub extern "C" fn atomdb_abi_version()->u32{ABI_VERSION}
/// Embedded owner KEM capability: bit 0 detached DEK envelope, bit 1
/// mandatory ATOMENC3. Default non-PQ builds fail closed on these APIs.
#[unsafe(no_mangle)]
pub extern "C" fn atomdb_pq_owner_capability()->u32{if cfg!(feature="pq-identity"){3}else{0}}
/// New authenticated relational compression creation capability.
#[unsafe(no_mangle)]
pub extern "C" fn atomdb_pq_compression_capability()->u32{
    u32::from(cfg!(all(feature="pq-identity",feature="experimental-relational-lz4")))
}
#[unsafe(no_mangle)]
#[allow(unused_variables)]
pub unsafe extern "C" fn atomdb_pq_owner_keypair(public_out:*mut u8,public_len:usize,private_out:*mut u8,private_len:usize)->i32{
    boundary(||{
        #[cfg(not(feature="pq-identity"))] {Err(failure(INVALID,"PQ owner capability unavailable"))}
        #[cfg(feature="pq-identity")] {
            use crate::pq_dek_envelope::{OwnerKemKey,PUBLIC_KEY_BYTES,PRIVATE_KEY_BYTES};
            if public_out.is_null()||private_out.is_null()||public_len!=PUBLIC_KEY_BYTES||private_len!=PRIVATE_KEY_BYTES{
                return Err(failure(INVALID,"invalid PQ key output lengths"));
            }
            let a=public_out as usize;let b=private_out as usize;
            let a_end=a.checked_add(public_len).ok_or_else(||failure(INVALID,"PQ output range overflow"))?;
            let b_end=b.checked_add(private_len).ok_or_else(||failure(INVALID,"PQ output range overflow"))?;
            if a<b_end&&b<a_end{return Err(failure(INVALID,"overlapping PQ key outputs"));}
            let owner=OwnerKemKey::generate()?;let secret=owner.backup_private_key()?;
            if secret.len()!=private_len{return Err(failure(INVALID,"PQ private output length mismatch"));}
            unsafe{ptr::copy_nonoverlapping(owner.public_key().as_ptr(),public_out,public_len);
                ptr::copy_nonoverlapping(secret.as_ptr(),private_out,private_len);}
            Ok(())
        }
    })
}
/// New no-clobber mandatory PQ-only native file. 0=raw, 1=legacy relational,
/// 2=explicit adaptive-compression relational (new authenticated format).
#[unsafe(no_mangle)]
#[allow(unused_variables)]
pub unsafe extern "C" fn atomdb_pq_only_create(path:*const u8,path_len:usize,relational:u32,page_size:u32,
    public_key:*const u8,public_len:usize,out:*mut u64)->i32{
    boundary(||{
        if out.is_null(){return Err(failure(INVALID,"null handle output"));}
        unsafe{out.write(0);}
        #[cfg(not(feature="pq-identity"))] {Err(failure(INVALID,"PQ owner capability unavailable"))}
        #[cfg(feature="pq-identity")] {
            let p=unsafe{read_utf8(path,path_len,MAX_PATH)?};
            if p.is_empty()||p.contains('\0')||relational>2{return Err(failure(INVALID,"invalid PQ create arguments"));}
            let public=unsafe{read_bytes(public_key,public_len,crate::pq_dek_envelope::PUBLIC_KEY_BYTES)?};
            let ps=if page_size==0{4096}else{page_size};
            let db=match relational{
                0=>Database::Raw(Db::create_pq_only(p,ps,public)?),
                1=>Database::Rel(RelDb::create_pq_only(p,ps,public)?),
                2=>{
                    #[cfg(feature="experimental-relational-lz4")] {Database::Rel(RelDb::create_pq_only_compressed(p,ps,public)?)}
                    #[cfg(not(feature="experimental-relational-lz4"))] {return Err(failure(INVALID,"adaptive relational compression unavailable"));}
                }
                _=>unreachable!()
            };
            unsafe{out.write(register(db)?);}Ok(())
        }
    })
}
/// Open a mandatory PQ-only file with an explicit private owner credential
/// and independently retained exact anchor. Never falls back to a password.
#[unsafe(no_mangle)]
#[allow(unused_variables)]
pub unsafe extern "C" fn atomdb_pq_only_open_anchored(path:*const u8,path_len:usize,relational:u32,
    public_key:*const u8,public_len:usize,private_key:*const u8,private_len:usize,
    anchor:*const u8,anchor_len:usize,out:*mut u64)->i32{
    boundary(||{
        if out.is_null(){return Err(failure(INVALID,"null handle output"));}
        unsafe{out.write(0);}
        #[cfg(not(feature="pq-identity"))] {Err(failure(INVALID,"PQ owner capability unavailable"))}
        #[cfg(feature="pq-identity")] {
            let p=unsafe{read_utf8(path,path_len,MAX_PATH)?};
            if p.is_empty()||p.contains('\0')||relational>1{return Err(failure(INVALID,"invalid PQ open arguments"));}
            let public=unsafe{read_bytes(public_key,public_len,crate::pq_dek_envelope::PUBLIC_KEY_BYTES)?};
            let private=unsafe{read_bytes(private_key,private_len,crate::pq_dek_envelope::PRIVATE_KEY_BYTES)?};
            let anchor=crate::rollback_anchor::RollbackAnchor::from_bytes(unsafe{read_bytes(anchor,anchor_len,crate::rollback_anchor::ANCHOR_BYTES)?})?;
            let owner=crate::pq_dek_envelope::OwnerKemKey::from_raw(private,public)?;
            let db=if relational==1{Database::Rel(RelDb::open_pq_only_anchored(p,&owner,&anchor)?)}else{Database::Raw(Db::open_pq_only_anchored(p,&owner,&anchor)?)};
            unsafe{out.write(register(db)?);}Ok(())
        }
    })
}
/// Exact externally retainable encrypted committed anchor (112 bytes).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_capture_rollback_anchor(handle:u64,out:*mut u8,out_len:usize)->i32{
    boundary(||{
        if out.is_null()||out_len!=crate::rollback_anchor::ANCHOR_BYTES{return Err(failure(INVALID,"invalid anchor output size"));}
        with_db(handle,|db|{
            let anchor=match db{
                Database::Raw(d)=>d.capture_rollback_anchor()?,
                Database::Rel(d)=>d.capture_rollback_anchor()?,
                _=>return Err(failure(INVALID,"ordinary local raw/relational encrypted handle required")),
            };
            let bytes=anchor.to_bytes();unsafe{ptr::copy_nonoverlapping(bytes.as_ptr(),out,out_len);}Ok(())
        })
    })
}
#[unsafe(no_mangle)]
#[allow(unused_variables)]
pub unsafe extern "C" fn atomdb_pq_only_rotate(handle:u64,public_key:*const u8,public_len:usize,generation:*mut u64)->i32{
    boundary(||{
        if generation.is_null(){return Err(failure(INVALID,"null generation output"));}
        unsafe{generation.write(0);}
        #[cfg(not(feature="pq-identity"))] {Err(failure(INVALID,"PQ owner capability unavailable"))}
        #[cfg(feature="pq-identity")] {
            let public=unsafe{read_bytes(public_key,public_len,crate::pq_dek_envelope::PUBLIC_KEY_BYTES)?};
            with_db(handle,|db|{
                let status=match db{
                    Database::Raw(d)=>d.rotate_pq_owner(public)?,
                    Database::Rel(d)=>d.rotate_pq_owner(public)?,
                    _=>return Err(failure(INVALID,"ordinary PQ-only local handle required")),
                };
                unsafe{generation.write(status.generation);}Ok(())
            })
        }
    })
}
/// Verified fresh owner-DEK copy into a new destination; source remains
/// unchanged. Caller supplies the new local owner keypair for reopen proof.
#[unsafe(no_mangle)]
#[allow(unused_variables)]
pub unsafe extern "C" fn atomdb_pq_fresh_copy(handle:u64,path:*const u8,path_len:usize,
    public_key:*const u8,public_len:usize,private_key:*const u8,private_len:usize,anchor_out:*mut u8,anchor_len:usize)->i32{
    boundary(||{
        if anchor_out.is_null()||anchor_len!=crate::rollback_anchor::ANCHOR_BYTES{return Err(failure(INVALID,"invalid anchor output size"));}
        #[cfg(not(feature="pq-identity"))] {Err(failure(INVALID,"PQ owner capability unavailable"))}
        #[cfg(feature="pq-identity")] {
            let p=unsafe{read_utf8(path,path_len,MAX_PATH)?};
            if p.is_empty()||p.contains('\0'){return Err(failure(INVALID,"invalid PQ copy destination"));}
            let public=unsafe{read_bytes(public_key,public_len,crate::pq_dek_envelope::PUBLIC_KEY_BYTES)?};
            let private=unsafe{read_bytes(private_key,private_len,crate::pq_dek_envelope::PRIVATE_KEY_BYTES)?};
            let owner=crate::pq_dek_envelope::OwnerKemKey::from_raw(private,public)?;
            with_db(handle,|db|{
                let report=match db{
                    Database::Raw(d)=>crate::compact::pq_only_raw(d,p,&owner)?,
                    Database::Rel(d)=>crate::compact::pq_only_relational(d,p,&owner)?,
                    _=>return Err(failure(INVALID,"ordinary encrypted local database required")),
                };
                let a=report.anchor.to_bytes();unsafe{ptr::copy_nonoverlapping(a.as_ptr(),anchor_out,anchor_len);}Ok(())
            })
        }
    })
}
/// Required length including terminating NUL. If capacity is insufficient,
/// the copied text is truncated and NUL terminated. Null/0 queries length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_last_error(out:*mut u8,capacity:usize)->usize{
    catch_unwind(AssertUnwindSafe(||LAST_ERROR.with(|cell|{
        let s=cell.borrow();let required=s.len().saturating_add(1);
        if !out.is_null()&&capacity>0{
            let n=s.len().min(capacity-1);
            unsafe{ptr::copy_nonoverlapping(s.as_ptr(),out,n);out.add(n).write(0);}
        }
        required
    }))).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_open(
    path:*const u8,path_len:usize,flags:u32,page_size:u32,
    password:*const u8,password_len:usize,key:*const u8,key_len:usize,out:*mut u64
)->i32{
    boundary(||{
        if out.is_null(){return Err(failure(INVALID,"null output handle"));}
        unsafe{out.write(0);}
        if flags&!(CREATE|RELATIONAL|ENCRYPTED|JOURNALED)!=0{return Err(failure(INVALID,"unknown open flags"));}
        let path=unsafe{read_utf8(path,path_len,MAX_PATH)?};
        if path.is_empty()||path.contains('\0'){return Err(failure(INVALID,"invalid database path"));}
        let pw=unsafe{read_bytes(password,password_len,1024)?};
        let key_bytes=unsafe{read_bytes(key,key_len,32)?};
        let secret:Option<&[u8;32]>=if key_bytes.is_empty(){None}else{Some(key_bytes.try_into().map_err(|_|failure(INVALID,"key must contain exactly 32 bytes"))?)};
        let create=flags&CREATE!=0;let relational=flags&RELATIONAL!=0;let encrypted=flags&ENCRYPTED!=0;
        if encrypted==pw.is_empty()||(!encrypted&&secret.is_some()){return Err(failure(INVALID,"credential mode mismatch"));}
        if !create&&page_size!=0{return Err(failure(INVALID,"open requires page_size=0"));}
        let ps=if page_size==0{4096}else{page_size};
        let journaled=flags&JOURNALED!=0;
        if journaled&&(!relational||!encrypted){return Err(failure(INVALID,"journaled flag requires encrypted relational database"));}
        let db=match (relational,encrypted,create,journaled){
            (false,false,false,false)=>Database::Raw(Db::open(path)?),
            (false,false,true,false)=>Database::Raw(Db::create(path,ps)?),
            (false,true,false,false)=>Database::Raw(Db::open_encrypted(path,pw,secret)?),
            (false,true,true,false)=>Database::Raw(Db::create_encrypted(path,ps,pw,secret)?),
            (true,false,false,false)=>Database::Rel(RelDb::open(path)?),
            (true,false,true,false)=>Database::Rel(RelDb::create(path,ps)?),
            (true,true,false,false)=>Database::Rel(RelDb::open_encrypted(path,pw,secret)?),
            (true,true,true,false)=>Database::Rel(RelDb::create_encrypted(path,ps,pw,secret)?),
            (true,true,false,true)=>Database::Rel(RelDb::open_encrypted_journaled(path,pw,secret)?),
            (true,true,true,true)=>Database::Rel(RelDb::create_encrypted_journaled(path,ps,pw,secret)?),
            _=>return Err(failure(INVALID,"unsupported journal mode")),
        };
        let handle=register(db)?;
        unsafe{out.write(handle);}
        Ok(())
    })
}
/// Managed Unix relational storage capability (1 supported, 0 unavailable).
#[unsafe(no_mangle)]
pub extern "C" fn atomdb_managed_capability()->u32{u32::from(cfg!(unix))}
/// Open/create a journaled managed directory. Management key is distinct from
/// data credentials; optional 24-byte independently trusted minimum checkpoint.
#[unsafe(no_mangle)]
#[allow(unused_variables)]
pub unsafe extern "C" fn atomdb_managed_open(
    path:*const u8,path_len:usize,create:u32,page_size:u32,
    password:*const u8,password_len:usize,key:*const u8,key_len:usize,
    manager:*const u8,manager_len:usize,minimum:*const u8,minimum_len:usize,out:*mut u64
)->i32{
    boundary(||{
        if out.is_null(){return Err(failure(INVALID,"null output handle"));}
        unsafe{out.write(0);}
        #[cfg(not(unix))]
        {Err(failure(INVALID,"managed rotation requires Unix directory durability"))}
        #[cfg(unix)]
        {
            let path=unsafe{read_utf8(path,path_len,MAX_PATH)?};
            if path.is_empty()||path.contains('\0')||create>1||create==0&&page_size!=0{return Err(failure(INVALID,"invalid managed open arguments"));}
            let pw=unsafe{read_bytes(password,password_len,1024)?};
            let db_key=unsafe{read_bytes(key,key_len,32)?};
            let db_key=if db_key.is_empty(){None}else{Some(<&[u8;32]>::try_from(db_key).map_err(|_|failure(INVALID,"database key length"))?)};
            let manager=<&[u8;32]>::try_from(unsafe{read_bytes(manager,manager_len,32)?}).map_err(|_|failure(INVALID,"management key length"))?;
            let minimum=unsafe{read_bytes(minimum,minimum_len,24)?};
            let c=if minimum.is_empty(){None}else{
                if minimum.len()!=24||create!=0{return Err(failure(INVALID,"invalid minimum managed checkpoint"));}
                Some(crate::managed_rotation::ManagedCheckpoint::from_bytes(minimum)?)
            };
            let db=if create==1{crate::managed_rotation::ManagedRelDb::create(path,if page_size==0{4096}else{page_size},pw,db_key,manager)?}
                else{crate::managed_rotation::ManagedRelDb::open_with_checkpoint(path,pw,db_key,manager,c)?};
            let h=register(Database::Managed(db))?;unsafe{out.write(h);}Ok(())
        }
    })
}
#[unsafe(no_mangle)]
#[allow(unused_variables)]
pub unsafe extern "C" fn atomdb_managed_checkpoint(handle:u64,out:*mut u8,out_len:usize)->i32{
    boundary(||{
        if out.is_null()||out_len!=24{return Err(failure(INVALID,"checkpoint output must be 24 bytes"));}
        #[cfg(not(unix))]
        {Err(failure(INVALID,"managed rotation requires Unix directory durability"))}
        #[cfg(unix)]
        with_db(handle,|db|{
            let Database::Managed(m)=db else{return Err(failure(INVALID,"managed handle required"));};
            m.shared().stats()?;let c=m.checkpoint();
            unsafe{ptr::copy_nonoverlapping(c.to_bytes().as_ptr(),out,24);}
            Ok(())
        })
    })
}
/// Fresh data key, quiesced authenticated generation cutover. Expected epoch
/// makes uncertain caller retries explicit; failure can poison the active handle.
#[unsafe(no_mangle)]
#[allow(unused_variables)]
pub unsafe extern "C" fn atomdb_managed_rotate(handle:u64,expected_epoch:u64,
    password:*const u8,password_len:usize,key:*const u8,key_len:usize,new_epoch:*mut u64)->i32{
    boundary(||{
        if new_epoch.is_null(){return Err(failure(INVALID,"null output epoch"));}
        unsafe{new_epoch.write(0);}
        #[cfg(not(unix))]
        {Err(failure(INVALID,"managed rotation requires Unix directory durability"))}
        #[cfg(unix)]
        {
            let pw=unsafe{read_bytes(password,password_len,1024)?};
            let k=unsafe{read_bytes(key,key_len,32)?};
            let k=if k.is_empty(){None}else{Some(<&[u8;32]>::try_from(k).map_err(|_|failure(INVALID,"database key length"))?)};
            with_db(handle,|db|{
                let Database::Managed(m)=db else{return Err(failure(INVALID,"managed handle required"));};
                if m.checkpoint().epoch!=expected_epoch{return Err(failure(INVALID,"managed epoch changed; inspect before retry"));}
                let r=m.rotate_data_key(pw,k)?;
                unsafe{new_epoch.write(r.current.epoch);}Ok(())
            })
        }
    })
}

/// Write a consistent authenticated archive to a new destination. The
/// archive password/key are independent of live database credentials.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_rel_backup(handle:u64,path:*const u8,path_len:usize,password:*const u8,password_len:usize,key:*const u8,key_len:usize)->i32{
    boundary(||{
        let path=unsafe{read_utf8(path,path_len,MAX_PATH)?};
        if path.is_empty()||path.contains('\0'){return Err(failure(INVALID,"invalid archive path"));}
        let pw=unsafe{read_bytes(password,password_len,1024)?};
        let key_bytes=unsafe{read_bytes(key,key_len,32)?};
        let secret:Option<&[u8;32]>=if key_bytes.is_empty(){None}else{Some(key_bytes.try_into().map_err(|_|failure(INVALID,"key must contain exactly 32 bytes"))?)};
        with_rel(handle,|db|{crate::backup::relational(db,path,pw,secret)?;Ok(())})
    })
}
/// Verify archive and create a new encrypted database; never overwrite.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_restore_encrypted(source:*const u8,source_len:usize,dest:*const u8,dest_len:usize,archive_password:*const u8,archive_password_len:usize,archive_key:*const u8,archive_key_len:usize,db_password:*const u8,db_password_len:usize,db_key:*const u8,db_key_len:usize)->i32{
    boundary(||{
        let source=unsafe{read_utf8(source,source_len,MAX_PATH)?};let dest=unsafe{read_utf8(dest,dest_len,MAX_PATH)?};
        if source.is_empty()||dest.is_empty()||source.contains('\0')||dest.contains('\0'){return Err(failure(INVALID,"invalid restoration path"));}
        let a=unsafe{read_bytes(archive_password,archive_password_len,1024)?};let b=unsafe{read_bytes(db_password,db_password_len,1024)?};
        let ak=unsafe{read_bytes(archive_key,archive_key_len,32)?};let bk=unsafe{read_bytes(db_key,db_key_len,32)?};
        let ak=if ak.is_empty(){None}else{Some(ak.try_into().map_err(|_|failure(INVALID,"archive key must contain 32 bytes"))?)};
        let bk=if bk.is_empty(){None}else{Some(bk.try_into().map_err(|_|failure(INVALID,"database key must contain 32 bytes"))?)};
        crate::backup::restore_encrypted(source,dest,a,ak,b,bk)?;Ok(())
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn atomdb_close(handle:u64)->i32{
    boundary(||{
        let removed=registry().lock().map_err(|_|failure(PANIC,"handle registry poisoned"))?.remove(&handle);
        if removed.is_none(){return Err(failure(INVALID,"invalid or closed handle"));}
        drop(removed);Ok(())
    })
}
/// Bounded local embedded page/cache budgets; no format or durability changes.
/// Remote/managed shared handles cannot alter server/shared cache policy.
#[unsafe(no_mangle)]
pub extern "C" fn atomdb_configure_buffers(handle:u64,read_bytes:usize,dirty_bytes:usize)->i32{
    boundary(||with_db(handle,|db|{
        match db{
            Database::Raw(d)=>d.configure_buffers(read_bytes,dirty_bytes)?,
            Database::Rel(d)=>d.configure_buffers(read_bytes,dirty_bytes)?,
            _=>return Err(failure(INVALID,"buffer configuration requires an exclusive local database handle")),
        }
        Ok(())
    }))
}
/// Experimental opt-in reclamation on ordinary exclusive relational handles.
#[repr(C)]
pub struct AtomReuseStats{
    pub available:u64,pub reused_allocations:u64,pub refreshes:u64,
    pub promoted_after_commit:u64,pub bitmap_limited:u32,pub reserved:u32,
}
#[unsafe(no_mangle)]
pub extern "C" fn atomdb_enable_relational_reuse(handle:u64,bitmap_bytes:usize,free_page_limit:usize,refresh_growth_pages:u64)->i32{
    boundary(||with_db(handle,|db|match db{
        Database::Rel(d)=>{d.enable_page_reuse(crate::packed_reuse::ReusePolicy{bitmap_bytes,free_page_limit,refresh_growth_pages})?;Ok(())},
        _=>Err(failure(INVALID,"relational reuse requires an exclusive ordinary local handle")),
    }))
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_relational_reuse_stats(handle:u64,out:*mut AtomReuseStats)->i32{
    boundary(||{
        if out.is_null(){return Err(failure(INVALID,"missing reuse stats output"));}
        with_db(handle,|db|match db{
            Database::Rel(d)=>{let r=d.reuse_stats();unsafe{out.write(AtomReuseStats{available:r.available,reused_allocations:r.reused_allocations,refreshes:r.refreshes,promoted_after_commit:r.promoted_after_commit,bitmap_limited:u32::from(r.bitmap_limited),reserved:0})};Ok(())},
            _=>Err(failure(INVALID,"relational reuse stats require an exclusive ordinary local handle")),
        })
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_raw_put(handle:u64,key:u64,bytes:*const u8,len:usize)->i32{
    boundary(||{
        let data=unsafe{read_bytes(bytes,len,MAX_VALUE)?};
        with_raw(handle,|db|{db.put(key,data)?;Ok(())})
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_raw_get(handle:u64,key:u64,callback:RawCallback,user:*mut c_void)->i32{
    boundary(||{
        let callback=callback.ok_or_else(||failure(INVALID,"raw callback required"))?;
        with_raw(handle,|db|{
            let b=db.get(key)?.ok_or(Error::NotFound)?;
            let rc=unsafe{callback(user,key,b.as_ptr(),b.len())};
            if rc!=0{return Err(failure(CANCELLED,"raw callback cancelled"));}Ok(())
        })
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn atomdb_raw_delete(handle:u64,key:u64)->i32{
    boundary(||with_raw(handle,|db|{if !db.delete(key)?{return Err(Error::NotFound.into());}Ok(())}))
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_raw_scan(handle:u64,low:u64,high:u64,callback:RawCallback,user:*mut c_void)->i32{
    boundary(||{
        let callback=callback.ok_or_else(||failure(INVALID,"raw callback required"))?;
        with_raw(handle,|db|{
            let mut cancelled=false;
            db.scan(low,high,|k,b|{
                let rc=unsafe{callback(user,k,b.as_ptr(),b.len())};
                if rc!=0{cancelled=true;Ok(false)}else{Ok(true)}
            })?;
            if cancelled{return Err(failure(CANCELLED,"raw scan cancelled"));}
            Ok(())
        })
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_check(handle:u64,tables:*mut u64,records:*mut u64)->i32{
    boundary(||{
        if tables.is_null()||records.is_null()||tables==records{return Err(failure(INVALID,"invalid count output pointers"));}
        unsafe{tables.write(0);records.write(0);}
        with_db(handle,|db|{
            let (t,r)=match db{Database::Raw(d)=>(0,d.check()?),Database::Rel(d)=>d.check()?,#[cfg(unix)] Database::Managed(d)=>d.shared().check()?,#[cfg(feature="server")] Database::Remote(_)=>return Err(failure(INVALID,"local integrity check requires a local database handle"))};
            unsafe{tables.write(t);records.write(r);}Ok(())
        })
    })
}
/// Current committed native relational header generation (not a WAL LSN).
/// Embedded exclusive owner handle only; never reports speculative transaction state.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_relational_generation(handle:u64,generation:*mut u64)->i32{
    boundary(||{
        if generation.is_null(){return Err(failure(INVALID,"null generation output"));}
        unsafe{generation.write(0);}
        with_rel(handle,|db|{let value=db.stats()?.generation;unsafe{generation.write(value);}Ok(())})
    })
}
unsafe fn convert_params(params:*const AtomValue,count:usize,mask:u64)->FResult<Vec<Value>>{
    if count>MAX_PARAMS||count>isize::MAX as usize/std::mem::size_of::<AtomValue>(){return Err(failure(INVALID,"too many SQL bindings"));}
    if count==0{return Ok(Vec::new());}
    if params.is_null(){return Err(failure(INVALID,"null SQL bindings"));}
    let input=unsafe{slice::from_raw_parts(params,count)};
    let mut total=0usize;let mut values=Vec::with_capacity(count);
    for v in input{
        if v.reserved!=0{return Err(failure(INVALID,"SQL value reserved field must be zero"));}
        if !allowed(mask,v.tag){return Err(failure(INVALID,"SQL parameter type not negotiated"));}
        let n=if matches!(v.tag,TEXT|BLOB|UUID|DECIMAL|JSON){v.len}else{8};
        total=total.checked_add(n).ok_or_else(||failure(INVALID,"SQL binding length overflow"))?;
        if total>MAX_VALUE{return Err(failure(INVALID,"SQL binding bytes exceed 16 MiB"));}
        values.push(match v.tag{
            NULL=>Value::Null,INTEGER=>Value::Integer(v.integer),UNSIGNED=>Value::Unsigned(v.unsigned),
            REAL if v.real.is_finite()=>Value::Real(v.real),BOOLEAN if v.unsigned<=1=>Value::Boolean(v.unsigned==1),
            TEXT=>Value::Text(unsafe{read_utf8(v.bytes,v.len,MAX_VALUE)?}.to_owned()),
            BLOB=>Value::Blob(unsafe{read_bytes(v.bytes,v.len,MAX_VALUE)?}.to_vec()),
            UUID if v.len==16=>Value::Uuid(unsafe{read_bytes(v.bytes,v.len,16)?}.try_into().unwrap()),
            DECIMAL if v.len==17=>Value::Decimal(crate::relational::Decimal::from_bytes(unsafe{read_bytes(v.bytes,v.len,17)?}.try_into().unwrap())?),
            DATE=>Value::Date(crate::relational::Date::new(i32::try_from(v.integer).map_err(|_|failure(INVALID,"DATE day count overflow"))?)?),
            TIME=>Value::Time(crate::relational::Time::new(v.unsigned)?),
            TIMESTAMP=>Value::Timestamp(crate::relational::Timestamp::new(v.integer)?),
            JSON=>Value::Json(crate::relational::Json::parse(unsafe{read_utf8(v.bytes,v.len,crate::relational::MAX_JSON_BYTES)?})?),
            _=>return Err(failure(INVALID,"invalid SQL value tag or scalar")),
        });
    }
    Ok(values)
}
/// Streaming sorted input. Callback returns 0 for a row, 1 for EOF, any
/// other value for cancellation. It must fill id and all value slots with
/// buffers valid until the next callback or return from this API.
pub type BulkRowCallback=Option<unsafe extern "C" fn(*mut c_void,*mut u64,*mut AtomValue,usize)->i32>;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_bulk_insert_sorted(
    handle:u64,table:*const u8,table_len:usize,mask:u64,callback:BulkRowCallback,user:*mut c_void,inserted:*mut u64
)->i32{
    boundary(||{
        if inserted.is_null(){return Err(failure(INVALID,"missing bulk count output"));}
        unsafe{inserted.write(0);}
        let table=unsafe{read_utf8(table,table_len,63)?};
        if table.is_empty()||mask&!SUPPORTED_TYPES!=0||mask&BASE_TYPES!=BASE_TYPES{return Err(failure(INVALID,"invalid bulk table or type capability mask"));}
        let callback=callback.ok_or_else(||failure(INVALID,"bulk row callback required"))?;
        with_rel(handle,|db|{
            let mut tx=db.transaction()?;
            let schema=tx.table(table)?;
            if schema.rows!=0||!schema.indexes.is_empty(){return Err(failure(INVALID,"sorted bulk requires an empty unindexed table"));}
            let width=schema.schema.columns.len();
            let mut slots=vec![AtomValue::new(u32::MAX);width];
            let mut callback_error=None;let mut done=false;
            let rows=std::iter::from_fn(||{
                if done{return None;}
                slots.fill(AtomValue::new(u32::MAX));let mut id=0;
                let status=unsafe{callback(user,&mut id,slots.as_mut_ptr(),width)};
                if status==1{done=true;return None;}
                if status!=0{done=true;callback_error=Some(failure(CANCELLED,"bulk source cancelled"));return Some(Err(Error::Invalid("bulk source cancelled")));}
                match unsafe{convert_params(slots.as_ptr(),width,mask)}{
                    Ok(values)=>Some(Ok(crate::relational::Row{id,values})),
                    Err(e)=>{done=true;callback_error=Some(e);Some(Err(Error::Invalid("invalid bulk row")))}
                }
            });
            let result=tx.bulk_insert_sorted(table,rows);
            if let Some(e)=callback_error{return Err(e);}
            let count=result?;tx.commit()?;
            unsafe{inserted.write(count);}Ok(())
        })
    })
}
fn deliver_sql(callback:SqlCallback,user:*mut c_void,event:Event,cancelled:&mut bool,mask:u64)->crate::Result<()>{
    // Common-width result rows need no heap allocation for the borrowed ABI
    // descriptors. Negotiate every type exactly once, even without a callback.
    let mut inline=[AtomValue::new(NULL);32];
    let mut wide=Vec::new();
    let kind;let affected;
    let values:&[AtomValue]=match &event{
        Event::Row(row)=>{
            kind=ROW;affected=0;
            if row.len()<=inline.len(){
                for (dst,value) in inline.iter_mut().zip(row){
                    *dst=AtomValue::from_value(value);
                    if !allowed(mask,dst.tag){return Err(Error::Invalid("SQL result type not negotiated"));}
                }
                &inline[..row.len()]
            }else{
                wide.reserve(row.len());
                for value in row{
                    let v=AtomValue::from_value(value);
                    if !allowed(mask,v.tag){return Err(Error::Invalid("SQL result type not negotiated"));}
                    wide.push(v);
                }
                &wide
            }
        },
        Event::Columns(names)=>{
            kind=COLUMNS;affected=0;
            if names.len()<=inline.len(){
                for (dst,name) in inline.iter_mut().zip(names){*dst=AtomValue::text(name);}
                &inline[..names.len()]
            }else{wide.extend(names.iter().map(|s|AtomValue::text(s)));&wide}
        },
        Event::Affected(n)=>{kind=AFFECTED;affected=*n;&[]},
        Event::Transaction(s)=>{kind=TRANSACTION;affected=0;inline[0]=AtomValue::text(s);&inline[..1]},
    };
    let Some(cb)=callback else{return Ok(());};
    // The event owns all borrowed strings and binary data until after callback.
    let e=AtomEvent{kind,reserved:0,values:values.as_ptr(),count:values.len(),affected};
    let rc=unsafe{cb(user,&e)};
    // Final transaction notification happens after commit/rollback; it cannot
    // cancel an already resolved transaction, so ignore its return code.
    if rc!=0&&kind!=TRANSACTION{
        *cancelled=true;Err(Error::Invalid("SQL callback cancelled"))
    }else{Ok(())}
}
/// Read one local relational row by primary key, with one ROW callback.
/// No SQL parsing, transaction event or remote authorization bypass.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_relational_get(
    handle:u64,table:*const u8,table_len:usize,id:u64,mask:u64,
    callback:SqlCallback,user:*mut c_void
)->i32{
    boundary(||{
        let table=unsafe{read_utf8(table,table_len,63)?};
        if table.is_empty()||mask&BASE_TYPES!=BASE_TYPES||mask&!SUPPORTED_TYPES!=0||callback.is_none(){
            return Err(failure(INVALID,"invalid point lookup table, type mask or callback"));
        }
        with_rel(handle,|db|{
            let row=db.get(table,id).map_err(|e|match e{
                Error::NotFound=>failure(INVALID,"unknown relational table"),
                other=>other.into(),
            })?.ok_or_else(||failure(NOT_FOUND,"relational row not found"))?;
            let mut values=Vec::with_capacity(row.values.len()+1);
            values.push(Value::Unsigned(row.id));values.extend(row.values);
            let mut cancelled=false;
            let result=deliver_sql(callback,user,Event::Row(values),&mut cancelled,mask);
            if cancelled{return Err(failure(CANCELLED,"point lookup callback cancelled"));}
            result?;Ok(())
        })
    })
}
/// If binding count is zero, execute one atomic script. Otherwise execute one
/// typed prepared statement. The event callback streams provisional results.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_sql(
    handle:u64,sql_text:*const u8,sql_len:usize,params:*const AtomValue,param_count:usize,
    callback:SqlCallback,user:*mut c_void
)->i32{unsafe{sql_impl(handle,sql_text,sql_len,params,param_count,callback,user,BASE_TYPES,false)}}
/// Same struct layout as ABI v1, with explicitly opted-in extended typed values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_sql_v2(
    handle:u64,sql_text:*const u8,sql_len:usize,params:*const AtomValue,param_count:usize,
    callback:SqlCallback,user:*mut c_void
)->i32{unsafe{sql_impl(handle,sql_text,sql_len,params,param_count,callback,user,UUID_TYPES,false)}}
/// Explicit type capability negotiation: bit N accepts tag N. Old entry
/// points remain fixed to their historical supported type masks.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_sql_with_types(
    handle:u64,sql_text:*const u8,sql_len:usize,params:*const AtomValue,param_count:usize,
    accepted_type_mask:u64,callback:SqlCallback,user:*mut c_void
)->i32{unsafe{sql_impl(handle,sql_text,sql_len,params,param_count,callback,user,accepted_type_mask,false)}}
/// Embedded-only atomic typed batch with one native transaction; old
/// single-statement and read-only ABI entry points retain their behavior.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_sql_batch_with_types(
    handle:u64,sql_text:*const u8,sql_len:usize,params:*const AtomValue,param_count:usize,
    accepted_type_mask:u64,callback:SqlCallback,user:*mut c_void
)->i32{
    boundary(||{
        let text=unsafe{read_utf8(sql_text,sql_len,MAX_SQL)?};
        if accepted_type_mask&BASE_TYPES!=BASE_TYPES||accepted_type_mask&!SUPPORTED_TYPES!=0{
            return Err(failure(INVALID,"unsupported type capability mask"));
        }
        let values=unsafe{convert_params(params,param_count,accepted_type_mask)?};
        with_rel(handle,|db|{
            let mut cancelled=false;
            let result=sql::execute_local_atomic_batch(db,text,&values,
                |event|deliver_sql(callback,user,event,&mut cancelled,accepted_type_mask));
            if cancelled{return Err(failure(CANCELLED,"SQL callback cancelled before commit"));}
            result?;Ok(())
        })
    })
}
/// Exactly one parsed read-only query; DDL/DML and multi-statement scripts
/// are denied before any write is attempted.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_sql_read_only(
    handle:u64,sql_text:*const u8,sql_len:usize,params:*const AtomValue,param_count:usize,
    accepted_type_mask:u64,callback:SqlCallback,user:*mut c_void
)->i32{unsafe{sql_impl(handle,sql_text,sql_len,params,param_count,callback,user,accepted_type_mask,true)}}
unsafe fn sql_impl(
    handle:u64,sql_text:*const u8,sql_len:usize,params:*const AtomValue,param_count:usize,
    callback:SqlCallback,user:*mut c_void,mask:u64,read_only:bool
)->i32{
    boundary(||{
        let sql_text=unsafe{read_utf8(sql_text,sql_len,MAX_SQL)?};
        if mask&BASE_TYPES!=BASE_TYPES||mask&!SUPPORTED_TYPES!=0{return Err(failure(INVALID,"unsupported type capability mask"));}
        let values=unsafe{convert_params(params,param_count,mask)?};
        with_rel(handle,|db|{
            let mut cancelled=false;
            let out=|event|deliver_sql(callback,user,event,&mut cancelled,mask);
            let result=if read_only{sql::PreparedStatement::prepare(sql_text)?.execute_read_only(db,&values,&mut sql::QueryControl::default(),out)}else if param_count==0{sql::execute_script(db,sql_text,out)}else{sql::execute_prepared(db,sql_text,&values,out)};
            if cancelled{return Err(failure(CANCELLED,"SQL callback cancelled; provisional transaction rolled back"));}
            result?;Ok(())
        })
    })
}

/// Remote C ABI v1 capability: 0 embedded-only, 1 classical TLS, 2 strict
/// hybrid TLS with optional database-pinned ML-DSA key login. Server role/ACL
/// enforcement applies; client private DER remains in this process.
#[unsafe(no_mangle)]
pub extern "C" fn atomdb_remote_capability()->u32{
    if cfg!(feature="server-pq"){2}else if cfg!(feature="server"){1}else{0}
}
#[cfg(feature="server")]
fn remote_status(status:u8)->FResult<()>{
    use crate::server as s;
    match status{
        s::OK=>Ok(()),
        s::DENIED=>Err(failure(DENIED,"remote permission denied")),
        s::AUTH_REQUIRED=>Err(failure(AUTH_REQUIRED,"remote authentication required or failed")),
        s::KEY_PROOF_REQUIRED=>Err(failure(AUTH_REQUIRED,"remote requires private-key proof")),
        s::RATE_LIMITED=>Err(failure(RATE_LIMITED,"remote authentication rate limit")),
        s::BUSY=>Err(failure(BUSY,"remote busy")),
        s::NOT_FOUND=>Err(failure(NOT_FOUND,"remote record not found")),
        s::INVALID=>Err(failure(INVALID,"remote statement invalid or denied")),
        crate::remote_sql::LIMIT_REPLY=>Err(failure(LIMIT,"remote query budget exceeded")),
        crate::remote_sql::SNAPSHOT_CONFLICT=>Err(failure(CONFLICT,"remote SQL snapshot conflict; no mutation committed")),
        crate::remote_sql::CLIENT_CANCELLED=>Err(failure(POISONED,"remote callback cancelled; connection closed, mutation outcome may be uncertain; do not retry blindly")),
        _=>Err(failure(IO,"remote server operation failed")),
    }
}
#[unsafe(no_mangle)]
#[allow(unused_variables)]
pub unsafe extern "C" fn atomdb_remote_open(
    addr:*const u8,addr_len:usize,hostname:*const u8,hostname_len:usize,
    ca:*const u8,ca_len:usize,user:*const u8,user_len:usize,password:*const u8,password_len:usize,
    db_identity:*const u8,db_identity_len:usize,private_der:*const u8,private_der_len:usize,
    timeout_ms:u32,out:*mut u64,
)->i32{
    unsafe{remote_open_impl(addr,addr_len,hostname,hostname_len,ca,ca_len,user,user_len,password,password_len,db_identity,db_identity_len,private_der,private_der_len,timeout_ms,out,false)}
}
/// Explicit strict ML-DSA-65 certificate profile, refusing downgrade or
/// unsupported native libraries. Identical ABI arguments to remote_open.
#[unsafe(no_mangle)]
#[allow(unused_variables)]
pub unsafe extern "C" fn atomdb_remote_open_pq_cert(
    addr:*const u8,addr_len:usize,hostname:*const u8,hostname_len:usize,
    ca:*const u8,ca_len:usize,user:*const u8,user_len:usize,password:*const u8,password_len:usize,
    db_identity:*const u8,db_identity_len:usize,private_der:*const u8,private_der_len:usize,
    timeout_ms:u32,out:*mut u64,
)->i32{
    unsafe{remote_open_impl(addr,addr_len,hostname,hostname_len,ca,ca_len,user,user_len,password,password_len,db_identity,db_identity_len,private_der,private_der_len,timeout_ms,out,true)}
}
#[allow(unused_variables)]
unsafe fn remote_open_impl(
    addr:*const u8,addr_len:usize,hostname:*const u8,hostname_len:usize,
    ca:*const u8,ca_len:usize,user:*const u8,user_len:usize,password:*const u8,password_len:usize,
    db_identity:*const u8,db_identity_len:usize,private_der:*const u8,private_der_len:usize,
    timeout_ms:u32,out:*mut u64,strict_pq_cert:bool,
)->i32{
    boundary(||{
        if out.is_null(){return Err(failure(INVALID,"null output handle"));}
        unsafe{out.write(0);}
        #[cfg(not(feature="server"))]
        {Err(failure(INVALID,"remote SDK requires a server-enabled native library"))}
        #[cfg(feature="server")]
        {
            let addr=unsafe{read_utf8(addr,addr_len,128)?}.parse::<std::net::SocketAddr>().map_err(|_|failure(INVALID,"invalid remote IP:port"))?;
            let hostname=unsafe{read_utf8(hostname,hostname_len,253)?};
            let ca=unsafe{read_utf8(ca,ca_len,MAX_PATH)?};
            let username=unsafe{read_utf8(user,user_len,64)?};
            let pwd=unsafe{read_bytes(password,password_len,1024)?};
            let id=unsafe{read_bytes(db_identity,db_identity_len,16)?};
            let der=unsafe{read_bytes(private_der,private_der_len,16384)?};
            if ca.is_empty()||ca.contains('\0')||username.is_empty()||pwd.is_empty()||id.is_empty()!=der.is_empty()||(!id.is_empty()&&id.len()!=16){
                return Err(failure(INVALID,"invalid remote credentials or trusted CA path"));
            }
            if !der.is_empty()&&!cfg!(feature="server-pq"){return Err(failure(INVALID,"key login requires strict hybrid TLS native library"));}
            if strict_pq_cert&&!cfg!(feature="server-pq"){return Err(failure(INVALID,"strict PQ certificate policy requires server-pq native library"));}
            let timeout=std::time::Duration::from_millis(timeout_ms.into());
            #[cfg(feature="server-pq")]
            let mut client=if strict_pq_cert{
                crate::server::RelClient::connect_with_pq_cert(addr,hostname,ca,timeout)?
            }else{
                crate::server::RelClient::connect(addr,hostname,ca,timeout)?
            };
            #[cfg(not(feature="server-pq"))]
            let mut client=crate::server::RelClient::connect(addr,hostname,ca,timeout)?;
            if der.is_empty(){remote_status(client.authenticate(username,pwd)?.status)?;}else{
                #[cfg(feature="server-pq")]
                {
                    let key=crate::pq_identity::OwnerSigningKey::from_pkcs8(der)?;
                    let id:[u8;16]=id.try_into().map_err(|_|failure(INVALID,"database identity length"))?;
                    remote_status(client.authenticate_with_key(username,pwd,id,&key)?.status)?;
                }
                #[cfg(not(feature="server-pq"))]
                return Err(failure(INVALID,"key login unsupported"));
            }
            let handle=register(Database::Remote(client))?;
            unsafe{out.write(handle);}Ok(())
        }
    })
}
/// Single bounded remote SQL statement. Callback rows are provisional until
/// status OK. Callback cancellation closes the connection and may leave a
/// write outcome uncertain. Never retry such a write blindly.
#[unsafe(no_mangle)]
#[allow(unused_variables)]
pub unsafe extern "C" fn atomdb_remote_sql(
    handle:u64,sql_text:*const u8,sql_len:usize,params:*const AtomValue,param_count:usize,
    accepted_type_mask:u64,max_rows:u32,max_bytes:u32,callback:SqlCallback,user:*mut c_void,
)->i32{unsafe{remote_sql_impl(handle,sql_text,sql_len,params,param_count,accepted_type_mask,max_rows,max_bytes,callback,user,false,false,0)}}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_remote_query(
    handle:u64,sql_text:*const u8,sql_len:usize,params:*const AtomValue,param_count:usize,
    accepted_type_mask:u64,max_rows:u32,max_bytes:u32,callback:SqlCallback,user:*mut c_void,
)->i32{unsafe{remote_sql_impl(handle,sql_text,sql_len,params,param_count,accepted_type_mask,max_rows,max_bytes,callback,user,true,false,0)}}
#[unsafe(no_mangle)]
#[allow(unused_variables)]
pub unsafe extern "C" fn atomdb_remote_batch(
    handle:u64,sql_text:*const u8,sql_len:usize,params:*const AtomValue,param_count:usize,
    accepted_type_mask:u64,max_rows:u32,max_bytes:u32,callback:SqlCallback,user:*mut c_void,
)->i32{unsafe{remote_sql_impl(handle,sql_text,sql_len,params,param_count,accepted_type_mask,max_rows,max_bytes,callback,user,false,true,0)}}
#[allow(unused_variables)]
unsafe fn remote_sql_impl(
    handle:u64,sql_text:*const u8,sql_len:usize,params:*const AtomValue,param_count:usize,
    accepted_type_mask:u64,max_rows:u32,max_bytes:u32,callback:SqlCallback,user:*mut c_void,read_only:bool,batch:bool,snapshot_mode:u8
)->i32{
    boundary(||{
        #[cfg(not(feature="server"))]
        {Err(failure(INVALID,"remote SDK requires a server-enabled native library"))}
        #[cfg(feature="server")]
        {
            let sql=unsafe{read_utf8(sql_text,sql_len,MAX_SQL)?};
            if accepted_type_mask&BASE_TYPES!=BASE_TYPES||accepted_type_mask&!SUPPORTED_TYPES!=0||param_count>1024||!(1..=10000).contains(&max_rows)||!(128..=16*1024*1024).contains(&max_bytes){
                return Err(failure(INVALID,"remote query budget/type mask outside bounds"));
            }
            let values=unsafe{convert_params(params,param_count,accepted_type_mask)?};
            if read_only{sql::PreparedStatement::prepare(sql)?.validate_remote_read_only(&values)?;}
            with_db(handle,|d|{
                let Database::Remote(client)=d else{return Err(failure(INVALID,"remote database handle required"));};
                let mut visit=|event:crate::remote_sql::RemoteEvent|{
                    let cols:Vec<AtomValue>=event.values.iter().map(AtomValue::from_value).collect();
                    if cols.iter().any(|v|!allowed(accepted_type_mask,v.tag)){return Ok(false);}
                    if let Some(cb)=callback{
                        let e=AtomEvent{kind:event.kind as u32,reserved:0,values:cols.as_ptr(),count:cols.len(),affected:event.affected};
                        if unsafe{cb(user,&e)}!=0{return Ok(false);}
                    }
                    Ok(true)
                };
                let status=match snapshot_mode{1=>client.snapshot_query(sql,&values,max_rows,max_bytes,&mut visit),2=>client.snapshot_commit(sql,&values,max_rows,max_bytes,&mut visit),_ if batch=>client.execute_batch(sql,&values,max_rows,max_bytes,&mut visit),_=>client.execute(sql,&values,max_rows,max_bytes,&mut visit)}.map_err(|e|FfiError{code:POISONED,detail:format!("remote connection/query error; mutation outcome may be uncertain; do not retry blindly: {e}")})?;
                remote_status(status)
            })
        }
    })
}

/// Optional snapshot transaction extension capability, distinct from TLS mode.
#[unsafe(no_mangle)]
pub extern "C" fn atomdb_remote_snapshot_capability()->u32{u32::from(cfg!(feature="server"))}
#[unsafe(no_mangle)]
#[allow(unused_variables)]
pub extern "C" fn atomdb_remote_snapshot_begin(handle:u64)->i32{
    boundary(||{
        #[cfg(feature="server")]
        {with_db(handle,|d|{let Database::Remote(client)=d else{return Err(failure(INVALID,"remote database handle required"));};remote_status(client.begin_snapshot()?)})}
        #[cfg(not(feature="server"))]
        {Err(failure(INVALID,"remote snapshot SDK requires server feature"))}
    })
}
#[unsafe(no_mangle)]
#[allow(unused_variables)]
pub extern "C" fn atomdb_remote_snapshot_rollback(handle:u64)->i32{
    boundary(||{
        #[cfg(feature="server")]
        {with_db(handle,|d|{let Database::Remote(client)=d else{return Err(failure(INVALID,"remote database handle required"));};remote_status(client.rollback_snapshot()?)})}
        #[cfg(not(feature="server"))]
        {Err(failure(INVALID,"remote snapshot SDK requires server feature"))}
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_remote_snapshot_query(
    handle:u64,sql_text:*const u8,sql_len:usize,params:*const AtomValue,param_count:usize,
    accepted_type_mask:u64,max_rows:u32,max_bytes:u32,callback:SqlCallback,user:*mut c_void,
)->i32{unsafe{remote_sql_impl(handle,sql_text,sql_len,params,param_count,accepted_type_mask,max_rows,max_bytes,callback,user,false,false,1)}}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn atomdb_remote_snapshot_commit(
    handle:u64,sql_text:*const u8,sql_len:usize,params:*const AtomValue,param_count:usize,
    accepted_type_mask:u64,max_rows:u32,max_bytes:u32,callback:SqlCallback,user:*mut c_void,
)->i32{unsafe{remote_sql_impl(handle,sql_text,sql_len,params,param_count,accepted_type_mask,max_rows,max_bytes,callback,user,false,true,2)}}

// Browser-only contiguous result encoder. This avoids 1M host callbacks and
// 10M per-value JS allocations for a million ten-column rows. The same parsed
// native read-only SQL path, typed Event values and authenticated storage apply.
#[cfg(feature="browser-session")]
mod browser_packed{
    use super::*;
    use zeroize::{Zeroize,Zeroizing};
    const MAX:usize=8*1024*1024;
    struct Packet{data:Zeroizing<Vec<u8>>,columns:Option<usize>,rows:u32}
    impl Packet{
        fn new()->Self{Self{data:Zeroizing::new(vec![0;8]),columns:None,rows:0}}
        fn append(&mut self,b:&[u8])->crate::Result<()>{
            if b.len()>MAX-self.data.len(){return Err(Error::Invalid("packed result byte limit; paginate"));}
            self.data.extend_from_slice(b);Ok(())
        }
        fn bytes(&mut self,b:&[u8])->crate::Result<()>{self.append(&(b.len() as u32).to_le_bytes())?;self.append(b)}
        fn event(&mut self,e:Event)->crate::Result<()>{
            match e{
                Event::Columns(names)=>{
                    if self.columns.is_some()||names.len()>4096{return Err(Error::Invalid("packed query requires one rowset"));}
                    self.columns=Some(names.len());self.data[4..8].copy_from_slice(&(names.len() as u32).to_le_bytes());
                    for name in names{self.bytes(name.as_bytes())?;}
                }
                Event::Row(values)=>{
                    if self.columns!=Some(values.len())||self.rows>=100000{return Err(Error::Invalid("packed result row limit or shape"));}
                    for v in values {
                        match v{
                            Value::Null=>self.append(&[NULL as u8])?,
                            Value::Integer(n)=>{self.append(&[INTEGER as u8])?;self.append(&n.to_le_bytes())?;}
                            Value::Unsigned(n)=>{self.append(&[UNSIGNED as u8])?;self.append(&n.to_le_bytes())?;}
                            Value::Real(n)=>{self.append(&[REAL as u8])?;self.append(&n.to_le_bytes())?;}
                            Value::Boolean(n)=>self.append(&[BOOLEAN as u8,u8::from(n)])?,
                            Value::Text(s)=>{self.append(&[TEXT as u8])?;self.bytes(s.as_bytes())?;}
                            Value::Blob(b)=>{self.append(&[BLOB as u8])?;self.bytes(&b)?;}
                            Value::Uuid(b)=>{self.append(&[UUID as u8])?;self.bytes(&b)?;}
                            Value::Decimal(n)=>{self.append(&[DECIMAL as u8])?;self.bytes(n.as_bytes())?;}
                            Value::Date(n)=>{self.append(&[DATE as u8])?;self.append(&i64::from(n.days()).to_le_bytes())?;}
                            Value::Time(n)=>{self.append(&[TIME as u8])?;self.append(&n.micros().to_le_bytes())?;}
                            Value::Timestamp(n)=>{self.append(&[TIMESTAMP as u8])?;self.append(&n.micros().to_le_bytes())?;}
                            Value::Json(j)=>{self.append(&[JSON as u8])?;self.bytes(j.as_bytes())?;}
                        }
                    }
                    self.rows+=1;
                }
                Event::Transaction(_)=>{},
                Event::Affected(_)=>return Err(Error::Invalid("packed read requires a rowset")),
            }Ok(())
        }
    }
    /// Caller must release the exact returned pointer and length once.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn atomdb_browser_read_packed(handle:u64,sql_text:*const u8,sql_len:usize,params:*const AtomValue,count:usize,out_ptr:*mut *mut u8,out_len:*mut usize)->i32{
        boundary(||{
            if out_ptr.is_null()||out_len.is_null(){return Err(failure(INVALID,"packed output pointer"));}
            unsafe{out_ptr.write(ptr::null_mut());out_len.write(0);}
            let text=unsafe{read_utf8(sql_text,sql_len,MAX_SQL)?};
            let parameters=unsafe{convert_params(params,count,SUPPORTED_TYPES)?};
            let mut packet=Packet::new();
            with_rel(handle,|db|{
                sql::PreparedStatement::prepare(text)?.execute_read_only(db,&parameters,&mut sql::QueryControl::default(),|e|packet.event(e))?;
                Ok(())
            })?;
            if packet.columns.is_none(){return Err(failure(INVALID,"packed read requires a rowset"));}
            packet.data[..4].copy_from_slice(&packet.rows.to_le_bytes());
            let b=std::mem::take(&mut *packet.data).into_boxed_slice();
            let len=b.len();let ptr=Box::into_raw(b) as *mut u8;
            unsafe{out_ptr.write(ptr);out_len.write(len);}Ok(())
        })
    }
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn atomdb_browser_release_packed(ptr:*mut u8,len:usize){
        if ptr.is_null()||!(8..=MAX).contains(&len){return;}
        let mut b=unsafe{Box::from_raw(ptr::slice_from_raw_parts_mut(ptr,len))};b.zeroize();
    }
}
