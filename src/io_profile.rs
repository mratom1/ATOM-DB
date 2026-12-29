//! Opt-in instrumentation for the writer thread. Not enabled in production
//! builds or normal timing comparisons. Timings are inclusive wall time of
//! disjoint leaf I/O, allocation, serialization, and durability calls.
use std::{cell::Cell,time::Duration};
use crate::{Page,RelReuseRole};
#[derive(Default,Clone,Copy)]
struct Counters{
    reads:u64,read_bytes:u64,read_ns:u128,decode_calls:u64,decode_ns:u128,layout_calls:u64,layout_ns:u128,
    writes:u64,write_bytes:u64,reused:u64,alloc_ns:u128,encode_ns:u128,write_ns:u128,
    leaf:u64,inner:u64,blob:u64,other:u64,key_only_leaf:u64,key_only_entries:u64,row_leaf_entries:u64,
    roles:[u64;5],data_syncs:u64,data_ns:u128,header_syncs:u64,header_ns:u128,
}
thread_local!{static C:Cell<Counters>=Cell::new(Counters::default());}
fn inc(f:impl FnOnce(&mut Counters)){C.with(|c|{let mut v=c.get();f(&mut v);c.set(v);});}
pub fn reset(){C.with(|c|c.set(Counters::default()));}
pub(crate) fn read_decode_ns()->u128{C.with(|c|{let c=c.get();c.read_ns+c.decode_ns})}
pub(crate) fn decode(t:Duration){inc(|c|{c.decode_calls+=1;c.decode_ns+=t.as_nanos();});}
pub(crate) fn layout(t:Duration){inc(|c|{c.layout_calls+=1;c.layout_ns+=t.as_nanos();});}
pub(crate) fn read(t:Duration,ps:u32){inc(|c|{c.reads+=1;c.read_bytes+=u64::from(ps);c.read_ns+=t.as_nanos();});}
pub(crate) fn write(p:&Page,role:RelReuseRole,reused:bool,ps:u32,alloc:Duration,allocation_read_ns:u128,encode:Duration,write:Duration){
    inc(|c|{
        c.writes+=1;c.write_bytes+=u64::from(ps);c.reused+=u64::from(reused);
        c.alloc_ns+=alloc.as_nanos().saturating_sub(allocation_read_ns);c.encode_ns+=encode.as_nanos();c.write_ns+=write.as_nanos();
        match p{
            Page::Leaf(e)=>{c.leaf+=1;if e.iter().all(|x|matches!(&x.value,crate::Value::Inline(v) if v.is_empty())){c.key_only_leaf+=1;c.key_only_entries+=e.len() as u64;}else{c.row_leaf_entries+=e.len() as u64;}},
            Page::Inner{..}=>c.inner+=1,Page::Blob{..}=>c.blob+=1,_=>c.other+=1
        }
        let slot=match role{RelReuseRole::Disabled=>0,RelReuseRole::Plain=>1,RelReuseRole::Catalog=>2,RelReuseRole::NumericPosting=>3,RelReuseRole::HashPosting=>4};
        c.roles[slot]+=1;
    });
}
pub(crate) fn data_sync(t:Duration){inc(|c|{c.data_syncs+=1;c.data_ns+=t.as_nanos();});}
pub(crate) fn header_sync(t:Duration){inc(|c|{c.header_syncs+=1;c.header_ns+=t.as_nanos();});}
pub fn report(writer_seconds:f64)->String{
    C.with(|c|{let c=c.get();let sec=|ns:u128|ns as f64/1e9;
        let known=c.read_ns+c.decode_ns+c.layout_ns+c.alloc_ns+c.encode_ns+c.write_ns+c.data_ns+c.header_ns;
        format!("writer_profile total_s={writer_seconds:.6} read_pages={} logical_read_bytes={} read_s={:.6} decode_calls={} decode_s={:.6} leaf_layout_calls={} leaf_layout_s={:.6} written_pages={} logical_write_bytes={} recycled_pages={} leaf={} inner={} blob={} other={} key_only_leaf={} key_only_entries={} row_leaf_entries={} role_disabled={} role_plain={} role_catalog={} role_numeric_posting={} role_hash_posting={} alloc_s={:.6} encode_s={:.6} write_s={:.6} data_sync_count={} data_sync_s={:.6} header_sync_count={} header_sync_s={:.6} unclassified_s={:.6}",
        c.reads,c.read_bytes,sec(c.read_ns),c.decode_calls,sec(c.decode_ns),c.layout_calls,sec(c.layout_ns),c.writes,c.write_bytes,c.reused,c.leaf,c.inner,c.blob,c.other,c.key_only_leaf,c.key_only_entries,c.row_leaf_entries,c.roles[0],c.roles[1],c.roles[2],c.roles[3],c.roles[4],sec(c.alloc_ns),sec(c.encode_ns),sec(c.write_ns),c.data_syncs,sec(c.data_ns),c.header_syncs,sec(c.header_ns),(writer_seconds-sec(known)).max(0.0))
    })
}
