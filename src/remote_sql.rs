//! Strict length-delimited typed remote SQL frames (inside verified TLS).
use crate::{Error,Result,relational::Value,sql::Event};

pub const SQL_COMMAND:u8=16;
pub const SQL_BATCH_COMMAND:u8=17;
pub const SNAPSHOT_BEGIN:u8=18;
pub const SNAPSHOT_QUERY:u8=19;
pub const SNAPSHOT_COMMIT:u8=20;
pub const SNAPSHOT_ROLLBACK:u8=21;
pub const SNAPSHOT_CONFLICT:u8=13;
pub const EVENT_REPLY:u8=8;
pub const LIMIT_REPLY:u8=9;
pub const CLIENT_CANCELLED:u8=10;
const MAX_PARAMS:usize=1024;
const MAX_COLUMNS:usize=257;
const MAX_SQL:usize=1024*1024;
const MAX_FRAME:usize=16*1024*1024;
#[derive(Debug)]
pub struct Query{
    pub sql:String,pub params:Vec<Value>,pub rows:u32,pub bytes:u32,pub batch:bool,pub command:u8,
}
#[derive(Debug,Clone,PartialEq)]
pub struct RemoteEvent{
    pub kind:u8,pub values:Vec<Value>,pub affected:u64,
}
pub const COLUMNS:u8=1;
pub const ROW:u8=2;
pub const AFFECTED:u8=3;
fn append(out:&mut Vec<u8>,bytes:&[u8],max:usize)->Result<()>{
    if out.len().checked_add(bytes.len()).is_none_or(|n|n>max){return Err(Error::Invalid("remote SQL frame byte limit"));}
    out.extend_from_slice(bytes);Ok(())
}
fn value_encode(out:&mut Vec<u8>,v:&Value,max:usize)->Result<()>{
    match v{
        Value::Null=>append(out,&[0],max),
        Value::Integer(n)=>{append(out,&[1],max)?;append(out,&n.to_le_bytes(),max)},
        Value::Unsigned(n)=>{append(out,&[2],max)?;append(out,&n.to_le_bytes(),max)},
        Value::Real(n) if n.is_finite()=>{append(out,&[3],max)?;append(out,&n.to_le_bytes(),max)},
        Value::Real(_)=>Err(Error::Invalid("nonfinite remote SQL value")),
        Value::Boolean(n)=>append(out,&[4,u8::from(*n)],max),
        Value::Text(s)=>{append(out,&[5],max)?;field(out,s.as_bytes(),max)},
        Value::Blob(b)=>{append(out,&[6],max)?;field(out,b,max)},
        Value::Uuid(b)=>{append(out,&[7],max)?;append(out,b,max)},
        Value::Decimal(b)=>{append(out,&[8],max)?;append(out,b.as_bytes(),max)},
        Value::Date(b)=>{append(out,&[9],max)?;append(out,b.as_bytes(),max)},
        Value::Time(b)=>{append(out,&[10],max)?;append(out,b.as_bytes(),max)},
        Value::Timestamp(b)=>{append(out,&[11],max)?;append(out,b.as_bytes(),max)},
        Value::Json(j)=>{append(out,&[12],max)?;field(out,j.as_bytes(),max)},
    }
}
fn field(out:&mut Vec<u8>,b:&[u8],max:usize)->Result<()>{
    let n=u32::try_from(b.len()).map_err(|_|Error::Invalid("remote field length"))?;
    append(out,&n.to_le_bytes(),max)?;append(out,b,max)
}
fn take<'a>(b:&mut &'a[u8],n:usize)->Result<&'a[u8]>{
    if n>b.len(){return Err(Error::Invalid("truncated remote SQL frame"));}
    let (a,rest)=b.split_at(n);*b=rest;Ok(a)
}
fn u16v(b:&mut &[u8])->Result<u16>{Ok(u16::from_le_bytes(take(b,2)?.try_into().unwrap()))}
fn u32v(b:&mut &[u8])->Result<u32>{Ok(u32::from_le_bytes(take(b,4)?.try_into().unwrap()))}
fn u64v(b:&mut &[u8])->Result<u64>{Ok(u64::from_le_bytes(take(b,8)?.try_into().unwrap()))}
fn value_decode(b:&mut &[u8],max:usize)->Result<Value>{
    match take(b,1)?[0]{
        0=>Ok(Value::Null),
        1=>Ok(Value::Integer(i64::from_le_bytes(take(b,8)?.try_into().unwrap()))),
        2=>Ok(Value::Unsigned(u64v(b)?)),
        3=>{let n=f64::from_le_bytes(take(b,8)?.try_into().unwrap());if n.is_finite(){Ok(Value::Real(n))}else{Err(Error::Invalid("nonfinite remote SQL value"))}},
        4=>match take(b,1)?[0]{0=>Ok(Value::Boolean(false)),1=>Ok(Value::Boolean(true)),_=>Err(Error::Invalid("remote SQL Boolean"))},
        kind@5..=6=>{
            let n=u32v(b)?as usize;
            if n>max{return Err(Error::Invalid("remote SQL value limit"));}
            let data=take(b,n)?;
            if kind==5{Ok(Value::Text(std::str::from_utf8(data).map_err(|_|Error::Invalid("remote SQL UTF8"))?.to_owned()))}else{Ok(Value::Blob(data.to_vec()))}
        },
        7=>Ok(Value::Uuid(take(b,16)?.try_into().unwrap())),
        8=>Ok(Value::Decimal(crate::relational::Decimal::from_bytes(take(b,17)?.try_into().unwrap())?)),
        9=>Ok(Value::Date(crate::relational::Date::from_bytes(take(b,4)?.try_into().unwrap())?)),
        10=>Ok(Value::Time(crate::relational::Time::from_bytes(take(b,8)?.try_into().unwrap())?)),
        11=>Ok(Value::Timestamp(crate::relational::Timestamp::from_bytes(take(b,8)?.try_into().unwrap())?)),
        12=>{let n=u32v(b)?as usize;if n>max||n>crate::relational::MAX_JSON_BYTES{return Err(Error::Invalid("remote JSON limit"));}let data=take(b,n)?;Ok(Value::Json(crate::relational::Json::parse(std::str::from_utf8(data).map_err(|_|Error::Invalid("remote JSON UTF8"))?)?))},
        _=>Err(Error::Invalid("remote SQL type tag")),
    }
}
pub fn encode_query(sql:&str,params:&[Value],rows:u32,bytes:u32)->Result<Vec<u8>>{
    if sql.is_empty()||sql.len()>MAX_SQL||params.len()>MAX_PARAMS||rows==0||bytes==0{return Err(Error::Invalid("remote query limits"));}
    let mut out=vec![SQL_COMMAND];
    out.extend_from_slice(&rows.to_le_bytes());out.extend_from_slice(&bytes.to_le_bytes());
    out.extend_from_slice(&(sql.len()as u32).to_le_bytes());out.extend_from_slice(&(params.len()as u16).to_le_bytes());
    append(&mut out,sql.as_bytes(),MAX_FRAME)?;
    for v in params{value_encode(&mut out,v,MAX_FRAME)?;}
    Ok(out)
}
pub fn encode_batch(sql:&str,params:&[Value],rows:u32,bytes:u32)->Result<Vec<u8>>{
    let mut frame=encode_query(sql,params,rows,bytes)?;
    frame[0]=SQL_BATCH_COMMAND;
    Ok(frame)
}
pub(crate) fn decode_query(mut b:&[u8],max_frame:usize)->Result<Query>{
    if b.len()>max_frame||b.len()>MAX_FRAME{return Err(Error::Invalid("remote SQL request shape"));}
    let command=take(&mut b,1)?[0];let batch=match command{SQL_COMMAND|SNAPSHOT_QUERY=>false,SQL_BATCH_COMMAND|SNAPSHOT_COMMIT=>true,_=>return Err(Error::Invalid("remote SQL request shape"))};
    let rows=u32v(&mut b)?;let bytes=u32v(&mut b)?;let sql_len=u32v(&mut b)?as usize;let count=u16v(&mut b)?as usize;
    if sql_len==0||sql_len>MAX_SQL||count>MAX_PARAMS||rows==0||bytes==0{return Err(Error::Invalid("remote SQL request bounds"));}
    let sql=std::str::from_utf8(take(&mut b,sql_len)?).map_err(|_|Error::Invalid("SQL input UTF8"))?.to_owned();
    let mut params=Vec::with_capacity(count);
    for _ in 0..count{params.push(value_decode(&mut b,max_frame)?);}
    if !b.is_empty(){return Err(Error::Invalid("remote SQL trailing bytes"));}
    Ok(Query{sql,params,rows,bytes,batch,command})
}
pub(crate) fn encode_event(event:&Event,max:usize)->Result<Option<Vec<u8>>>{
    let mut out=Vec::new();
    match event{
        Event::Transaction(_)=>return Ok(None), // final OK status resolves commit
        Event::Columns(names)=>{
            if names.len()>MAX_COLUMNS{return Err(Error::Invalid("remote SQL columns limit"));}
            append(&mut out,&[COLUMNS],max)?;append(&mut out,&0u64.to_le_bytes(),max)?;
            append(&mut out,&(names.len()as u16).to_le_bytes(),max)?;
            for name in names{append(&mut out,&[5],max)?;field(&mut out,name.as_bytes(),max)?;}
        },
        Event::Row(row)=>{
            if row.len()>MAX_COLUMNS{return Err(Error::Invalid("remote SQL row columns limit"));}
            append(&mut out,&[ROW],max)?;append(&mut out,&0u64.to_le_bytes(),max)?;
            append(&mut out,&(row.len()as u16).to_le_bytes(),max)?;
            for v in row{value_encode(&mut out,v,max)?;}
        },
        Event::Affected(n)=>{
            append(&mut out,&[AFFECTED],max)?;append(&mut out,&n.to_le_bytes(),max)?;append(&mut out,&0u16.to_le_bytes(),max)?;
        },
    }
    Ok(Some(out))
}
pub fn decode_event(mut b:&[u8])->Result<RemoteEvent>{
    if b.len()>MAX_FRAME{return Err(Error::Invalid("remote event byte bound"));}
    let kind=take(&mut b,1)?[0];let affected=u64v(&mut b)?;let n=u16v(&mut b)?as usize;
    if !matches!(kind,COLUMNS|ROW|AFFECTED)||n>MAX_COLUMNS||(kind==AFFECTED&&n!=0)||(kind!=AFFECTED&&affected!=0){return Err(Error::Invalid("remote event shape"));}
    let mut values=Vec::with_capacity(n);
    for _ in 0..n{values.push(value_decode(&mut b,MAX_FRAME)?);}
    if !b.is_empty()||kind==COLUMNS&&!values.iter().all(|v|matches!(v,Value::Text(_))){return Err(Error::Invalid("remote event content"));}
    Ok(RemoteEvent{kind,values,affected})
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::fuzz_regression::{Rng,mutate};
    #[test]
    fn bounded_typed_frame_mutation_and_exact_roundtrip(){
        let values=vec![Value::Null,Value::Integer(-8),Value::Unsigned(u64::MAX),Value::Real(3.25),Value::Boolean(true),Value::Text("မြန်မာ😀".into()),Value::Blob(vec![0,255,1]),Value::Uuid([0xff;16]),Value::Decimal(crate::relational::Decimal::parse("-12345678901234567890.12345").unwrap()),Value::Date(crate::relational::Date::new(-1).unwrap()),Value::Time(crate::relational::Time::new(86399999999).unwrap()),Value::Timestamp(crate::relational::Timestamp::new(-1).unwrap())];
        let q=encode_query("INSERT INTO t VALUES (?, ?, ?, ?, ?, ?, ?)",&values,5,4096).unwrap();
        let decoded=decode_query(&q,4096).unwrap();assert_eq!(decoded.params,values);
        let event=encode_event(&Event::Row(values.clone()),4096).unwrap().unwrap();assert_eq!(decode_event(&event).unwrap().values,values);
        let mut rng=Rng(0x8702c1e1d4aa9123);
        let mut valid_q=0;let mut valid_e=0;
        for _ in 0..100_000{
            let b=mutate(&mut rng,q.clone(),true);
            if let Ok(v)=decode_query(&b,4096){
                valid_q+=1;
                let mut encoded=encode_query(&v.sql,&v.params,v.rows,v.bytes).unwrap();encoded[0]=v.command;
                assert_eq!(encoded,b);
            }
            let b=mutate(&mut rng,event.clone(),true);
            if decode_event(&b).is_ok(){valid_e+=1;}
        }
        assert!(valid_q>0&&valid_q<100000&&valid_e>0&&valid_e<100000);
        println!("remote typed frame mutation query_cases=100000 valid={valid_q} event_cases=100000 valid={valid_e}");
    }
}
