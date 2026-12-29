//! Independent, copy-on-write, page-based embedded record store.
//! Experimental format v1; see STORAGE_FORMAT.md and KNOWN_LIMITATIONS.md.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
#[cfg(test)]
use std::fs::OpenOptions;
use std::io::{self, SeekFrom};
use std::path::Path;
use std::sync::Arc;
pub mod backup;
mod encrypted_file;
pub mod encryption;
pub mod recovery;
use encrypted_file::Backing;
pub mod compact;
#[cfg(unix)]
pub mod managed_rotation;
pub mod record_stream;
pub mod relational;
pub mod sql;
#[cfg(feature="pq-identity")]
pub mod pq_identity;
#[cfg(all(unix,feature="pq-identity"))]
pub mod consensus_election;
#[cfg(all(unix,feature="pq-identity"))]
pub mod replicated_apply;
#[cfg(feature="server-pq")]
pub mod pq_tls_policy;

const HEADER_SLOT: u64 = 4096;
const DATA_BASE: u64 = HEADER_SLOT * 2;
const MAGIC: &[u8; 8] = b"ATOMDB01";
const VERSION: u32 = 1;
#[cfg(feature="bench-profile")]
pub mod io_profile;
const REL_VERSION: u32 = 2;
const COMPACT_REL_VERSION:u32=7;
fn is_rel_version(v:u32)->bool{matches!(v,REL_VERSION|COMPACT_REL_VERSION)}
// Dedicated encrypted quorum-applied database mode; ordinary APIs cannot open it.
const REPLICATED_RAW_VERSION: u32 = 3;
// Opt-in dense contiguous fixed-width raw records. Ordinary modes cannot open mode 4.
const DENSE_VERSION: u32 = 4;
pub mod dense;
const COMPACT_RAW_VERSION:u32=5;
const COMPRESSED_RAW_VERSION:u32=6;
pub mod packed_raw;
pub mod packed_reuse;
pub mod resource;
const PAGE_HEADER: usize = 24;
const LEAF_SLOT: usize = 24;
const INNER_SLOT: usize = 16;
const MAX_VALUE: usize = 16 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const VIRTUAL_ID: u64 = 1 << 63;
const DEFAULT_CACHE: usize = 8 * 1024 * 1024;
const MAX_CACHE: usize = 64 * 1024 * 1024;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Invalid(&'static str),
    Corrupt(&'static str),
    Exists,
    NotFound,
    Poisoned,
}
pub type Result<T> = std::result::Result<T, Error>;
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O: {e}"),
            Self::Invalid(s) => write!(f, "invalid: {s}"),
            Self::Corrupt(s) => write!(f, "corrupt: {s}"),
            Self::Exists => write!(f, "record already exists"),
            Self::NotFound => write!(f, "record not found"),
            Self::Poisoned => write!(f, "commit outcome uncertain; reopen database"),
        }
    }
}
impl std::error::Error for Error {}

// CRC32C (Castagnoli): accidental corruption detection, NOT authentication.
const fn crc_table() -> [u32; 256] {
    let mut t = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut j = 0;
        while j < 8 {
            c = if c & 1 != 0 {
                0x82f63b78 ^ (c >> 1)
            } else {
                c >> 1
            };
            j += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}
const CRC_TABLE: [u32; 256] = crc_table();
const fn slicing_tables() -> [[u32; 256]; 8] {
    let mut t = [[0; 256]; 8];
    t[0] = CRC_TABLE;
    let mut i = 1;
    while i < 8 {
        let mut j = 0;
        while j < 256 {
            let prev = t[i - 1][j];
            t[i][j] = CRC_TABLE[(prev & 255) as usize] ^ (prev >> 8);
            j += 1;
        }
        i += 1;
    }
    t
}
const CRC_SLICES: [[u32; 256]; 8] = slicing_tables();
// Portable slicing-by-eight; identical CRC32C polynomial and on-disk bytes.
fn crc_update_portable(mut c: u32, d: &[u8]) -> u32 {
    let mut chunks = d.chunks_exact(8);
    for a in &mut chunks {
        let x = c ^ u32::from_le_bytes([a[0], a[1], a[2], a[3]]);
        c = CRC_SLICES[7][(x & 255) as usize]
            ^ CRC_SLICES[6][((x >> 8) & 255) as usize]
            ^ CRC_SLICES[5][((x >> 16) & 255) as usize]
            ^ CRC_SLICES[4][(x >> 24) as usize]
            ^ CRC_SLICES[3][a[4] as usize]
            ^ CRC_SLICES[2][a[5] as usize]
            ^ CRC_SLICES[1][a[6] as usize]
            ^ CRC_SLICES[0][a[7] as usize];
    }
    for &b in chunks.remainder() {
        c = CRC_TABLE[((c ^ u32::from(b)) & 255) as usize] ^ (c >> 8);
    }
    c
}
fn crc_update(c:u32,d:&[u8])->u32{
    #[cfg(feature="accelerated-crc")] { !crc32c::crc32c_append(!c,d) }
    #[cfg(not(feature="accelerated-crc"))] { crc_update_portable(c,d) }
}
#[cfg(test)]
#[test]
fn accelerated_crc_matches_legacy_and_streaming(){
    let mut b=[0u8;65536];let mut r=0x2e75cce591a0bc21u64;
    for x in &mut b{r^=r<<13;r^=r>>7;r^=r<<17;*x=r as u8;}
    for n in [0,1,7,8,63,128,4096,65536]{
        assert_eq!(crc_update(!0,&b[..n]),crc_update_portable(!0,&b[..n]));
        let i=n/3;assert_eq!(crc_update(crc_update(!0,&b[..i]),&b[i..n]),crc_update_portable(!0,&b[..n]));
    }
    assert_eq!(crc(b"123456789"),0xe3069283);
}
fn crc(d: &[u8]) -> u32 {
    !crc_update(!0, d)
}
fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}
fn set32(b: &mut [u8], i: usize, x: u32) {
    b[i..i + 4].copy_from_slice(&x.to_le_bytes())
}
fn set64(b: &mut [u8], i: usize, x: u64) {
    b[i..i + 8].copy_from_slice(&x.to_le_bytes())
}
fn checked_offset(id: u64, ps: u32) -> Result<u64> {
    if id == 0 {
        return Err(Error::Corrupt("zero page ID"));
    }
    (id - 1)
        .checked_mul(u64::from(ps))
        .and_then(|n| n.checked_add(DATA_BASE))
        .ok_or(Error::Corrupt("page offset overflow"))
}
fn end_offset(pages: u64, ps: u32) -> Result<u64> {
    pages
        .checked_mul(u64::from(ps))
        .and_then(|n| n.checked_add(DATA_BASE))
        .ok_or(Error::Corrupt("file size overflow"))
}
// Rust std 1.90 File::try_lock explicitly excludes Android. Bionic provides flock.
// Keep exclusive advisory locking on Android instead of disabling safety.
#[cfg(any(target_os = "android", all(test, target_os = "linux")))]
fn posix_flock(file: &File, op: i32) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
    }
    loop {
        let code = unsafe { flock(file.as_raw_fd(), op) };
        if code == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}
