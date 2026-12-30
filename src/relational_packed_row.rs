//! Bounded lossless packed relational row codec. Existing ATROW002 remains readable.
use super::*;
pub(super) const MAGIC:&[u8;8]=b"ATROW003";
/// Versioned compressed row marker. Only authenticated compression-enabled
/// catalogs can be written with this codec.
pub(super) const COMPRESSED_MAGIC:&[u8;8]=b"ATROW004";
const COMPRESSED_HEADER:usize=12;
pub(super) const MIN_COMPRESS_BYTES:usize=256;
/// Row-local only: no dictionary, shared compression state, or cross-row history.
#[cfg(feature="experimental-relational-lz4")]
#[inline(never)]
pub(super) fn maybe_compress(packed:&[u8])->Option<Vec<u8>>{
    if packed.len()<MIN_COMPRESS_BYTES||packed.len()>MAX_VALUE{return None;}
    let payload=lz4_flex::block::compress(packed);
    // Require useful savings and avoid expanding incompressible values.
    if payload.len().checked_add(COMPRESSED_HEADER+32)? >= packed.len(){return None;}
    let mut out=Vec::with_capacity(COMPRESSED_HEADER+payload.len());
    out.extend_from_slice(COMPRESSED_MAGIC);
    out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload);
    Some(out)
}
pub(super) fn decode_compressed(schema:&Schema,id:u64,b:&[u8],selected:Option<usize>)->Result<Row>{
    if b.len()<COMPRESSED_HEADER||b.len()>MAX_VALUE||!b.starts_with(COMPRESSED_MAGIC){
        return Err(Error::Corrupt("compressed row format"));
    }
    let len=u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize;
    // Reject oversized logical rows before allocating even for hostile inputs.
    if !(MIN_COMPRESS_BYTES..=MAX_VALUE).contains(&len)||b.len().checked_add(32).is_none_or(|n|n>=len){
        return Err(Error::Corrupt("compressed row length"));
    }
    let mut plain=zeroize::Zeroizing::new(vec![0u8;len]);
    let wrote=lz4_flex::block::decompress_into(&b[COMPRESSED_HEADER..],&mut plain)
        .map_err(|_|Error::Corrupt("compressed row LZ4"))?;
    if wrote!=len{return Err(Error::Corrupt("compressed row decoded length"));}
    decode_selection(schema,id,&plain,selected)
}

