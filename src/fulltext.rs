//! Deterministic bounded Unicode tokenization for exact token membership.
//! Not a linguistic segmenter, stemmer, ranking model or substring matcher.
use crate::{Error,Result};
use std::collections::BTreeSet;
use blake2::{Blake2b512,Digest};
pub(crate) const MAX_TOKENS:usize=1024;
pub(crate) const MAX_TEXT:usize=1024*1024;
const MAX_TOKEN:usize=256;
fn delimiter(c:char)->bool{
    c.is_whitespace()||c.is_ascii_punctuation()||matches!(c,'၊'|'။'|'…'|'—'|'–'|'“'|'”'|'‘'|'’'|'«'|'»'|'（'|'）'|'，'|'。'|'！'|'？')
}
fn parse(s:&str,max_occurrences:usize)->Result<BTreeSet<String>>{
    if s.len()>MAX_TEXT{return Err(Error::Invalid("full-text source exceeds 1 MiB"));}
    let mut tokens=BTreeSet::new();let mut current=String::new();let mut count=0usize;
    let mut finish=|current:&mut String|->Result<()>{
        if current.is_empty(){return Ok(());}
        count=count.checked_add(1).ok_or(Error::Invalid("token count overflow"))?;
        if count>max_occurrences{return Err(Error::Invalid("MATCH requires exactly one token"));}
        tokens.insert(std::mem::take(current));
        if tokens.len()>MAX_TOKENS{return Err(Error::Invalid("full-text distinct token limit exceeded"));}
        Ok(())
    };
    for c in s.chars(){
        if delimiter(c){finish(&mut current)?;}
        else{
            for normalized in c.to_lowercase(){
                if current.len().checked_add(normalized.len_utf8()).is_none_or(|n|n>MAX_TOKEN){return Err(Error::Invalid("full-text token exceeds 256 UTF-8 bytes"));}
                current.push(normalized);
            }
        }
    }
    finish(&mut current)?;Ok(tokens)
}
pub(crate) fn tokens(s:&str)->Result<BTreeSet<String>>{parse(s,usize::MAX)}
pub(crate) fn query(s:&str)->Result<String>{
    // A query is one nonempty normalized token, not a phrase or boolean expression.
    if s.len()>1024{return Err(Error::Invalid("MATCH query exceeds 1024 bytes"));}
    let t=parse(s,1)?;
    t.into_iter().next().ok_or(Error::Invalid("MATCH requires nonempty token"))
}
pub(crate) fn hash(s:&str)->u64{
    let mut h=Blake2b512::new();h.update(b"ATOM FULLTEXT TOKEN V1");h.update(s.as_bytes());
    let out=h.finalize();let key=u64::from_le_bytes(out[..8].try_into().unwrap());
    #[cfg(test)]{key&255}
    #[cfg(not(test))]{key}
}
pub(crate) fn keys(s:&str)->Result<BTreeSet<u64>>{Ok(tokens(s)?.iter().map(|s|hash(s)).collect())}
pub(crate) fn contains(s:&str,expected:&str)->Result<bool>{Ok(tokens(s)?.contains(expected))}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn boundaries_normalization_combining_marks_and_limits(){
        let t=tokens("မြန်မာ စကားလုံး၊ မြန်မာ။ HELLO, hello! É e\u{301} 😀").unwrap();
        for x in ["မြန်မာ","စကားလုံး","hello","é","e\u{301}","😀"]{assert!(t.contains(x),"{x}");}
        assert_eq!(t.len(),6);assert!(contains("မြန်မာစာ","မြန်မာစာ").unwrap());assert!(!contains("မြန်မာစာ","မြန်မာ").unwrap());
        assert_eq!(query("HELLO!").unwrap(),"hello");assert!(query("hello hello").is_err());assert!(query("။").is_err());
        assert!(tokens(&"a".repeat(257)).is_err());
        assert!(tokens(&(0..1025).map(|i|format!("t{i} ")).collect::<String>()).is_err());
        assert!(tokens(&" ".repeat(MAX_TEXT+1)).is_err());
    }
}