#[cfg(target_os = "android")]
fn lock_file(file: &File) -> Result<()> {
    posix_flock(file, 2 | 4).map_err(Error::Io)
}
#[cfg(target_os = "android")]
fn unlock_file(file: &File) -> io::Result<()> {
    posix_flock(file, 8)
}
#[cfg(not(target_os = "android"))]
fn lock_file(file: &File) -> Result<()> {
    match file.try_lock() {
        Ok(()) => Ok(()),
        Err(std::fs::TryLockError::WouldBlock) => Err(Error::Invalid("database already locked")),
        Err(std::fs::TryLockError::Error(e)) => Err(Error::Io(e)),
    }
}
#[cfg(not(target_os = "android"))]
fn unlock_file(file: &File) -> io::Result<()> {
    file.unlock()
}
fn valid_page_size(ps: u32) -> bool {
    matches!(ps, 4096 | 8192 | 16384 | 32768 | 65536)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Meta {
    version: u32,
    generation: u64,
    ps: u32,
    root: u64,
    pages: u64,
    count: u64,
}
fn encode_header(m: Meta) -> Vec<u8> {
    let mut b = vec![0; HEADER_SLOT as usize];
    b[..8].copy_from_slice(MAGIC);
    set32(&mut b, 8, m.version);
    set32(&mut b, 12, m.ps);
    set64(&mut b, 16, m.generation);
    set64(&mut b, 24, m.root);
    set64(&mut b, 32, m.pages);
    set64(&mut b, 40, m.count);
    let n = b.len() - 4;
    let c = crc(&b[..n]);
    set32(&mut b, n, c);
    b
}
fn decode_header(b: &[u8]) -> Result<Meta> {
    if b.len()!=HEADER_SLOT as usize{return Err(Error::Corrupt("header length"));}
    let n = b.len() - 4;
    if crc(&b[..n]) != u32_at(b, n) {
        return Err(Error::Corrupt("header checksum"));
    }
    if &b[..8] != MAGIC {
        return Err(Error::Corrupt("header magic"));
    }
    let version = u32_at(b, 8);
    if !matches!(version, VERSION | REL_VERSION | REPLICATED_RAW_VERSION | DENSE_VERSION | COMPACT_RAW_VERSION | COMPRESSED_RAW_VERSION | COMPACT_REL_VERSION) {
        return Err(Error::Invalid("unsupported format version"));
    }
    let m = Meta {
        version,
        ps: u32_at(b, 12),
        generation: u64_at(b, 16),
        root: u64_at(b, 24),
        pages: u64_at(b, 32),
        count: u64_at(b, 40),
    };
    if !valid_page_size(m.ps) || m.root > m.pages || (m.root == 0 && m.count != 0)
        || (m.generation==0&&(m.root!=0||m.pages!=0||m.count!=0)) {
        return Err(Error::Corrupt("header fields"));
    }
    end_offset(m.pages,m.ps)?;
    Ok(m)
}
#[derive(Clone, Debug)]
enum Value {
    Inline(Vec<u8>),
    Compressed { codec:u8,raw_len:u16,data:Vec<u8> },
    Overflow { first: u64, len: u32 },
}
#[derive(Clone, Debug)]
struct Entry {
    key: u64,
    value: Value,
}
#[derive(Clone, Debug)]
enum Page {
    Leaf(Vec<Entry>),
    DenseLeaf { base:u64, width:u32, count:u32, data:Vec<u8> },
    Inner { first: u64, slots: Vec<(u64, u64)> },
    Blob { next: u64, data: Vec<u8> },
}
#[derive(Clone,Copy)]
struct PointEntry{key:u64,location:u32,len:u32}
impl PointEntry{
    // 17-bit page offset (includes empty inline at byte 65536);
    // 10-bit compressed byte count, 2-bit codec; high bit = overflow pointer.
    const OFFSET_MASK:u32=(1<<17)-1;
    fn inline(key:u64,offset:usize,len:u32)->Self{Self{key,location:offset as u32,len}}
    fn overflow(key:u64,pointer_offset:usize,len:u32)->Self{Self{key,location:(1<<31)|pointer_offset as u32,len}}
    fn compressed(key:u64,offset:usize,len:u32,stored:u16,codec:u8)->Self{
        Self{key,location:(offset as u32)|((stored as u32)<<17)|((codec as u32)<<27),len}
    }
    fn offset(self)->usize{(self.location&Self::OFFSET_MASK)as usize}
    fn is_overflow(self)->bool{self.location&(1<<31)!=0}
    fn codec(self)->u8{((self.location>>27)&3)as u8}
    fn stored_len(self)->usize{((self.location>>17)&1023)as usize}
}
enum PointPage{Leaf{bytes:Vec<u8>,entries:Vec<PointEntry>},Other(Page)}
fn decode_legacy_leaf(b:&[u8],id:u64,mut emit:impl FnMut(PointEntry))->Result<()>{
    let n=u32_at(b,8) as usize;let ps=b.len();
    if n>(ps-PAGE_HEADER)/LEAF_SLOT{return Err(Error::Corrupt("leaf slot count"));}
    let min=PAGE_HEADER+n*LEAF_SLOT;let mut end=ps;let mut previous=None;
    for i in 0..n{
        let s=PAGE_HEADER+i*LEAF_SLOT;let key=u64_at(b,s);
        if previous.is_some_and(|prior|prior>=key){return Err(Error::Corrupt("unsorted leaf"));}
        previous=Some(key);
        let len=u32_at(b,s+8);let off=u32_at(b,s+12) as usize;let first=u64_at(b,s+16);
        if len as usize>MAX_VALUE{return Err(Error::Corrupt("value size limit"));}
        if first==0{
            let top=off.checked_add(len as usize).ok_or(Error::Corrupt("inline overflow"))?;
            if off<min||top!=end{return Err(Error::Corrupt("inline slot bounds"));}
            end=off;
        }else if off!=0||len==0||first>=id{return Err(Error::Corrupt("overflow pointer"));}
        emit(if first==0{PointEntry::inline(key,off,len)}else{PointEntry::overflow(key,s+16,len)});
    }Ok(())
}
fn descriptor_value(b:&[u8],e:PointEntry)->Value{
    let off=e.offset();
    if e.is_overflow(){Value::Overflow{first:u64_at(b,off),len:e.len}}
    else if e.codec()!=0{Value::Compressed{codec:e.codec(),raw_len:e.len as u16,data:b[off..off+e.stored_len()].to_vec()}}
    else{Value::Inline(b[off..off+e.len as usize].to_vec())}
}
fn leaf_bytes(e: &[Entry]) -> usize {
    PAGE_HEADER
        + e.len() * LEAF_SLOT
        + e.iter()
            .map(|e| match &e.value {
                Value::Inline(b) => b.len(),
                _ => 0,
            })
            .sum::<usize>()
}
fn leaf_bytes_mode(e:&[Entry],version:u32)->usize{
    if matches!(version,COMPACT_RAW_VERSION|COMPRESSED_RAW_VERSION|COMPACT_REL_VERSION){packed_raw::size(e)}else{leaf_bytes(e)}
}
fn entry_cost(previous:Option<u64>,key:u64,value:&Value,version:u32)->usize{
    if matches!(version,COMPACT_RAW_VERSION|COMPRESSED_RAW_VERSION|COMPACT_REL_VERSION){packed_raw::cost(previous,key,value)}else{LEAF_SLOT+match value{Value::Inline(v)=>v.len(),_=>0}}
}
fn choose_leaf_split(e:&[Entry],ps:usize,version:u32)->Option<usize>{
    let total=leaf_bytes_mode(e,version);let mut prefix=PAGE_HEADER;let mut best=None;
    for i in 1..e.len(){
        let prev=i.checked_sub(2).map(|j|e[j].key);
        prefix+=entry_cost(prev,e[i-1].key,&e[i-1].value,version);
        let old=entry_cost(Some(e[i-1].key),e[i].key,&e[i].value,version);
        let fresh=entry_cost(None,e[i].key,&e[i].value,version);
        let right=PAGE_HEADER+total-prefix-old+fresh;
        if prefix<=ps&&right<=ps{
            let score=prefix.abs_diff(right);if best.is_none_or(|(_,s)|score<s){best=Some((i,score));}
        }
    }
    best.map(|(i,_)|i)
}
fn encode_page(p:&Page,ps:usize)->Result<Vec<u8>>{encode_page_for_mode(p,ps,VERSION)}
fn encode_page_for_mode(p: &Page, ps: usize,version:u32) -> Result<Vec<u8>> {
    let mut b = vec![0; ps];
    match p {
        Page::Leaf(e) if version==COMPACT_REL_VERSION => packed_raw::encode_relational(e,&mut b)?,
        Page::Leaf(e) if matches!(version,COMPACT_RAW_VERSION|COMPRESSED_RAW_VERSION) => packed_raw::encode_mode(e,&mut b,version==COMPRESSED_RAW_VERSION)?,
        Page::Leaf(e) => {
            if leaf_bytes(e) > ps {
                return Err(Error::Invalid("leaf too large"));
            }
            b[4] = 1;
            set32(&mut b, 8, e.len() as u32);
            let mut off = ps;
            for (i, v) in e.iter().enumerate() {
                let s = PAGE_HEADER + i * LEAF_SLOT;
                set64(&mut b, s, v.key);
                match &v.value {
                    Value::Inline(data) => {
                        off -= data.len();
                        b[off..off + data.len()].copy_from_slice(data);
                        set32(&mut b, s + 8, data.len() as u32);
                        set32(&mut b, s + 12, off as u32)
                    }
                    Value::Compressed{..}=>return Err(Error::Invalid("compressed leaf mode")),
                    Value::Overflow { first, len } => {
                        set32(&mut b, s + 8, *len);
                        set64(&mut b, s + 16, *first)
                    }
                }
            }
        }
        Page::DenseLeaf{base,width,count,data}=>{
            let width_usize=*width as usize;let count_usize=*count as usize;
            if !(1..=512).contains(&width_usize)||count_usize==0||
                width_usize.checked_mul(count_usize)!=Some(data.len())||data.len()>ps-PAGE_HEADER||
                base.checked_add((*count as u64)-1).is_none(){return Err(Error::Invalid("dense leaf bounds"));}
            b[4]=4;set32(&mut b,8,*count);set32(&mut b,12,*width);set64(&mut b,16,*base);
            b[PAGE_HEADER..PAGE_HEADER+data.len()].copy_from_slice(data);
        }
        Page::Inner { first, slots } => {
            if PAGE_HEADER + slots.len() * INNER_SLOT > ps {
                return Err(Error::Invalid("inner too large"));
            }
            b[4] = 2;
            set32(&mut b, 8, slots.len() as u32);
            set64(&mut b, 16, *first);
            for (i, (key, child)) in slots.iter().enumerate() {
                let s = PAGE_HEADER + i * INNER_SLOT;
                set64(&mut b, s, *key);
                set64(&mut b, s + 8, *child)
            }
        }
        Page::Blob { next, data } => {
            if data.len() > ps - PAGE_HEADER {
                return Err(Error::Invalid("blob too large"));
            }
            b[4] = 3;
            set32(&mut b, 8, data.len() as u32);
            set64(&mut b, 16, *next);
            b[PAGE_HEADER..PAGE_HEADER + data.len()].copy_from_slice(data)
        }
    }
    let c = crc(&b[4..]);
    set32(&mut b, 0, c);
    Ok(b)
}
fn decode_page(b: &[u8], id: u64) -> Result<Page> {decode_page_for_mode(b,id,VERSION)}
fn validate_page_header(b:&[u8],id:u64)->Result<()>{
    if id==0||!matches!(b.len(),4096|8192|16384|32768|65536){return Err(Error::Corrupt("page size or ID"));}
    if crc(&b[4..])!=u32_at(b,0){return Err(Error::Corrupt("page checksum"));}Ok(())
}
#[inline]
fn profile_decode<T>(f:impl FnOnce()->T)->T{
    #[cfg(feature="bench-profile")]
    let t=std::time::Instant::now();
    let out=f();
    #[cfg(feature="bench-profile")]
    io_profile::decode(t.elapsed());
    out
}
#[inline]
fn profile_layout<T>(f:impl FnOnce()->T)->T{
    #[cfg(feature="bench-profile")]
    let t=std::time::Instant::now();
    let out=f();
    #[cfg(feature="bench-profile")]
    io_profile::layout(t.elapsed());
    out
}
fn decode_page_for_mode(b:&[u8],id:u64,version:u32)->Result<Page>{
    validate_page_header(b,id)?;decode_page_body(b,id,version)
}
fn decode_point_page(b:Vec<u8>,id:u64,version:u32)->Result<PointPage>{
    validate_page_header(&b,id)?;
    if (b[4]==1&&!matches!(version,DENSE_VERSION|COMPACT_RAW_VERSION|COMPRESSED_RAW_VERSION|COMPACT_REL_VERSION))||(b[4]==5&&matches!(version,COMPACT_RAW_VERSION|COMPRESSED_RAW_VERSION|COMPACT_REL_VERSION)){
        let n=u32_at(&b,8) as usize;
        let minimum=if b[4]==1{LEAF_SLOT}else{3};
        if n>(b.len()-PAGE_HEADER)/minimum{return Err(Error::Corrupt("point leaf count"));}
        let mut entries=Vec::with_capacity(n);
        if b[4]==1{decode_legacy_leaf(&b,id,|e|entries.push(e))?;}
        else if version==COMPACT_REL_VERSION{packed_raw::decode_rel_entries(&b,id,|e|entries.push(e))?;}
        else{packed_raw::decode_entries_mode(&b,id,version==COMPRESSED_RAW_VERSION,|e|entries.push(e))?;}
        Ok(PointPage::Leaf{bytes:b,entries})
    }else{Ok(PointPage::Other(decode_page_body(&b,id,version)?))}
}
fn decode_page_body(b:&[u8],id:u64,version:u32)->Result<Page>{
    let n=u32_at(b,8) as usize;
    let ps = b.len();
    let prev_id = |p: u64| p > 0 && p < id;
    match b[4] {
        4 if version==DENSE_VERSION=>{
            let width=u32_at(b,12);let base=u64_at(b,16);let width_usize=width as usize;
            let bytes=width_usize.checked_mul(n).ok_or(Error::Corrupt("dense leaf size overflow"))?;
            if b[5..8]!=[0;3]||!(1..=512).contains(&width_usize)||n==0||bytes>ps-PAGE_HEADER||base.checked_add(n as u64-1).is_none()||b[PAGE_HEADER+bytes..].iter().any(|x|*x!=0){return Err(Error::Corrupt("dense leaf bounds or noncanonical padding"));}
            Ok(Page::DenseLeaf{base,width,count:n as u32,data:b[PAGE_HEADER..PAGE_HEADER+bytes].to_vec()})
        }
        5 if version==COMPACT_REL_VERSION=>packed_raw::decode_relational(b,id),
        5 if matches!(version,COMPACT_RAW_VERSION|COMPRESSED_RAW_VERSION)=>packed_raw::decode_mode(b,id,version==COMPRESSED_RAW_VERSION),
        1 if !matches!(version,DENSE_VERSION|COMPACT_RAW_VERSION|COMPRESSED_RAW_VERSION|COMPACT_REL_VERSION)=>{
            if n>(ps-PAGE_HEADER)/LEAF_SLOT{return Err(Error::Corrupt("leaf slot count"));}
            let mut out=Vec::with_capacity(n);decode_legacy_leaf(b,id,|e|out.push(Entry{key:e.key,value:descriptor_value(b,e)}))?;
            Ok(Page::Leaf(out))
        }
        2 => {
            if n > (ps - PAGE_HEADER) / INNER_SLOT {
                return Err(Error::Corrupt("inner slot count"));
            }
            let first = u64_at(b, 16);
            if !prev_id(first) {
                return Err(Error::Corrupt("child pointer"));
            }
            let mut slots = Vec::with_capacity(n);
            for i in 0..n {
                let s = PAGE_HEADER + i * INNER_SLOT;
                let k = u64_at(b, s);
                let c = u64_at(b, s + 8);
                if !prev_id(c) || slots.last().is_some_and(|(prev, _)| *prev >= k) {
                    return Err(Error::Corrupt("inner ordering/pointer"));
                }
                slots.push((k, c))
            }
            // Local child IDs must be unique, including the leftmost child.
            // Scratch is bounded by one page's pointer count.
            let mut children=Vec::with_capacity(slots.len()+1);
            children.push(first);
            children.extend(slots.iter().map(|(_,c)|*c));
            children.sort_unstable();
            if children.windows(2).any(|x|x[0]==x[1]){
                return Err(Error::Corrupt("duplicate inner child pointer"));
            }
            Ok(Page::Inner { first, slots })
        }
        3 if version!=DENSE_VERSION => {
            let next = u64_at(b, 16);
            if n == 0 || n > ps - PAGE_HEADER || (next != 0 && !prev_id(next)) {
                return Err(Error::Corrupt("blob bounds"));
            }
            Ok(Page::Blob {
                next,
                data: b[PAGE_HEADER..PAGE_HEADER + n].to_vec(),
            })
        }
        _ => Err(Error::Corrupt("page type")),
    }
}

/// Bounded second-chance CLOCK cache for immutable committed pages.
#[derive(Default)]
struct PointCache{
    entries:HashMap<u64,(usize,Arc<PointPage>)>,
    slots:Vec<(u64,bool)>,
    hand:usize,
}
impl PointCache{
    fn len(&self)->usize{self.entries.len()}
    fn clear(&mut self){self.entries.clear();self.slots.clear();self.hand=0;}
    // Remove one physical page before that frame is overwritten. Repair slot
    // mapping after swap_remove; no stale entry survives generation reuse.
    fn invalidate(&mut self,id:u64){
        if let Some((index,_))=self.entries.remove(&id){
            self.slots.swap_remove(index);
            if index<self.slots.len(){
                let moved=self.slots[index].0;
                if let Some((slot,_))=self.entries.get_mut(&moved){*slot=index;}
            }
            self.hand=if self.slots.is_empty(){0}else{self.hand%self.slots.len()};
        }
    }
    fn invalidate_after(&mut self,floor:u64){
        // Bounded by the configured cache page count.
        let ids=self.entries.keys().copied().filter(|&id|id>floor).collect::<Vec<_>>();
        for id in ids{self.invalidate(id);}
    }
    fn get(&mut self,id:u64)->Option<Arc<PointPage>>{
        let (i,p)=self.entries.get(&id)?;
        self.slots[*i].1=true;
        Some(Arc::clone(p))
    }
    fn insert(&mut self,id:u64,page:Arc<PointPage>,capacity:usize){
        if capacity==0{return;}
        let index=if self.slots.len()<capacity{
            let i=self.slots.len();self.slots.push((id,true));i
        }else{
            loop{
                let i=self.hand;self.hand=(self.hand+1)%self.slots.len();
                if self.slots[i].1{self.slots[i].1=false;continue;}
                let old=self.slots[i].0;self.entries.remove(&old);self.slots[i]=(id,true);break i;
            }
        };
        self.entries.insert(id,(index,page));
    }
}
/// One embedded database handle, exclusive OS file lock. No network or hidden engine.
pub struct Db {
    file: Backing,
    m: Meta,
    poisoned: bool,
    header_degraded: bool,
    cache: PointCache,
    // Only active during a single private relational run, sharing the
    // existing bounded CLOCK cache. Never persists across a run or rollback.
    private_run_read_floor:Option<u64>,
    cache_pages: usize,
    dirty_budget_pages: usize,
    cache_hits: u64,
    cache_misses: u64,
    reuse:Option<packed_reuse::ReusePool>,
    #[cfg(unix)]
    pitr:Option<pitr::PitrWriter>,
}
#[derive(Debug, Clone, Copy)]
pub struct Stats {
    pub format_version: u32,
    pub generation: u64,
    pub page_size: u32,
    pub page_count: u64,
    pub record_count: u64,
    pub committed_bytes: u64,
    pub file_bytes: u64, // logical native format bytes
    pub physical_file_bytes: u64,
    pub encrypted: bool,
    pub header_degraded: bool,
    pub cached_pages: usize,
    pub cache_hits: u64,
    pub cache_misses: u64,
}
impl Db {
    pub fn create(path: impl AsRef<Path>, page_size: u32) -> Result<Self> {
        Self::create_mode(path, page_size, VERSION)
    }
    fn create_mode(path: impl AsRef<Path>, page_size: u32, version: u32) -> Result<Self> {
        if !valid_page_size(page_size) {
            return Err(Error::Invalid(
                "page size must be 4096, 8192, 16384, 32768 or 65536",
            ));
        }
        journal::ensure_no_association(path.as_ref())?;
        let file = Backing::create_plain(path.as_ref())?;
        Self::create_on(file,page_size,version)
    }
    pub fn create_encrypted(path: impl AsRef<Path>, page_size:u32, password:&[u8], key_file:Option<&[u8;32]>) -> Result<Self> {
        Self::create_encrypted_mode(path,page_size,VERSION,password,key_file)
    }
    /// Optional ATOMENC2 random data key envelope, online credential/KEK
    /// rewrap capable. Legacy create_encrypted still uses ATOMENC1.
    pub fn create_encrypted_rotatable(path:impl AsRef<Path>,page_size:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        Self::create_rotatable_mode(path,page_size,VERSION,password,key)
    }
    fn create_rotatable_mode(path:impl AsRef<Path>,page_size:u32,version:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        if !valid_page_size(page_size)||password.is_empty()||password.len()>1024{return Err(Error::Invalid("invalid page size or password length"));}
        journal::ensure_no_pending(path.as_ref())?;
        journal::ensure_no_association(path.as_ref())?;
        let file=Backing::create_rotatable(path.as_ref(),version,page_size,password,key)?;
        Self::create_on(file,page_size,version)
    }
    pub fn credential_status(&self)->Result<Option<rotation::CredentialStatus>>{
        self.usable()?;Ok(self.file.credential_status())
    }
    /// Rotate wrapping credentials while live handle remains open. No DEK
    /// change or data page rewrite. Failure after mutation poisons handle.
    pub fn rotate_credentials(&mut self,password:&[u8],key:Option<&[u8;32]>)->Result<rotation::CredentialStatus>{
        self.usable()?;
        if self.file.pq_only(){return Err(Error::Invalid("password rotation cannot downgrade ATOMENC3"));}
        if self.header_degraded{return Err(Error::Corrupt("credential rotation requires healthy headers"));}
        if self.file.credential_status().is_none(){return Err(Error::Invalid("ATOMENC2 rotatable envelope required"));}
        if password.is_empty()||password.len()>1024{return Err(Error::Invalid("password length must be 1..1024 bytes"));}
        self.poisoned=true;
        let status=self.file.rotate_credentials(password,key)?;
        self.poisoned=false;Ok(status)
    }
    #[cfg(feature="pq-identity")]
    pub fn create_pq_only(path:impl AsRef<Path>,page_size:u32,recipient:&[u8])->Result<Self>{
        Self::create_pq_only_mode(path,page_size,VERSION,recipient)
    }
    #[cfg(feature="pq-identity")]
    fn create_pq_only_mode(path:impl AsRef<Path>,page_size:u32,mode:u32,recipient:&[u8])->Result<Self>{
        if !valid_page_size(page_size)||recipient.len()!=pq_dek_envelope::PUBLIC_KEY_BYTES{return Err(Error::Invalid("invalid PQ-only create configuration"));}
        journal::ensure_no_pending(path.as_ref())?;journal::ensure_no_association(path.as_ref())?;
        let file=Backing::create_pq_only(path.as_ref(),mode,page_size,recipient)?;
        Self::create_on(file,page_size,mode)
    }
    #[cfg(feature="pq-identity")]
    pub fn open_pq_only_anchored(path:impl AsRef<Path>,owner:&dyn pq_dek_envelope::OwnerDecapsulator,anchor:&rollback_anchor::RollbackAnchor)->Result<Self>{
        let mut db=Self::open_pq_only_mode(path,VERSION,owner)?;
        db.verify_rollback_anchor(anchor)?;Ok(db)
    }
    #[cfg(feature="pq-identity")]
    fn open_pq_only_mode(path:impl AsRef<Path>,mode:u32,owner:&dyn pq_dek_envelope::OwnerDecapsulator)->Result<Self>{
        let path=path.as_ref();let backing=Backing::open_pq_only(path,mode,owner)?;
        journal::ensure_no_pending(path)?;journal::ensure_no_association(path)?;
        Self::open_on(backing,mode)
    }
    /// Owner credential rewrap only, preserving mandatory PQ mode and DEK.
    /// Preserve trusted anchor externally and refresh after successful rotation;
    /// old DEK compromise requires actual fresh-DEK re-encryption.
    #[cfg(feature="pq-identity")]
    pub fn rotate_pq_owner(&mut self,recipient:&[u8])->Result<rotation::CredentialStatus>{
        self.usable()?;
        if !self.file.pq_only()||self.header_degraded||recipient.len()!=pq_dek_envelope::PUBLIC_KEY_BYTES{return Err(Error::Invalid("healthy PQ-only handle and recipient required"));}
        self.poisoned=true;let status=self.file.rotate_pq_only(recipient)?;self.poisoned=false;Ok(status)
    }
    fn create_encrypted_mode(path:impl AsRef<Path>,page_size:u32,version:u32,password:&[u8],key_file:Option<&[u8;32]>) ->Result<Self>{
        if !valid_page_size(page_size)||password.is_empty()||password.len()>1024{return Err(Error::Invalid("invalid page size or password length"));}
        journal::ensure_no_pending(path.as_ref())?;
        journal::ensure_no_association(path.as_ref())?;
        let file=Backing::create_encrypted(path.as_ref(),version,page_size,password,key_file)?;
        Self::create_on(file,page_size,version)
    }
    fn create_on(mut file:Backing,page_size:u32,version:u32)->Result<Self>{
        let m = Meta {
            version,
            generation: 0,
            ps: page_size,
            root: 0,
            pages: 0,
            count: 0,
        };
        let h = encode_header(m);
        file.write_all(&h)?;
        file.write_all(&h)?;
        file.sync_all()?;
        Ok(Self {
            file,
            m,
            poisoned: false,
            header_degraded: false,
            cache: PointCache::default(),
            private_run_read_floor:None,
            cache_pages: DEFAULT_CACHE / page_size as usize,
            dirty_budget_pages: DEFAULT_CACHE / page_size as usize,
            cache_hits: 0,
            cache_misses: 0,
            reuse:None,
            #[cfg(unix)]
            pitr:None,
        })
    }
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_mode(path, VERSION)
    }
    fn open_mode(path: impl AsRef<Path>, version: u32) -> Result<Self> {
        let backing=Backing::open_plain(path.as_ref())?;
        journal::ensure_no_association(path.as_ref())?;
        Self::open_on(backing,version)
    }
    pub fn open_encrypted(path:impl AsRef<Path>,password:&[u8],key_file:Option<&[u8;32]>)->Result<Self>{
        Self::open_encrypted_mode(path,VERSION,password,key_file)
    }
    /// Strict encrypted open followed by verification against an externally
    /// trusted exact checkpoint. Never falls back, silently advances or
    /// regenerates a missing anchor.
    pub fn open_encrypted_anchored(path:impl AsRef<Path>,password:&[u8],key_file:Option<&[u8;32]>,anchor:&rollback_anchor::RollbackAnchor)->Result<Self>{
        let mut db=Self::open_encrypted(path,password,key_file)?;
        db.verify_rollback_anchor(anchor)?;
        Ok(db)
    }
    /// Capture a trusted checkpoint after full raw-record integrity checking.
    /// Store externally; no automatic update or local trust guarantee.
    pub fn capture_rollback_anchor(&mut self)->Result<rollback_anchor::RollbackAnchor>{
        if !self.file.encrypted()||self.m.version!=VERSION{return Err(Error::Invalid("raw encrypted database required"));}
        self.check()?;
        rollback_anchor::capture_verified(self)
    }
    pub fn verify_rollback_anchor(&mut self,anchor:&rollback_anchor::RollbackAnchor)->Result<()>{
        if self.m.version!=VERSION{return Err(Error::Invalid("raw encrypted database required"));}
        rollback_anchor::verify(self,anchor)?;
        self.check()?;
        Ok(())
    }
    /// Seal the actual random ATOMENC2 DEK to a verified owner's ML-KEM
    /// public key. This is explicit full owner recovery, not a role grant.
    #[cfg(feature="pq-identity")]
    pub fn seal_pq_owner_dek(&self,recipient:&[u8])->Result<[u8;pq_dek_envelope::ENVELOPE_BYTES]>{
        self.usable()?;
        if self.header_degraded{return Err(Error::Corrupt("healthy native headers required"));}
        #[cfg(unix)] if self.pitr.is_some(){return Err(Error::Invalid("PITR owner envelope unsupported"));}
        self.file.seal_pq_owner(recipient)
    }
    /// Open an ordinary raw ATOMENC2 DB via owner recovery, requiring an
    /// independently retained exact ciphertext anchor. No password fallback.
    #[cfg(feature="pq-identity")]
    pub fn open_pq_owner_anchored(path:impl AsRef<Path>,envelope:&[u8],owner:&dyn pq_dek_envelope::OwnerDecapsulator,
        anchor:&rollback_anchor::RollbackAnchor)->Result<Self>{
        let mut db=Self::open_pq_owner_mode(path,VERSION,envelope,owner)?;
        db.verify_rollback_anchor(anchor)?;Ok(db)
    }
    #[cfg(feature="pq-identity")]
    fn open_pq_owner_mode(path:impl AsRef<Path>,version:u32,envelope:&[u8],owner:&dyn pq_dek_envelope::OwnerDecapsulator)->Result<Self>{
        let path=path.as_ref();
        let backing=Backing::open_pq_owner(path,version,envelope,owner)?;
        journal::ensure_no_pending(path)?;journal::ensure_no_association(path)?;
        Self::open_on(backing,version)
    }
    fn open_encrypted_mode(path:impl AsRef<Path>,version:u32,password:&[u8],key_file:Option<&[u8;32]>)->Result<Self>{
        let path=path.as_ref();
        let backing=Backing::open_encrypted(path,version,password,key_file)?;
        journal::ensure_no_pending(path)?;
        journal::ensure_no_association(path)?;
        Self::open_on(backing,version)
    }
    #[cfg(unix)]
    fn open_encrypted_for_pitr(path:&Path,version:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        let backing=Backing::open_encrypted(path,version,password,key)?;
        journal::ensure_no_pending(path)?;
        journal::ensure_no_shard_association(path)?;
        // The archive entrypoint authenticates the marker while retaining this exclusive lock.
        std::fs::symlink_metadata(journal::pitr_association_path(path)?)?;
        Self::open_on(backing,version)
    }
    fn open_on(mut file:Backing,version:u32)->Result<Self>{
        let mut b = vec![0; HEADER_SLOT as usize];
        let mut headers = Vec::new();
        for slot in 0..2 {
            file.seek(SeekFrom::Start(slot * HEADER_SLOT))?;
            file.read_exact(&mut b)?;
            match decode_header(&b) {
                Ok(m) if m.generation == 0 || m.generation % 2 == slot => headers.push(m),
                Ok(_) => return Err(Error::Corrupt("header slot generation")),
                Err(Error::Invalid(s)) => return Err(Error::Invalid(s)),
                Err(e) if file.encrypted() => return Err(e),
                Err(_) => {}
            }
        }
        let m = *headers
            .iter()
            .max_by_key(|m| m.generation)
            .ok_or(Error::Corrupt("no valid header"))?;
        if m.version != version {
            return Err(Error::Invalid(
                "database mode mismatch; raw v1 vs relational v2",
            ));
        }
        if file.expected_page_size().is_some_and(|ps| ps!=m.ps) { return Err(Error::Corrupt("encrypted envelope page size mismatch")); }
        if file.logical_len()? < end_offset(m.pages, m.ps)? {
            return Err(Error::Corrupt("committed file truncated"));
        }
        if headers
            .iter()
            .any(|h| h.ps != m.ps || h.version != m.version)
        {
            return Err(Error::Corrupt("header format/page size disagreement"));
        }
        let mut db = Self {
            file,
            m,
            poisoned: false,
            header_degraded: headers.len() != 2,
            cache: PointCache::default(),
            private_run_read_floor:None,
            cache_pages: DEFAULT_CACHE / m.ps as usize,
            dirty_budget_pages: DEFAULT_CACHE / m.ps as usize,
            cache_hits: 0,
            cache_misses: 0,
            reuse:None,
            #[cfg(unix)]
            pitr:None,
        };
        if m.root != 0
            && !matches!(
                db.read_page(m.root, m.pages)?,
                Page::Leaf(_) | Page::DenseLeaf { .. } | Page::Inner { .. }
            )
        {
            return Err(Error::Corrupt("invalid root"));
        }
        Ok(db)
    }
    fn usable(&self) -> Result<()> {
        if self.poisoned {
            Err(Error::Poisoned)
        } else {
            Ok(())
        }
    }
    fn read_page_buffer(&mut self,id:u64,limit:u64)->Result<Vec<u8>>{
        if id == 0 || id > limit {
            return Err(Error::Corrupt("page ID outside snapshot"));
        }
        #[cfg(feature="bench-profile")]
        let started=std::time::Instant::now();
        let mut b = vec![0; self.m.ps as usize];
        self.file.read_page_at(checked_offset(id,self.m.ps)?,&mut b)?;
        #[cfg(feature="bench-profile")]
        io_profile::read(started.elapsed(),self.m.ps);
        Ok(b)
    }
    fn read_page(&mut self,id:u64,limit:u64)->Result<Page>{
        // Private-run pages repeatedly consulted by index membership and
        // COW edits can reuse the same decrypted point-page cache entries.
        if self.cache_pages>0&&(self.private_run_read_floor.is_some_and(|floor|id>floor)||
            (self.m.version==COMPACT_REL_VERSION&&id<=self.m.pages)){
            let p=self.read_point_page(id,limit)?;
            return match p.as_ref(){
                // The point cache contains immutable authenticated/CRC-checked
                // bytes and fully checked descriptors. Reconstruct only the
                // owned values required by the writer, without another decode.
                // Relational physical reuse invalidates each allocated frame.
                PointPage::Leaf{bytes,entries}=>profile_decode(||Ok(Page::Leaf(entries.iter().map(|e|Entry{key:e.key,value:descriptor_value(bytes,*e)}).collect()))),
                PointPage::Other(page)=>profile_decode(||Ok(page.clone())),
            };
        }
        let b=self.read_page_buffer(id,limit)?;profile_decode(||decode_page_for_mode(&b,id,self.m.version))
    }
    fn read_point_uncached(&mut self,id:u64,limit:u64)->Result<PointPage>{
        let b=self.read_page_buffer(id,limit)?;profile_decode(||decode_point_page(b,id,self.m.version))
    }
    /// Cache and dirty staging budgets are measured in logical page bytes, not process RSS.
    /// Zero disables the read cache. Dirty budget must fit at least one page.
    pub fn configure_buffers(&mut self, read_bytes: usize, dirty_bytes: usize) -> Result<()> {
        self.usable()?;
        if read_bytes > MAX_CACHE || dirty_bytes > MAX_CACHE || dirty_bytes < self.m.ps as usize {
            return Err(Error::Invalid("buffer budget out of range"));
        }
        self.cache_pages = read_bytes / self.m.ps as usize;
        self.dirty_budget_pages = dirty_bytes / self.m.ps as usize;
        self.cache.clear();
        self.cache_hits = 0;
        self.cache_misses = 0;
        Ok(())
    }
    fn read_point_page(&mut self, id: u64, limit: u64) -> Result<Arc<PointPage>> {
        if id == 0 || id > limit {
            return Err(Error::Corrupt("page ID outside snapshot"));
        }
        // Committed pages are immutable, except explicit invalidated reuse.
        // During one private run, pages above its fence can also be cached:
        // every physical reuse invalidates the frame, and run end/Drop evicts
        // every cached post-fence ID before a rollback or another statement.
        if self.cache_pages>0&&(id<=self.m.pages||self.private_run_read_floor.is_some_and(|floor|id>floor)){
            if let Some(page)=self.cache.get(id){
                self.cache_hits=self.cache_hits.saturating_add(1);
                return Ok(page);
            }
            self.cache_misses=self.cache_misses.saturating_add(1);
            let p=Arc::new(self.read_point_uncached(id,limit)?);
            self.cache.insert(id,Arc::clone(&p),self.cache_pages);
            return Ok(p);
        }
        self.cache_misses = self.cache_misses.saturating_add(1);
        Ok(Arc::new(self.read_point_uncached(id, limit)?))
    }
    fn read_value(&mut self, v: &Value, limit: u64) -> Result<Vec<u8>> {
        match v {
            Value::Inline(b) => Ok(b.clone()),
            Value::Compressed{codec,raw_len,data}=>packed_raw::decompress(*codec,*raw_len,data),
            Value::Overflow { first, len } => {
                let mut data = Vec::with_capacity(*len as usize);
                let mut id = *first;
                while id != 0 {
                    match self.read_page(id, limit)? {
                        Page::Blob { next, data: d } => {
                            if d.len() > *len as usize - data.len() {
                                return Err(Error::Corrupt("blob length overflow"));
                            }
                            data.extend_from_slice(&d);
                            id = next
                        }
                        _ => return Err(Error::Corrupt("expected blob")),
                    }
                }
                if data.len() != *len as usize {
                    return Err(Error::Corrupt("blob length mismatch"));
                }
                Ok(data)
            }
        }
    }
    fn contains_at(&mut self,m:Meta,key:u64)->Result<bool>{
        let mut id=m.root;if id==0{return Ok(false);}
        for _ in 0..MAX_DEPTH{let page=self.read_point_page(id,m.pages)?;match page.as_ref(){
            PointPage::Leaf{entries,..}=>return Ok(entries.binary_search_by_key(&key,|v|v.key).is_ok()),
            PointPage::Other(Page::DenseLeaf{base,count,..})=>return Ok(key.checked_sub(*base).is_some_and(|i|i<*count as u64)),
            PointPage::Other(Page::Inner{first,slots})=>{let k=slots.partition_point(|(k,_)|*k<=key);id=if k==0{*first}else{slots[k-1].1};},
            _=>return Err(Error::Corrupt("blob in index")),
        }}Err(Error::Corrupt("tree depth"))
    }
    fn get_at(&mut self,m:Meta,key:u64)->Result<Option<Vec<u8>>>{self.get_at_bounded(m,key,MAX_VALUE)}
    fn get_at_bounded(&mut self, m: Meta, key: u64,max:usize) -> Result<Option<Vec<u8>>> {
        let mut id = m.root;
        if id == 0 {
            return Ok(None);
        }
        for _ in 0..MAX_DEPTH {
            let page = self.read_point_page(id, m.pages)?;
            match page.as_ref(){
                PointPage::Leaf{bytes,entries}=>{
                    return match entries.binary_search_by_key(&key,|v|v.key){
                        Ok(i)=>{
                            let e=entries[i];if e.len as usize>max{return Err(Error::Invalid("record exceeds requested byte limit"));}
                            if !e.is_overflow()&&e.codec()==0{let off=e.offset();Ok(Some(bytes[off..off+e.len as usize].to_vec()))}
                            else{Ok(Some(self.read_value(&descriptor_value(bytes,e),m.pages)?))}
                        },Err(_)=>Ok(None)
                    };
                }
                PointPage::Other(Page::DenseLeaf{base,width,count,data})=>{
                    let Some(i)=key.checked_sub(*base).filter(|i|*i<*count as u64) else{return Ok(None);};
                    let width=*width as usize;if width>max{return Err(Error::Invalid("record exceeds requested byte limit"));}
                    let start=(i as usize)*width;return Ok(Some(data[start..start+width].to_vec()));
                }
                PointPage::Other(Page::Inner{first,slots})=>{
                    let k=slots.partition_point(|(k,_)|*k<=key);id=if k==0{*first}else{slots[k-1].1};
                }
                _ => return Err(Error::Corrupt("blob in index")),
            }
        }
        Err(Error::Corrupt("tree depth"))
    }
    pub fn get(&mut self, key: u64) -> Result<Option<Vec<u8>>> {
        self.usable()?;
        self.get_at(self.m, key)
    }
    pub fn stats(&self) -> Result<Stats> {
        self.usable()?;
        Ok(Stats {
            format_version: self.m.version,
            generation: self.m.generation,
            page_size: self.m.ps,
            page_count: self.m.pages,
            record_count: self.m.count,
            committed_bytes: end_offset(self.m.pages, self.m.ps)?,
            file_bytes: self.file.logical_len()?,
            physical_file_bytes: self.file.physical_len()?,
            encrypted: self.file.encrypted(),
            header_degraded: self.header_degraded,
            cached_pages: self.cache.len(),
            cache_hits: self.cache_hits,
            cache_misses: self.cache_misses,
        })
    }
    pub fn transaction(&mut self) -> Result<Tx<'_>> {
        self.usable()?;
        if self.header_degraded {
            return Err(Error::Corrupt(
                "degraded header; export/backup and recover explicitly before writing",
            ));
        }
        self.maybe_refresh_packed_reuse()?;
        let m = self.m;
        let budget = self.dirty_budget_pages;
        Ok(Tx {
            db: self,
            m,
            failed: false,
            snapshot_only:false,
            staged: BTreeMap::new(),
            retired_reuse:BTreeSet::new(),
            rel_reuse_role:RelReuseRole::Disabled,
            rel_reuse_floor:0,
            private_run_recycle:None,
            next_virtual: VIRTUAL_ID,
            budget,
        })
    }
    pub fn put(&mut self, key: u64, value: &[u8]) -> Result<()> {
        let mut t = self.transaction()?;
        t.put(key, value)?;
        t.commit()
    }
    pub fn delete(&mut self, key: u64) -> Result<bool> {
        let mut t = self.transaction()?;
        let d = t.delete(key)?;
        t.commit()?;
        Ok(d)
    }
    fn walk(
        &mut self,
        id: u64,
        limit: u64,
        depth: usize,
        lo: u64,
        hi: u64,
        f: &mut impl FnMut(u64, &[u8]) -> Result<bool>,
    ) -> Result<bool> {
        let mut remaining=limit;
        self.walk_budget(id,limit,depth,lo,hi,f,&mut remaining)
    }
    fn walk_rel_inline_leaf(&mut self,b:&[u8],id:u64,limit:u64,lo:u64,hi:u64,reverse:bool,f:&mut impl FnMut(u64,&[u8])->Result<bool>)->Result<bool>{
        validate_page_header(b,id)?;
        let mut entries=Vec::new();
        if self.m.version==COMPACT_REL_VERSION{packed_raw::decode_rel_entries(b,id,|e|entries.push(e))?;}else{decode_legacy_leaf(b,id,|entry|entries.push(entry))?;}
        let mut visit=|entry:PointEntry|->Result<bool>{
            if entry.key<lo||entry.key>hi{return Ok(true);}
            if entry.is_overflow(){
                let v=descriptor_value(b,entry);let data=self.read_value(&v,limit)?;f(entry.key,&data)
            }else{
                let off=entry.offset();f(entry.key,&b[off..off+entry.len as usize])
            }
        };
        if reverse{for entry in entries.into_iter().rev(){if !visit(entry)?{return Ok(false);}}}
        else{for entry in entries{if !visit(entry)?{return Ok(false);}}}
        Ok(true)
    }
    fn walk_budget(
        &mut self,id:u64,limit:u64,depth:usize,lo:u64,hi:u64,
        f:&mut impl FnMut(u64,&[u8])->Result<bool>,remaining:&mut u64,
    )->Result<bool>{
        *remaining=remaining.checked_sub(1).ok_or(Error::Corrupt("tree traversal exceeds committed pages"))?;
        if depth >= MAX_DEPTH {
            return Err(Error::Corrupt("tree depth"));
        }
        let raw=self.read_page_buffer(id,limit)?;
        if (self.m.version==REL_VERSION&&raw[4]==1)||(self.m.version==COMPACT_REL_VERSION&&raw[4]==5){return self.walk_rel_inline_leaf(&raw,id,limit,lo,hi,false,f);}
        match decode_page_for_mode(&raw,id,self.m.version)? {
            Page::Leaf(e) => {
                for v in e {
                    if v.key >= lo && v.key <= hi {
                        let keep=match &v.value{
                            Value::Inline(b)=>f(v.key,b)?,
                            other=>{let b=self.read_value(other,limit)?;f(v.key,&b)?}
                        };
                        if !keep{return Ok(false);}
                    }
                }
                Ok(true)
            }
            Page::DenseLeaf{base,width,count,data}=>{
                let width=width as usize;let start=lo.saturating_sub(base).min(count as u64) as usize;
                if hi<base{return Ok(true);}
                let end=hi.saturating_sub(base).saturating_add(1).min(count as u64) as usize;
                for i in start..end{
                    if !f(base+i as u64,&data[i*width..(i+1)*width])?{return Ok(false);}
                }
                Ok(true)
            }
            Page::Inner { first, slots } => {
                let start = slots.partition_point(|(k, _)| *k <= lo);
                let end = slots.partition_point(|(k, _)| *k <= hi);
                for i in start..=end {
                    let child = if i == 0 { first } else { slots[i - 1].1 };
                    if !self.walk_budget(child, limit, depth + 1, lo, hi, f,remaining)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            _ => Err(Error::Corrupt("blob in tree")),
        }
    }
    // Reverse range traversal retains the same depth/page budget and
    // authenticated page/value reads as the forward walker.
    fn walk_reverse(&mut self,id:u64,limit:u64,depth:usize,lo:u64,hi:u64,
        f:&mut impl FnMut(u64,&[u8])->Result<bool>)->Result<bool>{
        let mut remaining=limit;self.walk_reverse_budget(id,limit,depth,lo,hi,f,&mut remaining)
    }
    fn walk_reverse_budget(&mut self,id:u64,limit:u64,depth:usize,lo:u64,hi:u64,
        f:&mut impl FnMut(u64,&[u8])->Result<bool>,remaining:&mut u64)->Result<bool>{
        *remaining=remaining.checked_sub(1).ok_or(Error::Corrupt("reverse traversal exceeds committed pages"))?;
        if depth>=MAX_DEPTH{return Err(Error::Corrupt("tree depth"));}
        let raw=self.read_page_buffer(id,limit)?;
        if (self.m.version==REL_VERSION&&raw[4]==1)||(self.m.version==COMPACT_REL_VERSION&&raw[4]==5){return self.walk_rel_inline_leaf(&raw,id,limit,lo,hi,true,f);}
        match decode_page_for_mode(&raw,id,self.m.version)?{
            Page::Leaf(e)=>{for v in e.into_iter().rev(){if v.key>=lo&&v.key<=hi{let keep=match &v.value{Value::Inline(b)=>f(v.key,b)?,other=>{let b=self.read_value(other,limit)?;f(v.key,&b)?}};if !keep{return Ok(false);}}}Ok(true)},
            Page::DenseLeaf{base,width,count,data}=>{
                if hi<base{return Ok(true);}
                let width=width as usize;let start=lo.saturating_sub(base).min(count as u64)as usize;
                let end=hi.saturating_sub(base).saturating_add(1).min(count as u64)as usize;
                for i in (start..end).rev(){if !f(base+i as u64,&data[i*width..(i+1)*width])?{return Ok(false);}}Ok(true)
            }
            Page::Inner{first,slots}=>{
                let start=slots.partition_point(|(k,_)|*k<=lo);let end=slots.partition_point(|(k,_)|*k<=hi);
                for i in (start..=end).rev(){let child=if i==0{first}else{slots[i-1].1};
                    if !self.walk_reverse_budget(child,limit,depth+1,lo,hi,f,remaining)?{return Ok(false);}
                }Ok(true)
            }
            _=>Err(Error::Corrupt("blob in tree"))
        }
    }
    /// Ordered inclusive range; callback returning false cancels without collecting rows.
    pub fn scan(
        &mut self,
        lo: u64,
        hi: u64,
        mut f: impl FnMut(u64, &[u8]) -> Result<bool>,
    ) -> Result<()> {
        self.usable()?;
        if lo <= hi && self.m.root != 0 {
            self.walk(self.m.root, self.m.pages, 0, lo, hi, &mut f)?;
        }
        Ok(())
    }
    fn verify_tree(
        &mut self,
        id: u64,
        depth: usize,
        lo: Option<u64>,
        hi: Option<u64>,
        visitor: &mut impl FnMut(u64, &[u8]) -> Result<()>,
    ) -> Result<(u64, usize)> {
        let mut remaining=self.m.pages;
        self.verify_tree_budget(id,depth,lo,hi,visitor,&mut remaining)
    }
    fn verify_tree_budget(
        &mut self,id:u64,depth:usize,lo:Option<u64>,hi:Option<u64>,
        visitor:&mut impl FnMut(u64,&[u8])->Result<()>,remaining:&mut u64,
    )->Result<(u64,usize)>{
        *remaining=remaining.checked_sub(1).ok_or(Error::Corrupt("tree traversal exceeds committed pages"))?;
        if depth >= MAX_DEPTH {
            return Err(Error::Corrupt("tree depth"));
        }
        let in_range = |k: u64| lo.is_none_or(|l| k >= l) && hi.is_none_or(|h| k < h);
        match self.read_page(id, self.m.pages)? {
            Page::Leaf(entries) => {
                for e in &entries {
                    if !in_range(e.key) {
                        return Err(Error::Corrupt("leaf outside index fence"));
                    }
                    let bytes = self.read_value(&e.value, self.m.pages)?;
                    visitor(e.key, &bytes)?;
                }
                Ok((entries.len() as u64, depth))
            }
            Page::DenseLeaf{base,width,count,data}=>{
                let last=base.checked_add(count as u64-1).ok_or(Error::Corrupt("dense key overflow"))?;
                if !in_range(base)||!in_range(last){return Err(Error::Corrupt("dense leaf outside index fence"));}
                for (i,bytes) in data.chunks_exact(width as usize).enumerate(){visitor(base+i as u64,bytes)?;}
                Ok((count as u64,depth))
            }
            Page::Inner { first, slots } => {
                for (k, _) in &slots {
                    if !in_range(*k) || lo == Some(*k) {
                        return Err(Error::Corrupt("separator outside index fence"));
                    }
                }
                let (mut count, leaf_depth) = self.verify_tree_budget(
                    first,
                    depth + 1,
                    lo,
                    slots.first().map(|v| v.0).or(hi),
                    visitor,remaining,
                )?;
                for (i, (key, child)) in slots.iter().enumerate() {
                    let (n, d) = self.verify_tree_budget(
                        *child,
                        depth + 1,
                        Some(*key),
                        slots.get(i + 1).map(|v| v.0).or(hi),
                        visitor,remaining,
                    )?;
                    if d != leaf_depth {
                        return Err(Error::Corrupt("unbalanced tree"));
                    }
                    count = count
                        .checked_add(n)
                        .ok_or(Error::Corrupt("count overflow"))?;
                }
                Ok((count, leaf_depth))
            }
            _ => Err(Error::Corrupt("blob in tree")),
        }
    }
    /// Verify reachable index fences, balanced depth, values, checksums and recorded count.
    /// Does not repair or discard data. A degraded superblock is reported via Stats.
    pub fn check(&mut self) -> Result<u64> {
        self.verify_each(|_, _| Ok(()))
    }
    /// Full integrity check with caller-specified verification of each actual value, bypassing cached pages.
    pub fn verify_each(
        &mut self,
        mut visitor: impl FnMut(u64, &[u8]) -> Result<()>,
    ) -> Result<u64> {
        self.usable()?;
        self.cache.clear();
        let count = if self.m.root == 0 {
            0
        } else {
            self.verify_tree(self.m.root, 0, None, None, &mut visitor)?
                .0
        };
        if count != self.m.count {
            return Err(Error::Corrupt("record count mismatch"));
        }
        Ok(count)
    }
}

/// Ordered snapshot cursor, bounded by the tree height and one leaf/page per level.
/// The mutable borrow prevents writes during iteration. Terminal corruption is surfaced once.
pub struct RecordCursor<'a> {
    db: &'a mut Db,
    snapshot: Meta,
    stack: Vec<std::vec::IntoIter<u64>>,
    leaf: std::vec::IntoIter<Entry>,
    last: Option<u64>,
    seen: u64,
    remaining_pages:u64,
    done: bool,
}
impl Db {
    pub fn cursor(&mut self) -> Result<RecordCursor<'_>> {
        self.cursor_at(self.m)
    }
    fn cursor_at(&mut self, snapshot: Meta) -> Result<RecordCursor<'_>> {
        self.usable()?;
        let root = snapshot.root;
        Ok(RecordCursor {
            db: self,
            snapshot,
            stack: if root == 0 {
                Vec::new()
            } else {
                vec![vec![root].into_iter()]
            },
            leaf: Vec::new().into_iter(),
            last: None,
            seen: 0,
            remaining_pages:snapshot.pages,
            done: false,
        })
    }
}
impl RecordCursor<'_> {
    fn next_record(&mut self) -> Result<Option<(u64, Vec<u8>)>> {
        loop {
            if let Some(e) = self.leaf.next() {
                if self.last.is_some_and(|k| k >= e.key) {
                    return Err(Error::Corrupt("cursor key order"));
                }
                let v = self.db.read_value(&e.value, self.snapshot.pages)?;
                self.last = Some(e.key);
                self.seen = self
                    .seen
                    .checked_add(1)
                    .ok_or(Error::Corrupt("cursor count overflow"))?;
                return Ok(Some((e.key, v)));
            }
            let Some(top) = self.stack.last_mut() else {
                return if self.seen == self.snapshot.count {
                    Ok(None)
                } else {
                    Err(Error::Corrupt("cursor count mismatch"))
                };
            };
            let Some(id) = top.next() else {
                self.stack.pop();
                continue;
            };
            self.remaining_pages=self.remaining_pages.checked_sub(1).ok_or(Error::Corrupt("cursor traversal exceeds committed pages"))?;
            match self.db.read_page(id, self.snapshot.pages)? {
                Page::Leaf(e) => self.leaf = e.into_iter(),
                Page::Inner { first, slots } => {
                    if self.stack.len() >= MAX_DEPTH {
                        return Err(Error::Corrupt("cursor depth"));
                    }
                    let mut ids = Vec::with_capacity(slots.len() + 1);
                    ids.push(first);
                    ids.extend(slots.into_iter().map(|(_, id)| id));
                    self.stack.push(ids.into_iter());
                }
                _ => return Err(Error::Corrupt("blob in cursor")),
            }
        }
    }
}
impl Iterator for RecordCursor<'_> {
    type Item = Result<(u64, Vec<u8>)>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        match self.next_record() {
            Ok(Some(row)) => Some(Ok(row)),
            Ok(None) => {
                self.done = true;
                None
            }
            Err(e) => {
                self.done = true;
                Some(Err(e))
            }
        }
    }
}

