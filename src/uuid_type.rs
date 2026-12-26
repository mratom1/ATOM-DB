//! Canonical UUID text and fixed 128-bit storage, no generation or randomness claim.
use crate::{Error,Result};
pub fn parse_uuid(s:&str)->Result<[u8;16]>{
 let b=s.as_bytes();
 if b.len()!=36||[8,13,18,23].iter().any(|i|b[*i]!=b'-'){return Err(Error::Invalid("UUID requires 8-4-4-4-12 hex"));}
 fn hex(b:u8)->Option<u8>{match b{b'0'..=b'9'=>Some(b-b'0'),b'a'..=b'f'=>Some(b-b'a'+10),b'A'..=b'F'=>Some(b-b'A'+10),_=>None}}
 let mut out=[0u8;16];let mut cursor=0;
 for i in 0..16{
  if [8,13,18,23].contains(&cursor){cursor+=1;}
  let hi=hex(b[cursor]).ok_or(Error::Invalid("invalid UUID hex"))?;
  let lo=hex(b[cursor+1]).ok_or(Error::Invalid("invalid UUID hex"))?;
  out[i]=(hi<<4)|lo;cursor+=2;
 }
 Ok(out)
}
pub fn format_uuid(bytes:&[u8;16])->String{
 const HEX:&[u8;16]=b"0123456789abcdef";
 let mut s=String::with_capacity(36);
 for(i,b)in bytes.iter().enumerate(){if [4,6,8,10].contains(&i){s.push('-');}s.push(HEX[(b>>4)as usize]as char);s.push(HEX[(b&15)as usize]as char);}
 s
}