fn var(out:&mut Vec<u8>,mut n:u64){while n>=128{out.push((n as u8&127)|128);n>>=7;}out.push(n as u8);}
fn read_var(b:&mut &[u8])->Result<u64>{
    // Most real-world IDs, counters and lengths fit one byte.
    if let Some((&first,rest))=b.split_first(){if first<128{*b=rest;return Ok(u64::from(first));}}
    let mut n=0u64;
    for i in 0..10{
        let x=take(b,1)?[0];
        if i==9&&x>1{return Err(Error::Corrupt("packed row varint overflow"));}
        n|=u64::from(x&127)<<(i*7);
        if x&128==0{
            if i!=0&&x==0{return Err(Error::Corrupt("noncanonical packed row varint"));}
            return Ok(n);
        }
    }
    Err(Error::Corrupt("unterminated packed row varint"))
}
fn signed(out:&mut Vec<u8>,n:i64){var(out,((n as u64)<<1)^((n>>63)as u64));}
fn read_signed(b:&mut &[u8])->Result<i64>{let n=read_var(b)?;Ok(((n>>1)as i64)^(-((n&1)as i64)))}
fn var_size(n:u64)->usize{((64-n.leading_zeros()).max(1) as usize).div_ceil(7)}
fn signed_size(n:i64)->usize{var_size(((n as u64)<<1)^((n>>63)as u64))}
fn real(out:&mut Vec<u8>,x:f64){
    let bits=x.to_bits();
    if bits==0{out.push(0);return;}
    if bits==(1u64<<63){out.push(1);return;}
    let mut best=None;
    if x>=i64::MIN as f64&&x < -(i64::MIN as f64){
        let n=x as i64;
        if (n as f64).to_bits()==bits{best=Some((2,n,signed_size(n)));}
        let cents=(x*100.).round();
        if cents>=i64::MIN as f64&&cents < -(i64::MIN as f64){
            let n=cents as i64;let size=signed_size(n);
            if ((n as f64)/100.).to_bits()==bits&&best.is_none_or(|(_,_,old)|size<old){best=Some((3,n,size));}
        }
    }
    if let Some((tag,n,size))=best.filter(|(_,_,size)|*size<8){let _=size;out.push(tag);signed(out,n);}
    else{out.push(4);out.extend_from_slice(&bits.to_le_bytes());}
}
fn read_real(b:&mut &[u8])->Result<f64>{
    let x=match take(b,1)?[0]{
        0=>0.,1=>-0.,2=>read_signed(b)? as f64,3=>read_signed(b)? as f64/100.,
        4=>f64::from_bits(u64::from_le_bytes(take(b,8)?.try_into().unwrap())),
        _=>return Err(Error::Corrupt("packed row real tag")),
    };
    if !x.is_finite(){return Err(Error::Corrupt("packed row nonfinite real"));}
    Ok(x)
}
fn bytes(out:&mut Vec<u8>,b:&[u8]){var(out,b.len()as u64);out.extend_from_slice(b);}
fn read_bytes<'a>(b:&mut &'a [u8],limit:usize)->Result<&'a[u8]>{
    let n=usize::try_from(read_var(b)?).map_err(|_|Error::Corrupt("packed row length"))?;
    if n>limit{return Err(Error::Corrupt("packed row field limit"));}
    take(b,n)
}
/// Called after the legacy encoder has validated every value and its bounds.
pub(super) fn encode(values:&[Value])->Vec<u8>{encode_with_capacity(values,0)}
pub(super) fn encode_with_capacity(values:&[Value],capacity:usize)->Vec<u8>{
    let maplen=values.len().div_ceil(8);let mut b=Vec::with_capacity(capacity.max(8+maplen+values.len()*3));
    b.extend_from_slice(MAGIC);b.resize(8+maplen,0);
    for (i,v) in values.iter().enumerate(){
        match v{
            Value::Null=>b[8+i/8]|=1<<(i%8),
            Value::Integer(n)=>signed(&mut b,*n),Value::Unsigned(n)=>var(&mut b,*n),
            Value::Real(x)=>real(&mut b,*x),Value::Boolean(x)=>b.push(u8::from(*x)),
            Value::Text(s)=>bytes(&mut b,s.as_bytes()),Value::Blob(s)=>bytes(&mut b,s),
            Value::Uuid(x)=>b.extend_from_slice(x),Value::Decimal(x)=>b.extend_from_slice(x.as_bytes()),
            Value::Date(x)=>signed(&mut b,i64::from(x.days())),
            Value::Time(x)=>var(&mut b,x.micros()),Value::Timestamp(x)=>signed(&mut b,x.micros()),
            Value::Json(x)=>bytes(&mut b,x.as_bytes()),
        }
    }b
}
pub(super) fn decode(schema:&Schema,id:u64,b:&[u8])->Result<Row>{decode_selection(schema,id,b,None)}
pub(super) fn decode_selection(schema:&Schema,id:u64,b:&[u8],selected:Option<usize>)->Result<Row>{
    let mut values=Vec::with_capacity(if selected.is_some(){1}else{schema.columns.len()});
    decode_fields(schema,b,selected,|v|values.push(v))?;Ok(Row{id,values})
}
pub(super) fn decode_column(schema:&Schema,b:&[u8],column:usize)->Result<Value>{
    let mut value=None;decode_fields(schema,b,Some(column),|v|value=Some(v))?;
    value.ok_or(Error::Corrupt("missing projected packed value"))
}
fn skip_real(b:&mut &[u8])->Result<()>{
    match take(b,1)?[0]{
        0|1=>Ok(()),2|3=>{read_signed(b)?;Ok(())},
        4=>{if !f64::from_bits(u64::from_le_bytes(take(b,8)?.try_into().unwrap())).is_finite(){return Err(Error::Corrupt("packed row nonfinite real"));}Ok(())},
        _=>Err(Error::Corrupt("packed row real tag"))
    }
}
fn skip_field(ty:Type,b:&mut &[u8])->Result<()>{
    match ty{
        Type::Integer|Type::Unsigned=>{read_var(b)?;},
        Type::Real=>skip_real(b)?,
        Type::Boolean=>if take(b,1)?[0]>1{return Err(Error::Corrupt("packed row Boolean"));},
        Type::Text=>{std::str::from_utf8(read_bytes(b,MAX_VALUE)?).map_err(|_|Error::Corrupt("packed row UTF8"))?;},
        Type::Blob=>{read_bytes(b,MAX_VALUE)?;},
        Type::Uuid=>{take(b,16)?;},
        Type::Decimal=>{Decimal::from_bytes(take(b,17)?.try_into().unwrap()).map_err(|_|Error::Corrupt("packed row decimal"))?;},
        Type::Date=>{Date::new(i32::try_from(read_signed(b)?).map_err(|_|Error::Corrupt("packed row date"))?).map_err(|_|Error::Corrupt("packed row date"))?;},
        Type::Time=>{Time::new(read_var(b)?).map_err(|_|Error::Corrupt("packed row time"))?;},
        Type::Timestamp=>{Timestamp::new(read_signed(b)?).map_err(|_|Error::Corrupt("packed row timestamp"))?;},
        Type::Json=>{Json::parse(std::str::from_utf8(read_bytes(b,MAX_JSON_BYTES)?).map_err(|_|Error::Corrupt("packed row JSON UTF8"))?).map_err(|_|Error::Corrupt("packed row JSON"))?;},
    }Ok(())
}
fn decode_fields(schema:&Schema,mut b:&[u8],selected:Option<usize>,mut emit:impl FnMut(Value))->Result<()>{
    if selected.is_some_and(|i|i>=schema.columns.len()){return Err(Error::Invalid("projection column index"));}
    if b.len()>MAX_VALUE||take(&mut b,8)?!=MAGIC{return Err(Error::Corrupt("packed row format/length"));}
    let count=schema.columns.len();let map=take(&mut b,count.div_ceil(8))?;
    if count%8!=0&&map.last().is_some_and(|x|*x&(!0u8<<(count%8))!=0){return Err(Error::Corrupt("packed row null padding"));}
    for (i,c) in schema.columns.iter().enumerate(){
        let wanted=selected.is_none_or(|x|x==i);
        if map[i/8]&(1<<(i%8))!=0{
            if !c.nullable{return Err(Error::Corrupt("packed row NOT NULL"));}
            if wanted{emit(Value::Null);}continue;
        }
        if !wanted{skip_field(c.data_type,&mut b)?;continue;}
        let value=match c.data_type{
            Type::Integer=>Value::Integer(read_signed(&mut b)?),Type::Unsigned=>Value::Unsigned(read_var(&mut b)?),
            Type::Real=>Value::Real(read_real(&mut b)?),
            Type::Boolean=>match take(&mut b,1)?[0]{0=>Value::Boolean(false),1=>Value::Boolean(true),_=>return Err(Error::Corrupt("packed row Boolean"))},
            Type::Text=>Value::Text(std::str::from_utf8(read_bytes(&mut b,MAX_VALUE)?).map_err(|_|Error::Corrupt("packed row UTF8"))?.to_owned()),
            Type::Blob=>Value::Blob(read_bytes(&mut b,MAX_VALUE)?.to_vec()),
            Type::Uuid=>Value::Uuid(take(&mut b,16)?.try_into().unwrap()),
            Type::Decimal=>Value::Decimal(Decimal::from_bytes(take(&mut b,17)?.try_into().unwrap()).map_err(|_|Error::Corrupt("packed row decimal"))?),
            Type::Date=>Value::Date(Date::new(i32::try_from(read_signed(&mut b)?).map_err(|_|Error::Corrupt("packed row date"))?).map_err(|_|Error::Corrupt("packed row date"))?),
            Type::Time=>Value::Time(Time::new(read_var(&mut b)?).map_err(|_|Error::Corrupt("packed row time"))?),
            Type::Timestamp=>Value::Timestamp(Timestamp::new(read_signed(&mut b)?).map_err(|_|Error::Corrupt("packed row timestamp"))?),
            Type::Json=>Value::Json(Json::parse(std::str::from_utf8(read_bytes(&mut b,MAX_JSON_BYTES)?).map_err(|_|Error::Corrupt("packed row JSON UTF8"))?).map_err(|_|Error::Corrupt("packed row JSON"))?),
        };emit(value);
    }
    if !b.is_empty(){return Err(Error::Corrupt("packed row trailing bytes"));}
    Ok(())
}