// Only explicit, proven relational tree mutation contexts may reuse pages.
// Every unmodified call site defaults to the safe append-only allocator.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum RelReuseRole{Disabled,Plain,Catalog,NumericPosting,HashPosting}
// Only physical pages allocated and replaced during one non-interleaved
// relational DML run may enter this bounded pool. No committed, fallback,
// earlier savepoint or other-table pages are eligible. Retired pages become
// available only after the entire current row and all index roots are updated.
const PRIVATE_RUN_RECYCLE_LIMIT:usize=8192;
struct PrivateRunRecycle{
    start_pages:u64,
    ready:BTreeSet<u64>,
    pending:BTreeSet<u64>,
}
impl PrivateRunRecycle{
    fn retire(&mut self,id:u64){
        if id>self.start_pages&&id<VIRTUAL_ID&&self.ready.len()+self.pending.len()<PRIVATE_RUN_RECYCLE_LIMIT{
            self.pending.insert(id);
        }
    }
    fn publish(&mut self){self.ready.append(&mut self.pending);}
    fn after(&self,min:u64)->Option<u64>{
        self.ready.range((std::ops::Bound::Excluded(min),std::ops::Bound::Unbounded)).next().copied()
    }
    fn take_after(&mut self,min:u64)->Option<u64>{
        let id=self.after(min)?;self.ready.remove(&id);Some(id)
    }
}
pub struct Tx<'a> {
    db: &'a mut Db,
    m: Meta,
    failed: bool,
    snapshot_only:bool,
    staged: BTreeMap<u64, Page>,
    retired_reuse:BTreeSet<u64>,
    rel_reuse_role:RelReuseRole,
    // Unchanged leaves in legacy semantic trees may contain logical root IDs
    // greater than their leaf ID. New tree root must protect the old fence.
    rel_reuse_floor:u64,
    private_run_recycle:Option<PrivateRunRecycle>,
    next_virtual: u64,
    budget: usize,
}
impl Drop for Tx<'_>{
    fn drop(&mut self){self.end_private_run_recycle();}
}
struct Edit {
    id: u64,
    split: Option<(u64, u64)>,
    existed: bool,
}
impl Tx<'_> {
    /// Number of in-memory dirty page objects (not physical pages). A single edit may temporarily exceed the configured page budget by at most a bounded tree path.
    pub fn buffered_pages(&self) -> usize {
        self.staged.len()
    }
    fn read_node(&mut self, id: u64) -> Result<Page> {
        if id >= VIRTUAL_ID {
            self.staged
                .get(&id)
                .cloned()
                .ok_or(Error::Corrupt("missing private page"))
        } else {
            self.db.read_page(id, self.m.pages)
        }
    }
    pub(crate) fn with_rel_reuse_role<T>(&mut self,role:RelReuseRole,f:impl FnOnce(&mut Self)->Result<T>)->Result<T>{
        let old=self.rel_reuse_role;let old_floor=self.rel_reuse_floor;
        self.rel_reuse_role=role;
        self.rel_reuse_floor=if matches!(role,RelReuseRole::Catalog|RelReuseRole::NumericPosting|RelReuseRole::HashPosting){self.m.root}else{0};
        let result=f(self);self.rel_reuse_role=old;self.rel_reuse_floor=old_floor;result
    }
    pub(crate) fn begin_private_run_recycle(&mut self)->Result<()>{
        if self.snapshot_only||!is_rel_version(self.m.version)||self.private_run_recycle.is_some()||self.db.private_run_read_floor.is_some()||!self.staged.is_empty(){
            return Err(Error::Invalid("invalid private run recycle boundary"));
        }
        let start=self.m.pages;
        self.db.private_run_read_floor=Some(start);
        self.private_run_recycle=Some(PrivateRunRecycle{start_pages:start,ready:BTreeSet::new(),pending:BTreeSet::new()});Ok(())
    }
    pub(crate) fn publish_private_run_retired(&mut self)->Result<()>{
        if let Some(pool)=self.private_run_recycle.as_mut(){
            if !self.staged.is_empty(){return Err(Error::Corrupt("private run retirement with staged pages"));}
            pool.publish();
        }
        Ok(())
    }
    pub(crate) fn end_private_run_recycle(&mut self){
        if let Some(pool)=self.private_run_recycle.take(){
            self.db.cache.invalidate_after(pool.start_pages);
            self.db.private_run_read_floor=None;
        }
    }
    fn record_replaced_page(&mut self,id:u64){
        // Never let the raw incremental retirement path see a relational
        // page. This separate run-local pool has an immutable start fence.
        if is_rel_version(self.m.version){
            if let Some(pool)=self.private_run_recycle.as_mut(){pool.retire(id);}
            return;
        }
        if id!=0&&id<VIRTUAL_ID&&self.db.reuse.as_ref().is_some_and(|pool|self.retired_reuse.len()<pool.retirement_limit()){
            self.retired_reuse.insert(id);
        }
    }
    fn stage(&mut self, id: u64, p: Page) -> Result<u64> {
        if self.snapshot_only{return Err(Error::Invalid("cannot stage writes in snapshot read transaction"));}
        if id >= VIRTUAL_ID {
            if !self.staged.contains_key(&id) {
                return Err(Error::Corrupt("missing private page"));
            }
            self.staged.insert(id, p);
            Ok(id)
        } else {
            self.record_replaced_page(id);
            let fresh = self.next_virtual;
            self.next_virtual = self
                .next_virtual
                .checked_add(1)
                .ok_or(Error::Invalid("private page IDs exhausted"))?;
            self.staged.insert(fresh, p);
            Ok(fresh)
        }
    }
    fn materialize(&mut self, id: u64, depth: usize) -> Result<u64> {
        if id < VIRTUAL_ID {
            return Ok(id);
        }
        if depth >= MAX_DEPTH {
            return Err(Error::Corrupt("private tree depth"));
        }
        let p = self
            .staged
            .remove(&id)
            .ok_or(Error::Corrupt("private page missing or shared"))?;
        let p = match p {
            Page::Inner { first, mut slots } => {
                let first = self.materialize(first, depth + 1)?;
                for (_, child) in &mut slots {
                    *child = self.materialize(*child, depth + 1)?;
                }
                Page::Inner { first, slots }
            }
            Page::Leaf(e) => Page::Leaf(e),
            p@Page::DenseLeaf{..} if self.m.version==DENSE_VERSION=>p,
            _ => return Err(Error::Corrupt("unexpected private blob")),
        };
        let floor=if depth==0{self.rel_reuse_floor}else{0};
        self.append_with_floor(p,floor)
    }
    fn flush_staged(&mut self) -> Result<()> {
        if self.staged.is_empty() {
            return Ok(());
        }
        self.m.root = self.materialize(self.m.root, 0)?;
        if matches!(self.rel_reuse_role,RelReuseRole::Catalog|RelReuseRole::NumericPosting|RelReuseRole::HashPosting){
            self.rel_reuse_floor=self.rel_reuse_floor.max(self.m.root);
        }
        if !self.staged.is_empty() {
            return Err(Error::Corrupt("unreachable private pages"));
        }
        self.next_virtual = VIRTUAL_ID;
        Ok(())
    }
    fn append(&mut self,p:Page)->Result<u64>{self.append_with_floor(p,0)}
    fn append_with_floor(&mut self,p:Page,root_floor:u64)->Result<u64>{
        #[cfg(feature="bench-profile")]
        let allocation_begin=std::time::Instant::now();
        #[cfg(feature="bench-profile")]
        let read_before=io_profile::read_decode_ns();
        if self.snapshot_only{return Err(Error::Invalid("cannot append pages in snapshot read transaction"));}
        let local_allowed=self.private_run_recycle.is_some()&&self.rel_reuse_role!=RelReuseRole::Disabled;
        let reuse_allowed=self.db.reuse.is_some()&&(!is_rel_version(self.m.version)||self.rel_reuse_role!=RelReuseRole::Disabled);
        let reused=if local_allowed||reuse_allowed{
            let mut floor=packed_reuse::max_reference(&p).max(root_floor);
            // Never write a semantic child/root below a referenced physical
            // or logical page. Preserve the existing conservative root fence.
            let semantic=is_rel_version(self.m.version)&&self.rel_reuse_role!=RelReuseRole::Plain;
            let local_eligible=local_allowed&&self.private_run_recycle.as_ref().and_then(|pool|pool.after(floor)).is_some();
            let global_eligible=reuse_allowed&&self.db.reuse.as_ref().is_some_and(|pool|pool.has_after(floor));
            if local_eligible||global_eligible{
                if semantic{floor=floor.max(relational::reuse_semantic_floor(self.db,self.m,&p,self.rel_reuse_role)?);}
                let local=if local_allowed{self.private_run_recycle.as_mut().and_then(|pool|pool.take_after(floor))}else{None};
                local.or_else(||if reuse_allowed{self.db.reuse.as_mut().and_then(|pool|pool.take_after(floor))}else{None})
            }else{None}
        }else{None};
        let id=match reused{
            Some(id)=>{if is_rel_version(self.m.version){self.db.cache.invalidate(id);}id},

            None=>self.m.pages.checked_add(1).ok_or(Error::Invalid("page ID exhausted"))?,
        };
        if (self.m.version!=DENSE_VERSION&&matches!(&p,Page::DenseLeaf{..}))||
            (self.m.version==DENSE_VERSION&&matches!(&p,Page::Leaf(_)|Page::Blob{..})){return Err(Error::Invalid("dense snapshot page mode"));}
        #[cfg(feature="bench-profile")]
        let encode_begin=std::time::Instant::now();
        #[cfg(feature="bench-profile")]
        let allocation_read_ns=io_profile::read_decode_ns().saturating_sub(read_before);
        let b = encode_page_for_mode(&p, self.m.ps as usize,self.m.version)?;
        #[cfg(feature="bench-profile")]
        let write_begin=std::time::Instant::now();
        self.db
            .file
            .seek(SeekFrom::Start(checked_offset(id, self.m.ps)?))?;
        self.db.file.write_all(&b)?;
        #[cfg(feature="bench-profile")]
        io_profile::write(&p,self.rel_reuse_role,reused.is_some(),self.m.ps,
            encode_begin.duration_since(allocation_begin),allocation_read_ns,write_begin.duration_since(encode_begin),write_begin.elapsed());
        self.m.pages = self.m.pages.max(id);
        Ok(id)
    }
    fn value(&mut self, v: &[u8]) -> Result<Value> {
        if v.len() > MAX_VALUE {
            return Err(Error::Invalid("value exceeds 16 MiB"));
        }
        // Legacy relational leaf descriptors already support any bounded
        // inline length. The old universal 512-byte threshold forced each
        // ordinary medium metadata row onto a whole overflow page. Keep
        // each inline entry at most half of one leaf payload budget, so
        // two such entries fit and ordinary mutation splits remain valid.
        // Packed/compressed raw and replicated formats retain old bounds.
        let inline_limit=if is_rel_version(self.m.version){
            ((self.m.ps as usize-PAGE_HEADER)/2).saturating_sub(LEAF_SLOT)
        }else{512};
        if v.len()<=inline_limit{
            return Ok(if self.m.version==COMPRESSED_RAW_VERSION{packed_raw::compress(v)}else{Value::Inline(v.to_vec())});
        }
        let mut next = 0;
        for c in v.chunks(self.m.ps as usize - PAGE_HEADER).rev() {
            next = self.append(Page::Blob {
                next,
                data: c.to_vec(),
            })?;
        }
        Ok(Value::Overflow {
            first: next,
            len: v.len() as u32,
        })
    }
    fn stage_edited(&mut self,id:u64,p:Page,moved:bool)->Result<u64>{
        if !moved{return self.stage(id,p);}
        if self.snapshot_only||id<VIRTUAL_ID||self.staged.contains_key(&id){
            return Err(Error::Corrupt("invalid private edit page ownership"));
        }
        self.staged.insert(id,p);
        Ok(id)
    }
    fn edit(&mut self, id: u64, key: u64, value: &Option<Value>, depth: usize) -> Result<Edit> {
        if depth >= MAX_DEPTH {
            return Err(Error::Corrupt("tree depth"));
        }
        // Move a private page into the edit. Failed modifications poison the
        // transaction; no committed or snapshot page is modified in place.
        let moved = id >= VIRTUAL_ID;
        let p = if moved {
            self.staged.remove(&id).ok_or(Error::Corrupt("missing private edit page"))?
        } else if id == 0 {
            Page::Leaf(Vec::new())
        } else {
            self.read_node(id)?
        };
        match p {
            Page::Leaf(mut e) => {
                let pos = e.binary_search_by_key(&key, |v| v.key);
                let existed = pos.is_ok();
                match (pos, value) {
                    (Ok(i), Some(v)) => e[i].value = v.clone(),
                    (Ok(i), None) => {
                        e.remove(i);
                    }
                    (Err(i), Some(v)) => e.insert(
                        i,
                        Entry {
                            key,
                            value: v.clone(),
                        },
                    ),
                    (Err(_), None) => {
                        if moved { self.stage_edited(id, Page::Leaf(e), true)?; }
                        return Ok(Edit {
                            id,
                            split: None,
                            existed: false,
                        });
                    }
                }
                let leaf_bytes=profile_layout(||leaf_bytes_mode(&e,self.m.version));
                if leaf_bytes <= self.m.ps as usize {
                    return Ok(Edit {
                        id: self.stage_edited(id, Page::Leaf(e), moved)?,
                        split: None,
                        existed,
                    });
                }
                let mid = choose_leaf_split(&e,self.m.ps as usize,self.m.version)
                    .ok_or(Error::Invalid("no valid leaf split"))?;
                let right = e.split_off(mid);
                let sep = right[0].key;
                if leaf_bytes_mode(&e,self.m.version) > self.m.ps as usize || leaf_bytes_mode(&right,self.m.version) > self.m.ps as usize {
                    return Err(Error::Invalid("leaf split overflow"));
                }
                let left = self.stage_edited(id, Page::Leaf(e), moved)?;
                let right = self.stage(0, Page::Leaf(right))?;
                Ok(Edit {
                    id: left,
                    split: Some((sep, right)),
                    existed,
                })
            }
            Page::Inner {
                mut first,
                mut slots,
            } => {
                let i = slots.partition_point(|(k, _)| *k <= key);
                let child = if i == 0 { first } else { slots[i - 1].1 };
                let edit = self.edit(child, key, value, depth + 1)?;
                if edit.id == child && edit.split.is_none() {
                    if moved { self.stage_edited(id, Page::Inner { first, slots }, true)?; }
                    return Ok(Edit {
                        id,
                        split: None,
                        existed: edit.existed,
                    });
                }
                if i == 0 {
                    first = edit.id
                } else {
                    slots[i - 1].1 = edit.id
                }
                if let Some(s) = edit.split {
                    slots.insert(i, s)
                }
                if PAGE_HEADER + slots.len() * INNER_SLOT <= self.m.ps as usize {
                    return Ok(Edit {
                        id: self.stage_edited(id, Page::Inner { first, slots }, moved)?,
                        split: None,
                        existed: edit.existed,
                    });
                }
                let mid = slots.len() / 2;
                let right = slots.split_off(mid + 1);
                let (sep, rfirst) = slots.pop().unwrap();
                let left = self.stage_edited(id, Page::Inner { first, slots }, moved)?;
                let right = self.stage(
                    0,
                    Page::Inner {
                        first: rfirst,
                        slots: right,
                    },
                )?;
                Ok(Edit {
                    id: left,
                    split: Some((sep, right)),
                    existed: edit.existed,
                })
            }
            _ => Err(Error::Corrupt("blob in tree")),
        }
    }
    fn push_level(
        &mut self,
        levels: &mut Vec<Vec<(u64, u64)>>,
        level: usize,
        descriptor: (u64, u64),
    ) -> Result<()> {
        if level >= MAX_DEPTH {
            return Err(Error::Invalid("tree depth exceeded"));
        }
        if levels.len() <= level {
            levels.resize_with(level + 1, Vec::new)
        }
        levels[level].push(descriptor);
        let capacity = (self.m.ps as usize - PAGE_HEADER) / INNER_SLOT + 1;
        if levels[level].len() == capacity {
            let d = self.flush_level(levels, level)?;
            self.push_level(levels, level + 1, d)?;
        }
        Ok(())
    }
    fn flush_level(&mut self, levels: &mut [Vec<(u64, u64)>], level: usize) -> Result<(u64, u64)> {
        let mut group = std::mem::take(&mut levels[level]);
        let (key, first) = group.remove(0);
        let id = self.append(Page::Inner {
            first,
            slots: group,
        })?;
        Ok((key, id))
    }
    /// Overwrite an existing packed record without altering key, width,
    /// leaf cardinality or B+ separators. COW retains old committed pages.
    fn edit_dense(&mut self,id:u64,key:u64,value:&[u8],depth:usize)->Result<u64>{
        if id==0{return Err(Error::NotFound);}
        if depth>=MAX_DEPTH{return Err(Error::Corrupt("dense edit tree depth"));}
        match self.read_node(id)?{
            Page::DenseLeaf{base,width,count,mut data}=>{
                let i=key.checked_sub(base).filter(|i|*i<count as u64).ok_or(Error::NotFound)? as usize;
                let w=width as usize;if value.len()!=w{return Err(Error::Invalid("dense overwrite requires existing fixed width"));}
                let start=i*w;
                if &data[start..start+w]==value{return Ok(id);}
                data[start..start+w].copy_from_slice(value);
                self.stage(id,Page::DenseLeaf{base,width,count,data})
            }
            Page::Inner{mut first,mut slots}=>{
                let i=slots.partition_point(|(k,_)|*k<=key);
                let child=if i==0{first}else{slots[i-1].1};
                let edited=self.edit_dense(child,key,value,depth+1)?;
                if edited==child{return Ok(id);}
                if i==0{first=edited}else{slots[i-1].1=edited}
                self.stage(id,Page::Inner{first,slots})
            }
            _=>Err(Error::Corrupt("dense edit encountered non-dense page"))
        }
    }
    pub(crate) fn overwrite_dense(&mut self,key:u64,value:&[u8])->Result<()>{
        if self.failed||self.m.version!=DENSE_VERSION{return Err(Error::Invalid("dense overwrite requires healthy mode4 transaction"));}
        let result=(||{self.m.root=self.edit_dense(self.m.root,key,value,0)?;
            if self.staged.len()>=self.budget{self.flush_staged()?;}Ok(())
        })();
        if result.is_err(){self.failed=true;}
        result
    }
    /// Dense snapshot bulk loader: contiguous keys, fixed-width inline bytes,
    /// bounded by one packed page and one index level group. No per-row heap
    /// allocation or ordinary leaf slot overhead. One native durable commit.
    pub(crate) fn bulk_load_dense<V:AsRef<[u8]>>(&mut self,width:u32,rows:impl IntoIterator<Item=Result<(u64,V)>>)->Result<u64>{
        if self.failed||self.m.version!=DENSE_VERSION||self.m.root!=0||!(1..=512).contains(&width){return Err(Error::Invalid("dense bulk requires empty mode4 and width 1..512"));}
        let result=(||{
            let capacity=(self.m.ps as usize-PAGE_HEADER)/(width as usize);
            let mut levels:Vec<Vec<(u64,u64)>>=Vec::new();let mut data=Vec::with_capacity(capacity*width as usize);
            let mut base=0u64;let mut n=0usize;let mut last:Option<u64>=None;let mut total=0u64;
            for row in rows{
                let (key,value)=row?;let value=value.as_ref();
                if value.len()!=width as usize||last.is_some_and(|k|k.checked_add(1)!=Some(key)){return Err(Error::Invalid("dense values fixed width and keys strictly contiguous"));}
                if n==capacity{
                    let bytes=std::mem::replace(&mut data,Vec::with_capacity(capacity*width as usize));
                    let id=self.append(Page::DenseLeaf{base,width,count:n as u32,data:bytes})?;
                    self.push_level(&mut levels,0,(base,id))?;n=0;
                }
                if n==0{base=key;}
                data.extend_from_slice(value);n+=1;last=Some(key);total=total.checked_add(1).ok_or(Error::Invalid("dense record count overflow"))?;
            }
            if n>0{let id=self.append(Page::DenseLeaf{base,width,count:n as u32,data})?;self.push_level(&mut levels,0,(base,id))?;}
            while let Some(low)=levels.iter().position(|v|!v.is_empty()){
                let highest=levels.iter().rposition(|v|!v.is_empty()).unwrap();
                if low==highest&&levels[low].len()==1{self.m.root=levels[low][0].1;break;}
                let d=self.flush_level(&mut levels,low)?;self.push_level(&mut levels,low+1,d)?;
            }
            self.m.count=total;Ok(total)
        })();
        if result.is_err(){self.failed=true;}
        result
    }
    /// Build a balanced tree from strictly increasing keys into a newly created empty store.
    /// The iterator is consumed once; memory is bounded by the tree height, page size and one value.
    /// All records become visible only on commit. An error poisons this transaction.
    pub fn bulk_load_sorted<V: AsRef<[u8]>>(
        &mut self,
        rows: impl IntoIterator<Item = Result<(u64, V)>>,
    ) -> Result<u64> {
        if self.failed || self.m.root != 0 {
            return Err(Error::Invalid("bulk load requires a new empty store"));
        }
        let result = (|| {
            let mut levels: Vec<Vec<(u64, u64)>> = Vec::new();
            let mut leaf = Vec::new();
            let mut used = PAGE_HEADER;
            let mut last = None;
            let mut count = 0u64;
            for row in rows {
                let (key, bytes) = row?;
                if last.is_some_and(|k| k >= key) {
                    return Err(Error::Invalid("bulk keys must be strictly increasing"));
                }
                let value = self.value(bytes.as_ref())?;
                let mut cost=entry_cost(leaf.last().map(|e:&Entry|e.key),key,&value,self.m.version);
                if used + cost > self.m.ps as usize {
                    let first: u64 = leaf
                        .first()
                        .map(|e: &Entry| e.key)
                        .ok_or(Error::Invalid("empty leaf"))?;
                    let id = self.append(Page::Leaf(std::mem::take(&mut leaf)))?;
                    self.push_level(&mut levels, 0, (first, id))?;
                    used = PAGE_HEADER;
                    cost=entry_cost(None,key,&value,self.m.version);
                }
                leaf.push(Entry { key, value });
                used += cost;
                last = Some(key);
                count = count
                    .checked_add(1)
                    .ok_or(Error::Invalid("count overflow"))?;
            }
            if let Some(first) = leaf.first().map(|e| e.key) {
                let id = self.append(Page::Leaf(leaf))?;
                self.push_level(&mut levels, 0, (first, id))?;
            }
            while let Some(low) = levels.iter().position(|v| !v.is_empty()) {
                let highest = levels.iter().rposition(|v| !v.is_empty()).unwrap();
                if low == highest && levels[low].len() == 1 {
                    self.m.root = levels[low][0].1;
                    break;
                }
                let d = self.flush_level(&mut levels, low)?;
                self.push_level(&mut levels, low + 1, d)?;
            }
            self.m.count = count;
            Ok(count)
        })();
        if result.is_err() {
            self.failed = true
        }
        result
    }
    fn modify(&mut self, key: u64, value: Option<&[u8]>) -> Result<bool> {
        if self.failed {
            return Err(Error::Invalid("failed transaction"));
        }
        let res = (|| {
            let v = value.map(|v| self.value(v)).transpose()?;
            let e = self.edit(self.m.root, key, &v, 0)?;
            self.m.root = if let Some(s) = e.split {
                self.stage(
                    0,
                    Page::Inner {
                        first: e.id,
                        slots: vec![s],
                    },
                )?
            } else {
                e.id
            };
            if !e.existed && v.is_some() {
                self.m.count = self
                    .m
                    .count
                    .checked_add(1)
                    .ok_or(Error::Invalid("record count exhausted"))?
            }
            if e.existed && v.is_none() {
                self.m.count = self
                    .m
                    .count
                    .checked_sub(1)
                    .ok_or(Error::Corrupt("record count underflow"))?
            }
            if self.staged.len() >= self.budget {
                self.flush_staged()?;
            }
            Ok(e.existed)
        })();
        if res.is_err() {
            self.failed = true
        }
        res
    }
    pub fn get(&mut self, key: u64) -> Result<Option<Vec<u8>>> {
        if self.failed {
            return Err(Error::Invalid("failed transaction"));
        }
        let mut id = self.m.root;
        if id == 0 {
            return Ok(None);
        }
        for _ in 0..MAX_DEPTH {
            if id >= VIRTUAL_ID {
                // Transaction-private lookups borrow a staged node directly;
                // copy only the requested value, not every row in its page.
                match self.staged.get(&id).ok_or(Error::Corrupt("missing private lookup page"))? {
                    Page::Leaf(entries) => {
                        return match entries.binary_search_by_key(&key,|v|v.key){
                            Ok(i)=>Ok(Some(self.db.read_value(&entries[i].value,self.m.pages)?)),
                            Err(_)=>Ok(None),
                        };
                    }
                    Page::Inner{first,slots} => {
                        let i=slots.partition_point(|(k,_)|*k<=key);
                        id=if i==0{*first}else{slots[i-1].1};
                        continue;
                    }
                    _=>return Err(Error::Corrupt("blob in index")),
                }
            }
            let p = if self.db.reuse.is_some()&&!is_rel_version(self.m.version){
                // Raw reuse retains its original conservative bypass.
                // Relational reuse invalidates the specific physical ID at
                // allocation; each eligible ID is issued at most once until
                // a new two-header boundary scan, including after rollback.
                Arc::new(self.db.read_point_uncached(id,self.m.pages)?)
            } else {
                self.db.read_point_page(id, self.m.pages)?
            };
            match p.as_ref() {
                PointPage::Leaf{bytes,entries}=>{
                    return match entries.binary_search_by_key(&key,|v|v.key){
                        Ok(i)=>{let e=entries[i];if !e.is_overflow()&&e.codec()==0{let off=e.offset();Ok(Some(bytes[off..off+e.len as usize].to_vec()))}else{Ok(Some(self.db.read_value(&descriptor_value(bytes,e),self.m.pages)?))}},
                        Err(_)=>Ok(None)
                    };
                }
                PointPage::Other(Page::Leaf(e))=>{
                    return match e.binary_search_by_key(&key,|v|v.key){
                        Ok(i)=>Ok(Some(self.db.read_value(&e[i].value,self.m.pages)?)),Err(_)=>Ok(None)
                    }
                }
                PointPage::Other(Page::Inner{first,slots})=>{
                    let i=slots.partition_point(|(k,_)|*k<=key);id=if i==0{*first}else{slots[i-1].1};
                }
                _ => return Err(Error::Corrupt("blob in index")),
            }
        }
        Err(Error::Corrupt("tree depth"))
    }
    pub fn put(&mut self, key: u64, v: &[u8]) -> Result<()> {
        self.modify(key, Some(v)).map(|_| ())
    }
    pub fn insert(&mut self, key: u64, v: &[u8]) -> Result<()> {
        if self.get(key)?.is_some() {
            return Err(Error::Exists);
        }
        self.put(key, v)
    }
    pub fn update(&mut self, key: u64, v: &[u8]) -> Result<()> {
        if self.get(key)?.is_none() {
            return Err(Error::NotFound);
        }
        self.put(key, v)
    }
    pub fn delete(&mut self, key: u64) -> Result<bool> {
        self.modify(key, None)
    }
    /// Drop or explicitly roll back: no commit header is published.
    pub fn rollback(self) {}
    /// Data sync precedes publishing the alternate checksummed superblock.
    pub fn commit(self) -> Result<()> {self.commit_impl(None)}
    pub(crate) fn commit_journal(self,path:&Path)->Result<()>{self.commit_impl(Some(path))}
    fn commit_impl(mut self,journal_path:Option<&Path>) -> Result<()> {
        if self.snapshot_only{return Err(Error::Invalid("cannot commit snapshot read transaction"));}
        if self.failed {
            return Err(Error::Invalid("failed transaction"));
        }
        #[cfg(unix)]
        if self.db.pitr.is_some()&&journal_path.is_none(){
            return Err(Error::Invalid("PITR attached database requires journaled commit"));
        }
        self.flush_staged()?;
        if self.m.root == self.db.m.root && self.m.pages == self.db.m.pages {
            return Ok(());
        }
        self.m.generation = self
            .db
            .m
            .generation
            .checked_add(1)
            .ok_or(Error::Invalid("generation exhausted"))?;
        #[cfg(unix)]
        let archive_time=match self.db.pitr.as_ref(){Some(a)=>a.next_recorded_time()?,None=>None};
        self.db.poisoned = true;
        #[cfg(feature="bench-profile")]
        let sync_begin=std::time::Instant::now();
        self.db.file.sync_data()?;
        #[cfg(feature="bench-profile")]
        io_profile::data_sync(sync_begin.elapsed());
        #[cfg(all(test,unix,feature="pq-identity"))]
        if self.m.version==REPLICATED_RAW_VERSION{replicated_apply::crash_at("before_native_header");}
        if let Some(path)=journal_path {
            #[cfg(test)] journal::crash_at("before_intent");
            journal::write_intent(&self.db.file,self.db.m,self.m,path)?;
            #[cfg(test)] journal::crash_at("after_intent");
        }
        #[cfg(unix)]
        if let Some(archive)=self.db.pitr.as_mut(){
            // Native intent was persisted first. Archive segment must be
            // durable before publishing the source superblock; any failure
            // leaves owner poisoned and pending intent available for explicit
            // operator recovery. Durable archive record is the redo decision.
            archive.append(&mut self.db.file,self.db.m,self.m,archive_time)?;
            #[cfg(test)] pitr::crash_at("after_archive_sync");
        }
        self.db
            .file
            .seek(SeekFrom::Start((self.m.generation % 2) * HEADER_SLOT))?;
        self.db.file.write_all(&encode_header(self.m))?;
        #[cfg(feature="bench-profile")]
        let sync_begin=std::time::Instant::now();
        self.db.file.sync_all()?;
        #[cfg(feature="bench-profile")]
        io_profile::header_sync(sync_begin.elapsed());
        #[cfg(all(test,unix,feature="pq-identity"))]
        if self.m.version==REPLICATED_RAW_VERSION{replicated_apply::crash_at("after_native_header");}
        self.db.m = self.m;
        if let Some(pool)=self.db.reuse.as_mut(){
            pool.committed(std::mem::take(&mut self.retired_reuse));
        }
        if let Some(path)=journal_path {
            #[cfg(test)] journal::crash_at("after_header");
            journal::clear_committed(path)?;
        }
        self.db.poisoned = false;
        self.db.header_degraded = false;
        Ok(())
    }
}
#[cfg(test)]
mod unit {
    use super::*;
    #[test]
    fn crc_reference() {
        assert_eq!(crc(b"123456789"), 0xe3069283);
    }
    #[test]
    fn slicing_matches_original_crc_and_chunking() {
        let mut data = vec![0u8; 2048];
        let mut state = 341u64;
        for b in &mut data {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *b = state as u8;
        }
        for len in 0..=2048 {
            let d = &data[..len];
            let mut ref_crc = !0u32;
            for &b in d {
                ref_crc = CRC_TABLE[((ref_crc ^ u32::from(b)) & 255) as usize] ^ (ref_crc >> 8);
            }
            assert_eq!(crc(d), !ref_crc);
            let mut c = !0u32;
            for part in d.chunks(13) {
                c = crc_update(c, part)
            }
            assert_eq!(!c, !ref_crc);
        }
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn android_flock_shim_semantics() {
        let p = std::env::temp_dir().join(format!("atomdb-lock-shim-{}", std::process::id()));
        let a = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&p)
            .unwrap();
        let b = OpenOptions::new().read(true).write(true).open(&p).unwrap();
        posix_flock(&a, 2 | 4).unwrap();
        assert_eq!(
            posix_flock(&b, 2 | 4).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        posix_flock(&a, 8).unwrap();
        posix_flock(&b, 2 | 4).unwrap();
        posix_flock(&b, 8).unwrap();
        drop(a);
        drop(b);
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn offsets() {
        assert!(checked_offset(u64::MAX, 4096).is_err());
        assert_eq!(checked_offset(1, 4096).unwrap(), 8192);
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        // Release the advisory lock explicitly even if a concurrently launched
        // child temporarily inherited the file description before exec.
        let _ = unlock_file(self.file.raw());
    }
}

/// Internal bounded sorted packer whose state can be retained while independent
/// child trees are built in the same transaction. Used for value-to-posting
/// indexes: no unbounded vector of distinct-value descriptors.
struct PackedBuilder {
    levels: Vec<Vec<(u64,u64)>>,
    leaf: Vec<Entry>,
    used:usize,
    last:Option<u64>,
    count:u64,
}
impl PackedBuilder {
    fn new()->Self{
        Self{levels:Vec::new(),leaf:Vec::new(),used:PAGE_HEADER,last:None,count:0}
    }
    fn push(&mut self,tx:&mut Tx<'_>,key:u64,bytes:&[u8])->Result<()>{
        if self.last.is_some_and(|k|k>=key){return Err(Error::Invalid("packed keys must be strictly increasing"));}
        let value=tx.value(bytes)?;
        let mut cost=entry_cost(self.leaf.last().map(|e|e.key),key,&value,tx.m.version);
        if self.used+cost>tx.m.ps as usize{
            let first=self.leaf.first().map(|e|e.key).ok_or(Error::Invalid("empty packed leaf"))?;
            let id=tx.append(Page::Leaf(std::mem::take(&mut self.leaf)))?;
            tx.push_level(&mut self.levels,0,(first,id))?;
            self.used=PAGE_HEADER;
            cost=entry_cost(None,key,&value,tx.m.version);
        }
        self.leaf.push(Entry{key,value});self.used+=cost;self.last=Some(key);
        self.count=self.count.checked_add(1).ok_or(Error::Invalid("packed count overflow"))?;
        Ok(())
    }
    fn finish(mut self,tx:&mut Tx<'_>)->Result<u64>{
        if let Some(first)=self.leaf.first().map(|e|e.key){
            let id=tx.append(Page::Leaf(self.leaf))?;
            tx.push_level(&mut self.levels,0,(first,id))?;
        }
        tx.m.root=0;
        while let Some(low)=self.levels.iter().position(|v|!v.is_empty()){
            let highest=self.levels.iter().rposition(|v|!v.is_empty()).unwrap();
            if low==highest&&self.levels[low].len()==1{tx.m.root=self.levels[low][0].1;break;}
            let d=tx.flush_level(&mut self.levels,low)?;
            tx.push_level(&mut self.levels,low+1,d)?;
        }
        tx.m.count=self.count;
        Ok(self.count)
    }
}

pub mod ffi;
mod fulltext;
pub mod rollback_anchor;
pub mod snapshot;
pub mod journal;
#[cfg(unix)]
pub mod pitr;
mod rotatable_envelope;
#[cfg(feature="pq-identity")]
pub mod pq_dek_envelope;
#[cfg(feature="pq-identity")]
mod pq_only_envelope;
pub mod process_hardening;
pub mod rotation;
#[cfg(feature="server")]
pub mod server;
#[cfg(feature="server")]
pub mod distributed;
#[cfg(feature="server-pq")]
pub mod topology;
#[cfg(feature="server")]
pub mod remote_sql;
#[cfg(test)]
mod fuzz_regression;

#[cfg(test)]
mod point_cache_tests{
    use super::*;
    #[test]
    fn descriptors_are_compact_and_clock_is_bounded(){
        assert_eq!(std::mem::size_of::<PointEntry>(),16);
        let e=PointEntry::inline(u64::MAX,65536,0);
        assert_eq!(e.offset(),65536);assert!(!e.is_overflow());assert_eq!(e.codec(),0);
        let e=PointEntry::compressed(1,65535,512,500,2);
        assert_eq!((e.offset(),e.codec(),e.stored_len()),(65535,2,500));
        let p=||Arc::new(PointPage::Other(Page::Leaf(vec![])));
        let mut cache=PointCache::default();
        for id in 1..10000{cache.insert(id,p(),16);assert!(cache.len()<=16);assert!(cache.get(id).is_some());}
        cache.clear();assert_eq!(cache.len(),0);assert!(cache.get(9999).is_none());
    }
}
