//! Persisted bounded typed column defaults and scalar CHECK predicates.
use super::*;
pub(super) const CONSTRAINT_MAGIC:&[u8;8]=b"ATCAT010";
const MAX_DESCRIPTOR:usize=256*1024;
const MAX_SCALAR:usize=4096;
#[derive(Debug,Clone,Copy,PartialEq,Eq,PartialOrd,Ord)]
pub enum CheckOp{Eq,Lt,Le,Gt,Ge}
impl CheckOp{
    fn tag(self)->u8{match self{Self::Eq=>0,Self::Lt=>1,Self::Le=>2,Self::Gt=>3,Self::Ge=>4}}
    fn from_tag(t:u8)->Result<Self>{match t{0=>Ok(Self::Eq),1=>Ok(Self::Lt),2=>Ok(Self::Le),3=>Ok(Self::Gt),4=>Ok(Self::Ge),_=>Err(Error::Corrupt("unknown CHECK operator"))}}
}
#[derive(Debug,Clone,Default,PartialEq)]
pub struct TableConstraints{
    defaults:Vec<(u16,Value)>,
    checks:Vec<(u16,CheckOp,Value)>,
}
// Construction and decoding reject nonfinite REAL values and canonicalize zero.
impl Eq for TableConstraints{}
fn scalar(schema:&Schema,col:u16,value:&Value)->Result<Vec<u8>>{
    let c=schema.columns.get(col as usize).ok_or(Error::Invalid("constraint column"))?.clone();
    let size=match value{Value::Text(s)=>s.len(),Value::Blob(b)=>b.len(),Value::Json(j)=>j.as_bytes().len(),_=>0};
    if size>MAX_SCALAR{return Err(Error::Invalid("constraint scalar exceeds 4096 bytes"));}
    let b=encode_row(&Schema{columns:vec![c]},std::slice::from_ref(value))?;
    if b.len()>MAX_SCALAR{return Err(Error::Invalid("constraint scalar exceeds 4096 bytes"));}
    Ok(b)
}
fn scalar_decode(schema:&Schema,col:u16,b:&mut &[u8])->Result<Value>{
    let c=schema.columns.get(col as usize).ok_or(Error::Corrupt("constraint column"))?.clone();
    let len=get_u16(b)? as usize;if len>MAX_SCALAR{return Err(Error::Corrupt("constraint scalar length"));}
    let raw=take(b,len)?;
    decode_row(&Schema{columns:vec![c]},0,raw)?.values.pop().ok_or(Error::Corrupt("constraint scalar absent"))
}
fn normalize(v:&mut Value){if let Value::Real(n)=v{if *n==0.0{*n=0.0;}}}
impl TableConstraints{
    /// Column offsets exclude the mandatory primary ID.
    pub fn new(schema:&Schema,mut defaults:Vec<(u16,Value)>,mut checks:Vec<(u16,CheckOp,Value)>)->Result<Self>{
        schema.validate()?;
        if defaults.len()>MAX_COLUMNS||checks.len()>MAX_COLUMNS{return Err(Error::Invalid("constraint count limit"));}
        for (col,v) in &mut defaults{normalize(v);scalar(schema,*col,v)?;}
        defaults.sort_by_key(|x|x.0);
        if defaults.windows(2).any(|x|x[0].0==x[1].0){return Err(Error::Invalid("duplicate DEFAULT column"));}
        let mut packed=Vec::with_capacity(checks.len());
        for (col,op,v) in &mut checks{
            normalize(v);
            if matches!(v,Value::Null){return Err(Error::Invalid("CHECK constant must be nonnull"));}
            let c=schema.columns.get(*col as usize).ok_or(Error::Invalid("CHECK column"))?;
            if *op!=CheckOp::Eq&&!matches!(c.data_type,Type::Integer|Type::Unsigned|Type::Real|Type::Decimal|Type::Date|Type::Time|Type::Timestamp){return Err(Error::Invalid("CHECK range requires numeric column"));}
            packed.push((*col,*op,scalar(schema,*col,v)?,v.clone()));
        }
        packed.sort_by(|a,b|(&a.0,&a.1,&a.2).cmp(&(&b.0,&b.1,&b.2)));
        if packed.windows(2).any(|x|x[0].0==x[1].0&&x[0].1==x[1].1&&x[0].2==x[1].2){return Err(Error::Invalid("duplicate CHECK constraint"));}
        let checks=packed.into_iter().map(|(c,o,_,v)|(c,o,v)).collect();
        let out=Self{defaults,checks};out.encode(schema)?;Ok(out)
    }
    pub fn is_empty(&self)->bool{self.defaults.is_empty()&&self.checks.is_empty()}
    pub fn default_value(&self,col:usize)->Option<&Value>{self.defaults.iter().find(|x|x.0 as usize==col).map(|x|&x.1)}
    pub fn defaults(&self)->&[(u16,Value)]{&self.defaults}
    pub fn checks(&self)->&[(u16,CheckOp,Value)]{&self.checks}
    pub(super) fn validate(&self,schema:&Schema)->Result<()>{Self::new(schema,self.defaults.clone(),self.checks.clone()).map(|_|())}
    pub(super) fn enforce(&self,values:&[Value])->Result<()>{
        for (col,op,expected) in &self.checks{
            let v=values.get(*col as usize).ok_or(Error::Invalid("CHECK column missing"))?;
            if matches!(v,Value::Null){continue;} // SQL CHECK UNKNOWN passes; NOT NULL separate.
            let passed=if *op==CheckOp::Eq{v==expected}else{
                let ord=match (v,expected){(Value::Integer(a),Value::Integer(b))=>Some(a.cmp(b)),(Value::Unsigned(a),Value::Unsigned(b))=>Some(a.cmp(b)),(Value::Real(a),Value::Real(b))=>a.partial_cmp(b),(Value::Decimal(a),Value::Decimal(b))=>Some(a.cmp(b)),(Value::Date(a),Value::Date(b))=>Some(a.cmp(b)),(Value::Time(a),Value::Time(b))=>Some(a.cmp(b)),(Value::Timestamp(a),Value::Timestamp(b))=>Some(a.cmp(b)),_=>None}.ok_or(Error::Invalid("CHECK numeric type mismatch"))?;
                match op{CheckOp::Lt=>ord.is_lt(),CheckOp::Le=>ord.is_le(),CheckOp::Gt=>ord.is_gt(),CheckOp::Ge=>ord.is_ge(),CheckOp::Eq=>unreachable!()}
            };
            if !passed{return Err(Error::Invalid("CHECK constraint violation"));}
        }
        Ok(())
    }
    pub(super) fn encode(&self,schema:&Schema)->Result<Vec<u8>>{
        let mut b=Vec::new();b.extend_from_slice(&(self.defaults.len()as u16).to_le_bytes());
        for (c,v) in &self.defaults{let raw=scalar(schema,*c,v)?;b.extend_from_slice(&c.to_le_bytes());b.extend_from_slice(&(raw.len()as u16).to_le_bytes());b.extend_from_slice(&raw);}
        b.extend_from_slice(&(self.checks.len()as u16).to_le_bytes());
        for (c,op,v) in &self.checks{let raw=scalar(schema,*c,v)?;b.extend_from_slice(&c.to_le_bytes());b.push(op.tag());b.extend_from_slice(&(raw.len()as u16).to_le_bytes());b.extend_from_slice(&raw);}
        if b.len()>MAX_DESCRIPTOR{return Err(Error::Invalid("constraint descriptor exceeds 256 KiB"));}
        Ok(b)
    }
    pub(super) fn decode(schema:&Schema,input:&[u8])->Result<Self>{
        if input.len()>MAX_DESCRIPTOR{return Err(Error::Corrupt("constraint descriptor length"));}
        let mut b=input;let n=get_u16(&mut b)? as usize;if n>MAX_COLUMNS{return Err(Error::Corrupt("default count"));}
        let mut defaults=Vec::with_capacity(n);for _ in 0..n{let c=get_u16(&mut b)?;defaults.push((c,scalar_decode(schema,c,&mut b)?));}
        let n=get_u16(&mut b)? as usize;if n>MAX_COLUMNS{return Err(Error::Corrupt("CHECK count"));}
        let mut checks=Vec::with_capacity(n);for _ in 0..n{let c=get_u16(&mut b)?;let op=CheckOp::from_tag(take(&mut b,1)?[0])?;checks.push((c,op,scalar_decode(schema,c,&mut b)?));}
        if !b.is_empty(){return Err(Error::Corrupt("constraint trailing bytes"));}
        let out=Self::new(schema,defaults,checks).map_err(|_|Error::Corrupt("invalid constraint descriptor"))?;
        if out.is_empty()||out.encode(schema)?!=input{return Err(Error::Corrupt("noncanonical constraint descriptor"));}
        Ok(out)
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn canonical_constraint_catalog_bounds_mutations_and_semantic_corruption(){
        let schema=Schema{columns:vec![Column{name:"n".into(),data_type:Type::Integer,nullable:false}]};
        let constraints=TableConstraints::new(&schema,vec![(0,Value::Integer(7))],vec![(0,CheckOp::Ge,Value::Integer(0))]).unwrap();
        let t=TableInfo{id:1,name:"t".into(),schema:schema.clone(),rows:1,indexes:vec![],constraints:constraints.clone(),foreign_keys:vec![],referenced_by:vec![],retired_names:vec![],auto_high_water:None,root:2};
        let b=cat_encode(&t).unwrap();assert!(b.starts_with(CONSTRAINT_MAGIC));assert_eq!(cat_decode(1,&b,3,3).unwrap(),t);
        for n in 0..b.len(){assert!(cat_decode(1,&b[..n],3,3).is_err());}
        let mut seed=0x9aede1952f4u64;let mut valid=0;
        for _ in 0..100_000{
            seed^=seed<<13;seed^=seed>>7;seed^=seed<<17;let mut mutated=b.clone();let i=seed as usize%mutated.len();mutated[i]^=((seed>>24)as u8)|1;
            if let Ok(out)=cat_decode(1,&mutated,3,3){valid+=1;assert_eq!(cat_decode(1,&cat_encode(&out).unwrap(),3,3).unwrap(),out);}
        }
        assert!(valid>0);
        let mut nested=CONSTRAINT_MAGIC.to_vec();nested.extend_from_slice(&(b.len()as u32).to_le_bytes());nested.extend_from_slice(&b);nested.extend_from_slice(&constraints.encode(&schema).unwrap());assert!(cat_decode(1,&nested,3,3).is_err());
        let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("t.atomdb"),4096).unwrap();
        let mut tx=db.transaction().unwrap();tx.create_table_with_constraints("t",schema.clone(),constraints).unwrap();tx.insert("t",Row{id:1,values:vec![Value::Integer(7)]}).unwrap();tx.commit().unwrap();
        // Test-only bypass writes a well-framed invalid row directly with valid page CRC.
        let mut table=db.table("t").unwrap();let mut tx=db.db.transaction().unwrap();let cat=tx.m;tx.m=table_meta(cat,&table);
        tx.update(1,&encode_row(&schema,&[Value::Integer(-1)]).unwrap()).unwrap();tx.flush_staged().unwrap();table.root=tx.m.root;tx.m=Meta{pages:tx.m.pages,..cat};tx.put(table.id,&cat_encode(&table).unwrap()).unwrap();tx.commit().unwrap();
        assert!(matches!(db.get("t",1),Err(Error::Corrupt(_))));assert!(matches!(db.check(),Err(Error::Corrupt(_))));
    }
}
