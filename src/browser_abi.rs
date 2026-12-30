//! WASI reactor ABI: bridge the existing native C SDK to a dedicated Web Worker.
//! No web-specific storage or crypto engine is implemented here.
use crate::ffi::{self, AtomValue, AtomEvent};
use core::ffi::c_void;
use std::alloc::{alloc_zeroed,dealloc,Layout};
use zeroize::Zeroize;
const MAX_TRANSFER:usize=32*1024*1024;
#[link(wasm_import_module="atomdb_browser")]
unsafe extern "C" { fn emit_event(event:*const AtomEvent)->i32; fn next_bulk_row(id:*mut u64, values:*mut AtomValue,width:usize)->i32; }
unsafe extern "C" fn emit(_: *mut c_void,event:*const AtomEvent)->i32 { unsafe{emit_event(event)} }
#[unsafe(no_mangle)] pub extern "C" fn atomdb_browser_alloc(size:usize)->*mut u8 {
    if size==0||size>MAX_TRANSFER{return core::ptr::null_mut();}
    let Ok(layout)=Layout::from_size_align(size,8) else{return core::ptr::null_mut();};
    unsafe{alloc_zeroed(layout)}
}
/// The host must supply the exact original allocation address/size once.
#[unsafe(no_mangle)] pub unsafe extern "C" fn atomdb_browser_free(ptr:*mut u8,size:usize){
    if ptr.is_null()||size==0||size>MAX_TRANSFER{return;}
    if let Ok(layout)=Layout::from_size_align(size,8){unsafe{core::slice::from_raw_parts_mut(ptr,size).zeroize();dealloc(ptr,layout);}}
}
#[unsafe(no_mangle)] pub extern "C" fn atomdb_browser_value_size()->usize{core::mem::size_of::<AtomValue>()}
#[unsafe(no_mangle)] pub extern "C" fn atomdb_browser_event_size()->usize{core::mem::size_of::<AtomEvent>()}
#[unsafe(no_mangle)] pub unsafe extern "C" fn atomdb_browser_sql(handle:u64,sql:*const u8,len:usize,params:*const AtomValue,count:usize,atomic:u32)->i32{
    if atomic==1{unsafe{ffi::atomdb_sql_batch_with_types(handle,sql,len,params,count,ffi::SUPPORTED_TYPES,Some(emit),core::ptr::null_mut())}}
    else{unsafe{ffi::atomdb_sql_with_types(handle,sql,len,params,count,ffi::SUPPORTED_TYPES,Some(emit),core::ptr::null_mut())}}
}

unsafe extern "C" fn next_row(_: *mut c_void,id:*mut u64,values:*mut AtomValue,width:usize)->i32{unsafe{next_bulk_row(id,values,width)}}
#[unsafe(no_mangle)] pub unsafe extern "C" fn atomdb_browser_bulk(handle:u64,table:*const u8,len:usize,out:*mut u64)->i32{
    unsafe{ffi::atomdb_bulk_insert_sorted(handle,table,len,ffi::SUPPORTED_TYPES,Some(next_row),core::ptr::null_mut(),out)}
}