#[cfg(test)]
mod tests{
    use super::*;
    #[cfg(feature="experimental-relational-lz4")]
    #[test]
    fn experimental_compression_roundtrip_hostile_bounds_and_projection(){
        let s=Schema{columns:vec![Column{name:"n".into(),data_type:Type::Unsigned,nullable:false},Column{name:"v".into(),data_type:Type::Text,nullable:false}]};
        let values=vec![Value::Unsigned(98),Value::Text("မြန်မာစာ Myanmar  ".repeat(500))];
        let p=encode(&values);
        let c=maybe_compress(&p).unwrap();
        assert!(c.len()<p.len()/2);
        assert_eq!(decode_compressed(&s,1,&c,None).unwrap().values,values);
        assert_eq!(decode_compressed(&s,1,&c,Some(0)).unwrap().values,vec![Value::Unsigned(98)]);
        for n in 0..c.len(){assert!(decode_compressed(&s,1,&c[..n],None).is_err());}
        let mut extra=c.clone();extra.push(0xff);assert!(decode_compressed(&s,1,&extra,None).is_err());
        for n in [0u32,255,u32::MAX,(p.len()-1) as u32,(p.len()+1) as u32] {
            let mut bad=c.clone();bad[8..12].copy_from_slice(&n.to_le_bytes());
            assert!(decode_compressed(&s,1,&bad,None).is_err());
        }
        // Even a projection validates the unselected field's UTF-8.
        let mut bad=p.clone();*bad.last_mut().unwrap()=0xff;
        let bad=maybe_compress(&bad).unwrap();
        assert!(decode_compressed(&s,1,&bad,Some(0)).is_err());
        assert!(maybe_compress(&encode(&[Value::Unsigned(1)])).is_none());
    }
    #[test]
    fn all_scalar_extremes_bitmap_and_exact_real_bits(){
        let schema=Schema{columns:vec![
            Column{name:"i".into(),data_type:Type::Integer,nullable:false},
            Column{name:"u".into(),data_type:Type::Unsigned,nullable:false},
            Column{name:"r".into(),data_type:Type::Real,nullable:false},
            Column{name:"txt".into(),data_type:Type::Text,nullable:true},
            Column{name:"blob".into(),data_type:Type::Blob,nullable:false},
            Column{name:"t".into(),data_type:Type::Timestamp,nullable:false},
            Column{name:"d".into(),data_type:Type::Date,nullable:false},
            Column{name:"tm".into(),data_type:Type::Time,nullable:false},
            Column{name:"b".into(),data_type:Type::Boolean,nullable:false},
        ]};
        let floats=[-0.,0.,1.25,0.1,-0.01,f64::MIN_POSITIVE,f64::MAX,f64::from_bits(1),2f64.powi(63),-2f64.powi(63),123.456789];
        for f in floats{
            let values=vec![Value::Integer(i64::MIN),Value::Unsigned(u64::MAX),Value::Real(f),Value::Null,Value::Blob(vec![1,2,3]),Value::Timestamp(Timestamp::new(-1).unwrap()),Value::Date(Date::new(-1).unwrap()),Value::Time(Time::new(123).unwrap()),Value::Boolean(true)];
            let p=encode(&values);
            assert_eq!(validated_row_size(&schema,&values).unwrap(),encode_row(&schema,&values).unwrap().len());
            let got=decode(&schema,u64::MAX,&p).unwrap();
            assert_eq!(encode_row(&schema,&values).unwrap(),encode_row(&schema,&got.values).unwrap());
            assert_eq!(decode_selection(&schema,1,&p,Some(1)).unwrap().values,vec![Value::Unsigned(u64::MAX)]);
            for n in 0..p.len(){assert!(decode(&schema,1,&p[..n]).is_err());}
            let mut trailing=p.clone();trailing.push(0);assert!(decode(&schema,1,&trailing).is_err());
            let mut padding=p.clone();padding[9]|=0x80;assert!(decode(&schema,1,&padding).is_err());
        }
    }
    #[test]
    fn projection_checks_malformed_unselected_fields(){
        let s=Schema{columns:vec![Column{name:"n".into(),data_type:Type::Unsigned,nullable:false},Column{name:"v".into(),data_type:Type::Real,nullable:false}]};
        let mut p=MAGIC.to_vec();p.push(0);p.push(9);p.push(4);p.extend_from_slice(&f64::INFINITY.to_bits().to_le_bytes());
        assert!(decode_column(&s,&p,0).is_err());
        let mut p=MAGIC.to_vec();p.push(0);p.extend_from_slice(&[0x80,0]);p.push(0);
        assert!(decode_column(&s,&p,1).is_err());
    }
    #[test]
    fn noncanonical_and_overflow_varint_rejected(){
        let s=Schema{columns:vec![Column{name:"n".into(),data_type:Type::Unsigned,nullable:false}]};
        for payload in [vec![0x80,0],vec![0xff;10],vec![0x80;11]]{
            let mut p=MAGIC.to_vec();p.push(0);p.extend(payload);assert!(decode(&s,1,&p).is_err());
        }
    }
}
