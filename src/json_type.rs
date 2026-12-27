//! Bounded strict JSON syntax parser. Preserve the exact source bytes,
//! including whitespace, number spelling and duplicate object keys.
//! No conversion through floating point or lossy map representation.
use crate::{Error,Result};
use std::{borrow::Cow,fmt};
pub const MAX_JSON_BYTES:usize=1024*1024;
const MAX_DEPTH:usize=128;
const MAX_PATH_BYTES:usize=4096;
const MAX_PATH_STEPS:usize=64;
#[derive(Debug,Clone,PartialEq,Eq)]
enum PathStep{Key(String),Index(usize)}
/// Deterministic, bounded JSON path: $, .identifier, ["JSON string"], [index].
/// No wildcards, recursive descent, negative indices or implicit coercions.
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct JsonPath{source:String,steps:Vec<PathStep>}
impl JsonPath{
 pub fn parse(s:&str)->Result<Self>{
  if s.len()>MAX_PATH_BYTES||!s.starts_with('$'){return Err(Error::Invalid("JSON path must start with $ and fit 4 KiB"));}
  let mut p=Parser{b:s.as_bytes(),pos:1};let mut steps=Vec::new();
  while p.pos<p.b.len(){
   if steps.len()>=MAX_PATH_STEPS{return Err(Error::Invalid("JSON path exceeds 64 steps"));}
   if p.take(b'.'){
    let start=p.pos;
    if !p.peek().is_some_and(|c|c.is_ascii_alphabetic()||c==b'_'){return Err(Error::Invalid("JSON path identifier"));}
    p.pos+=1;
    while p.peek().is_some_and(|c|c.is_ascii_alphanumeric()||c==b'_'){p.pos+=1;}
    steps.push(PathStep::Key(s[start..p.pos].to_owned()));
   }else if p.take(b'['){
    if p.peek()==Some(b'"'){
     let start=p.pos;p.string()?;let key=decode_quoted(&s[start..p.pos])?.into_owned();p.expect(b']')?;steps.push(PathStep::Key(key));
    }else{
     let start=p.pos;p.digits()?;let raw=&s[start..p.pos];
     if raw.len()>1&&raw.starts_with('0'){return Err(Error::Invalid("JSON path array index leading zero"));}
     let index=raw.parse::<u32>().map_err(|_|Error::Invalid("JSON path array index bound"))? as usize;p.expect(b']')?;
     steps.push(PathStep::Index(index));
    }
   }else{return Err(Error::Invalid("unsupported JSON path syntax"));}
  }
  Ok(Self{source:s.to_owned(),steps})
 }
 pub fn as_str(&self)->&str{&self.source}
}
/// Decode a validated quoted string without normalizing Unicode. Borrow common
/// escape-free strings, allocating only for actual escapes.
fn decode_quoted(s:&str)->Result<Cow<'_,str>>{
 let inner=s.strip_prefix('"').and_then(|x|x.strip_suffix('"')).ok_or(Error::Invalid("JSON string framing"))?;
 if !inner.as_bytes().contains(&b'\\'){return Ok(Cow::Borrowed(inner));}
 let mut p=Parser{b:inner.as_bytes(),pos:0};let mut out=String::with_capacity(inner.len());
 while p.pos<p.b.len(){
  let start=p.pos;
  while p.peek().is_some_and(|x|x!=b'\\'){p.pos+=1;}
  out.push_str(&inner[start..p.pos]);
  if !p.take(b'\\'){break;}
  let c=p.peek().ok_or(Error::Invalid("JSON escape"))?;p.pos+=1;
  match c{
   b'"'=>out.push('"'),b'\\'=>out.push('\\'),b'/'=>out.push('/'),b'b'=>out.push('\u{8}'),b'f'=>out.push('\u{c}'),b'n'=>out.push('\n'),b'r'=>out.push('\r'),b't'=>out.push('\t'),
   b'u'=>{let n=p.hex4()? as u32;
    let scalar=if (0xd800..=0xdbff).contains(&n){p.expect(b'\\')?;p.expect(b'u')?;let lo=p.hex4()? as u32;
     if !(0xdc00..=0xdfff).contains(&lo){return Err(Error::Invalid("unpaired JSON surrogate"));}
     0x10000+((n-0xd800)<<10)+(lo-0xdc00)
    }else{n};
    out.push(char::from_u32(scalar).ok_or(Error::Invalid("invalid JSON Unicode scalar"))?);
   }
   _=>return Err(Error::Invalid("invalid JSON escape")),
  }
 }
 Ok(Cow::Owned(out))
}
#[derive(Debug,Clone,PartialEq,Eq,Hash,PartialOrd,Ord)]
pub struct Json(String);
impl Json{
 pub fn parse(s:&str)->Result<Self>{
  if s.len()>MAX_JSON_BYTES{return Err(Error::Invalid("JSON exceeds 1 MiB"));}
  let mut parser=Parser{b:s.as_bytes(),pos:0};
  parser.ws();parser.value(0)?;parser.ws();
  if parser.pos!=parser.b.len(){return Err(Error::Invalid("trailing JSON data"));}
  Ok(Self(s.to_owned()))
 }
 pub fn as_str(&self)->&str{&self.0}
 pub fn as_bytes(&self)->&[u8]{self.0.as_bytes()}
 /// Exact selected source fragment, excluding only outer JSON whitespace.
 /// For duplicate object keys the last decoded equal key wins; a missing
 /// child of that last value does not fall back to an earlier duplicate.
 pub fn extract<'a>(&'a self,path:&JsonPath)->Result<Option<&'a str>>{
  let mut p=Parser{b:self.0.as_bytes(),pos:0};
  let span=p.path_value(&self.0,&path.steps,0)?;
  p.ws();if p.pos!=p.b.len(){return Err(Error::Corrupt("validated JSON trailing bytes"));}
  Ok(span.map(|(a,b)|&self.0[a..b]))
 }
 /// Extract a JSON value with its exact stored spelling and without reparsing.
 pub fn extract_json(&self,path:&JsonPath)->Result<Option<Json>>{
  Ok(self.extract(path)?.map(|s|Self(s.to_owned())))
 }
 /// Text for strings (decoded), numbers (exact spelling), and booleans.
 /// Missing paths, JSON null, arrays and objects produce None.
 pub fn scalar_text<'a>(&'a self,path:&JsonPath)->Result<Option<Cow<'a,str>>>{
  match self.extract(path)?{
   None|Some("null")=>Ok(None),
   Some(s) if s.starts_with('"')=>Ok(Some(decode_quoted(s)?)),
   Some(s) if s.starts_with('{')||s.starts_with('[')=>Ok(None),
   Some(s)=>Ok(Some(Cow::Borrowed(s))),
  }
 }

}
impl fmt::Display for Json{fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str(&self.0)}}
struct Parser<'a>{b:&'a[u8],pos:usize}
impl Parser<'_>{
 fn peek(&self)->Option<u8>{self.b.get(self.pos).copied()}
 fn take(&mut self,c:u8)->bool{if self.peek()==Some(c){self.pos+=1;true}else{false}}
 fn expect(&mut self,c:u8)->Result<()>{if self.take(c){Ok(())}else{Err(Error::Invalid("invalid JSON punctuation"))}}
 fn ws(&mut self){while matches!(self.peek(),Some(b' '|b'\t'|b'\n'|b'\r')){self.pos+=1;}}
 fn word(&mut self,s:&[u8])->Result<()>{if self.b.get(self.pos..).is_some_and(|x|x.starts_with(s)){self.pos+=s.len();Ok(())}else{Err(Error::Invalid("invalid JSON literal"))}}
 fn value(&mut self,depth:usize)->Result<()>{
  if depth>MAX_DEPTH{return Err(Error::Invalid("JSON nesting exceeds 128"));}
  self.ws();
  match self.peek(){
   Some(b'{')=>self.object(depth),
   Some(b'[')=>self.array(depth),
   Some(b'"')=>self.string(),
   Some(b't')=>self.word(b"true"),Some(b'f')=>self.word(b"false"),Some(b'n')=>self.word(b"null"),
   Some(b'-'|b'0'..=b'9')=>self.number(),
   _=>Err(Error::Invalid("invalid JSON value")),
  }
 }
 // Consume the entire current value in a single bounded traversal. Only
 // matching descendants recurse; every byte in each document is visited O(1)
 // times, not once for every path step. Existing validated syntax remains
 // authoritative, and source spans borrow the original string.
 fn path_value(&mut self,source:&str,steps:&[PathStep],depth:usize)->Result<Option<(usize,usize)>>{
  if depth>MAX_DEPTH{return Err(Error::Invalid("JSON nesting exceeds 128"));}
  self.ws();let start=self.pos;
  if steps.is_empty(){self.value(depth)?;return Ok(Some((start,self.pos)));}
  match (&steps[0],self.peek()){
   (PathStep::Key(key),Some(b'{'))=>{
    self.expect(b'{')?;self.ws();let mut result=None;
    if self.take(b'}'){return Ok(None);}
    loop{
     let begin=self.pos;self.string()?;let name=decode_quoted(&source[begin..self.pos])?;
     self.ws();self.expect(b':')?;
     if name.as_ref()==key{result=self.path_value(source,&steps[1..],depth+1)?;}else{self.value(depth+1)?;}
     self.ws();if self.take(b'}'){return Ok(result);}self.expect(b',')?;self.ws();
    }
   }
   (PathStep::Index(index),Some(b'['))=>{
    self.expect(b'[')?;self.ws();let mut result=None;let mut i=0usize;
    if self.take(b']'){return Ok(None);}
    loop{
     if i==*index{result=self.path_value(source,&steps[1..],depth+1)?;}else{self.value(depth+1)?;}
     self.ws();if self.take(b']'){return Ok(result);}self.expect(b',')?;i+=1;
    }
   }
   _=>{self.value(depth)?;Ok(None)}
  }
 }
 fn object(&mut self,depth:usize)->Result<()>{
  if depth>=MAX_DEPTH{return Err(Error::Invalid("JSON nesting exceeds 128"));}
  self.expect(b'{')?;self.ws();if self.take(b'}'){return Ok(());}
  loop{
   self.string()?;self.ws();self.expect(b':')?;self.value(depth+1)?;self.ws();
   if self.take(b'}'){return Ok(());}self.expect(b',')?;self.ws();
  }
 }
 fn array(&mut self,depth:usize)->Result<()>{
  if depth>=MAX_DEPTH{return Err(Error::Invalid("JSON nesting exceeds 128"));}
  self.expect(b'[')?;self.ws();if self.take(b']'){return Ok(());}
  loop{self.value(depth+1)?;self.ws();if self.take(b']'){return Ok(());}self.expect(b',')?;}
 }
 fn hex4(&mut self)->Result<u16>{
  let mut n=0u16;
  for _ in 0..4{
   let c=match self.peek(){Some(b'0'..=b'9')=>self.b[self.pos]-b'0',Some(b'a'..=b'f')=>self.b[self.pos]-b'a'+10,Some(b'A'..=b'F')=>self.b[self.pos]-b'A'+10,_=>return Err(Error::Invalid("invalid JSON Unicode escape"))};
   self.pos+=1;n=(n<<4)|u16::from(c);
  }Ok(n)
 }
 fn string(&mut self)->Result<()>{
  self.expect(b'"')?;
  loop{match self.peek(){
   Some(b'"')=>{self.pos+=1;return Ok(());}
   Some(b'\\')=>{
    self.pos+=1;
    match self.peek(){
     Some(b'"'|b'\\'|b'/'|b'b'|b'f'|b'n'|b'r'|b't')=>self.pos+=1,
     Some(b'u')=>{
      self.pos+=1;let n=self.hex4()?;
      if (0xd800..=0xdbff).contains(&n){
       self.expect(b'\\')?;self.expect(b'u')?;if !(0xdc00..=0xdfff).contains(&self.hex4()?){return Err(Error::Invalid("unpaired JSON surrogate"));}
      }else if (0xdc00..=0xdfff).contains(&n){return Err(Error::Invalid("unpaired JSON surrogate"));}
     }
     _=>return Err(Error::Invalid("invalid JSON escape")),
    }
   }
   Some(c) if c>=0x20=>self.pos+=1, // source is already valid UTF-8
   _=>return Err(Error::Invalid("unterminated JSON string or unescaped control")),
  }}
 }
 fn digits(&mut self)->Result<()>{let start=self.pos;while matches!(self.peek(),Some(b'0'..=b'9')){self.pos+=1;}if self.pos==start{Err(Error::Invalid("missing JSON number digits"))}else{Ok(())}}
 fn number(&mut self)->Result<()>{
  self.take(b'-');
  if self.take(b'0'){if matches!(self.peek(),Some(b'0'..=b'9')){return Err(Error::Invalid("JSON leading zero"));}}
  else{self.digits()?;}
  if self.take(b'.'){self.digits()?;}
  if self.take(b'e')||self.take(b'E'){if !self.take(b'+'){self.take(b'-');}self.digits()?;}
  Ok(())
 }
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn strict_json_and_lossless_source(){
  for s in [r#"{"a":1,"a":2,"မြန်မာ":"စာ","u":"\uD83D\uDE00","n":123456789012345678901234567890.000000e+99999}"#,r#" [true,false,null,0,-0,0.01,1E-10,{},[]] "#,r#""\u0000\b\f\n\r\t\/\\\"""#,"42","null"]{
   assert_eq!(Json::parse(s).unwrap().as_str(),s);
  }
  for s in ["", "01", "-01", ".5", "1.", "1e", "1e+", "1e+-2", "--1", "[1,]", "{\"a\":1,}", "{a:1}", "[true false]", "trueX", "null false", "NaN", "Infinity","\u{feff}{}", "\"a\n\"","\"\\uD800\"","\"\\uDC00\"","\"\\uD800\\u1234\"","\"\\uZZZZ\"","\"\\x41\"","\"\\uD800\\n\""]{assert!(Json::parse(s).is_err(),"{s:?}");}
  assert!(Json::parse(&format!("{}0{}","[".repeat(128),"]".repeat(128))).is_ok());
  assert!(Json::parse(&format!("{}0{}","[".repeat(129),"]".repeat(129))).is_err());
  assert!(Json::parse(&format!("\"{}\"", "x".repeat(MAX_JSON_BYTES-2))).is_ok());
  assert!(Json::parse(&format!("\"{}\"", "x".repeat(MAX_JSON_BYTES-1))).is_err());
 }
 #[test]fn seeded_malformed_input_never_panics(){
  let alphabet=b"{}[],:\\\"0123456789.-+eEtruefalsnux AFD\t\r\n";
  let mut state=0x1f2e3d4c5b6a7988u64;
  for n in 0..20_000usize{
   let mut text=String::new();
   for _ in 0..(n%128){
    state=state.wrapping_mul(6364136223846793005).wrapping_add(1);
    text.push(alphabet[(state.rotate_right(19)as usize)%alphabet.len()]as char);
   }
   if let Ok(v)=Json::parse(&text){assert_eq!(v.as_str(),text);}
  }
 }

}
