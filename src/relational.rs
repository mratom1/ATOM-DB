//! Relational v2 container built on the independent immutable v1 page architecture.
//! Catalog and each table have separate B+ roots, all published by one COW superblock.
use crate::{Db, Error, MAX_VALUE, Meta, REL_VERSION, Result, Tx};
use std::{collections::{BTreeMap,BTreeSet}, path::Path};
const MAX_COLUMNS: usize = 256;
const MAX_NAME: usize = 128;
const MAX_TABLES: u64 = 65536;
const MAX_RETIRED_NAMES: usize = 64;
const MAX_CATALOG_RETIRED: usize = 65536;
const RENAME_MAGIC:&[u8;8]=b"ATCAT012";
const HISTORY_MAGIC:&[u8;8]=b"ATHIST01";
// Mandatory catalog capability. Old readers reject this at OPEN (key 0).
const PQ_COMPRESSED_HISTORY_MAGIC:&[u8;8]=b"ATHIST02";
#[derive(Default,Debug,Clone,PartialEq,Eq)]
struct CatalogHistory{retired_max_id:u64,names:Vec<String>,compression:bool}
impl CatalogHistory{
 fn encode(&self)->Result<Vec<u8>>{
  if ((!self.compression||!self.names.is_empty())&&(self.retired_max_id==0||self.names.is_empty()))||self.names.is_empty()!=(self.retired_max_id==0)||self.names.len()>MAX_CATALOG_RETIRED||self.names.windows(2).any(|x|x[0]>=x[1]){
   return Err(Error::Invalid("invalid catalog history"));
  }
  let mut out=if self.compression{PQ_COMPRESSED_HISTORY_MAGIC.to_vec()}else{HISTORY_MAGIC.to_vec()};out.extend_from_slice(&self.retired_max_id.to_le_bytes());out.extend_from_slice(&(self.names.len() as u32).to_le_bytes());
  for name in &self.names{
   if ident(name)?!=*name{return Err(Error::Invalid("invalid retired catalog name"));}
   out.extend_from_slice(&(name.len() as u16).to_le_bytes());out.extend_from_slice(name.as_bytes());
  }
  if out.len()>crate::MAX_VALUE{return Err(Error::Invalid("catalog history size"));}
  Ok(out)
 }
 fn decode(mut b:&[u8])->Result<Self>{
  let magic=take(&mut b,8)?;let compression=if magic==PQ_COMPRESSED_HISTORY_MAGIC{true}else if magic==HISTORY_MAGIC{false}else{return Err(Error::Invalid("unsupported relational catalog capability"));};
  let retired_max_id=get_u64(&mut b)?;let n=get_u32(&mut b)? as usize;
  if ((!compression||n!=0)&&(retired_max_id==0||n==0))||(n==0)!=(retired_max_id==0)||n>MAX_CATALOG_RETIRED{return Err(Error::Corrupt("catalog history count/floor"));}
  let mut names=Vec::with_capacity(n);
  for _ in 0..n{
   let len=get_u16(&mut b)? as usize;if len==0||len>MAX_NAME{return Err(Error::Corrupt("catalog history name length"));}
   let name=std::str::from_utf8(take(&mut b,len)?).map_err(|_|Error::Corrupt("catalog history UTF8"))?;
   if ident(name).ok().as_deref()!=Some(name)||names.last().is_some_and(|p:&String|p.as_str()>=name){return Err(Error::Corrupt("catalog history name/order"));}
   names.push(name.to_owned());
  }
  if !b.is_empty(){return Err(Error::Corrupt("catalog history trailing bytes"));}
  Ok(Self{retired_max_id,names,compression})
 }
}
fn read_history(db:&mut Db,m:Meta)->Result<Option<CatalogHistory>>{
 db.get_at(m,0)?.map(|b|CatalogHistory::decode(&b)).transpose()
}

const CAT_MAGIC: &[u8; 8] = b"ATCAT002";
const INDEX_CAT_MAGIC: &[u8; 8] = b"ATCAT003";
const POSTING_CAT_MAGIC: &[u8;8]=b"ATCAT004";
const TEXT_CAT_MAGIC:&[u8;8]=b"ATCAT005";
const COMPOSITE_CAT_MAGIC:&[u8;8]=b"ATCAT006";
const PARTIAL_CAT_MAGIC:&[u8;8]=b"ATCAT007";
const COVER_CAT_MAGIC:&[u8;8]=b"ATCAT008";
#[path="constraints.rs"]
mod constraints;
pub use constraints::{CheckOp,TableConstraints};
use constraints::CONSTRAINT_MAGIC;
#[path="foreign_keys.rs"] mod foreign_keys;
pub use foreign_keys::ForeignKey;
use foreign_keys::FK_MAGIC;
const FULLTEXT_CAT_MAGIC:&[u8;8]=b"ATCAT009";
const AUTO_ID_MAGIC:&[u8;8]=b"ATCAT013";
const MAX_INCLUDE:usize=8;
const MAX_COVER_BYTES:usize=64*1024;
const MAX_PREDICATE_BYTES:usize=4096;
const MAX_COMPOSITE:usize=8;
const INDEX_BATCH: usize = 1024;
const ROW_MAGIC: &[u8; 8] = b"ATROW002";
#[path="relational_packed_row.rs"] mod packed_row;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Integer,
    Unsigned,
    Real,
    Boolean,
    Text,
    Blob,
    Uuid,
    Decimal,
    Date,
    Time,
    Timestamp,
    Json,
}
impl Type {
    pub(crate) fn is_ordered_key(self)->bool{matches!(self,Self::Integer|Self::Unsigned|Self::Date|Self::Time|Self::Timestamp)}
    fn tag(self) -> u8 {
        match self {
            Self::Integer => 1,
            Self::Unsigned => 2,
            Self::Real => 3,
            Self::Boolean => 4,
            Self::Text => 5,
            Self::Blob => 6,
            Self::Uuid => 7,
            Self::Decimal => 8,
            Self::Date => 9,
            Self::Time => 10,
            Self::Timestamp => 11,
            Self::Json => 12,
        }
    }
    fn from_tag(t: u8) -> Result<Self> {
        match t {
            1 => Ok(Self::Integer),
            2 => Ok(Self::Unsigned),
            3 => Ok(Self::Real),
            4 => Ok(Self::Boolean),
            5 => Ok(Self::Text),
            6 => Ok(Self::Blob),
            7 => Ok(Self::Uuid),
            8 => Ok(Self::Decimal),
            9 => Ok(Self::Date),
            10 => Ok(Self::Time),
            11 => Ok(Self::Timestamp),
            12 => Ok(Self::Json),
            _ => Err(Error::Corrupt("unknown column type")),
        }
    }
}
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Unsigned(u64),
    Real(f64),
    Boolean(bool),
    Text(String),
    Blob(Vec<u8>),
    Uuid([u8;16]),
    Decimal(Decimal),
    Date(Date),
    Time(Time),
    Timestamp(Timestamp),
    Json(Json),
}
#[path="uuid_type.rs"] mod uuid_type;
pub use uuid_type::{parse_uuid,format_uuid};
#[path="decimal_type.rs"] mod decimal_type;
pub use decimal_type::Decimal;
pub(crate) use decimal_type::DecimalAccumulator;
#[path="temporal_type.rs"] mod temporal_type;
pub use temporal_type::{Date,Time,Timestamp};
#[path="json_type.rs"]
mod json_type;
pub use json_type::{Json,JsonPath,MAX_JSON_BYTES};
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    pub data_type: Type,
    pub nullable: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    pub columns: Vec<Column>,
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum IndexKeyKind{Numeric,TextHash,CompositeHash,FullTextHash}
#[derive(Debug,Clone,PartialEq)]
pub struct IndexPredicate{pub column:u16,value:Value}
// Value is private and validated to exclude NULL and nonfinite REAL at construction/decode.
impl Eq for IndexPredicate{}
impl IndexPredicate{pub fn value(&self)->&Value{&self.value}}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct IndexInfo {
    pub name:String,
    pub column:u16,
    /// Ordered indexed columns; one element for legacy single-column indexes.
    pub columns:Vec<u16>,
    pub predicate:Option<IndexPredicate>,
    pub included:Vec<u16>,
    pub entries:u64,
    pub unique:bool,
    pub distinct_values:u64,
    pub key_kind:IndexKeyKind,
    root:u64,
}
/// Backward compatible name for the original numeric index descriptor.
pub type UniqueIndex=IndexInfo;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableInfo {
    pub id: u64,
    pub name: String,
    pub schema: Schema,
    pub rows: u64,
    pub indexes: Vec<IndexInfo>,
    pub constraints:TableConstraints,
    pub foreign_keys:Vec<ForeignKey>,
    pub referenced_by:Vec<u64>,
    pub retired_names:Vec<String>,
    /// None = explicit IDs only; Some(n) = durable high-water mark.
    pub auto_high_water:Option<u64>,
    root: u64,
}
impl TableInfo{
    fn observe_insert_id(&mut self,id:u64){if let Some(high)=self.auto_high_water.as_mut(){*high=(*high).max(id);}}
    pub fn next_auto_id(&self)->Result<u64>{self.auto_high_water.ok_or(Error::Invalid("table does not use AUTOINCREMENT"))?.checked_add(1).ok_or(Error::Invalid("auto ID exhausted"))}

    /// None = omitted/default; Some(Value::Null) = explicit NULL.
    /// Dense Rust Row APIs continue requiring every value explicitly.
    pub fn materialize_values(&self,values:Vec<Option<Value>>)->Result<Vec<Value>>{
        if values.len()!=self.schema.columns.len(){return Err(Error::Invalid("INSERT value/column count mismatch"));}
        values.into_iter().enumerate().map(|(i,v)|match v{
            Some(v)=>Ok(v),
            None=>if let Some(default)=self.constraints.default_value(i){Ok(default.clone())}
                else if self.schema.columns[i].nullable{Ok(Value::Null)}
                else{Err(Error::Invalid("missing NOT NULL INSERT column without DEFAULT"))},
        }).collect()
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: u64,
    pub values: Vec<Value>,
}
fn ident(s: &str) -> Result<String> {
    if s.len() > MAX_NAME
        || s.is_empty()
        || !s.bytes().next().unwrap().is_ascii_alphabetic() && s.as_bytes()[0] != b'_'
        || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(Error::Invalid(
            "identifier must be ASCII letter/underscore then letters, digits or underscore",
        ));
    }
    Ok(s.to_ascii_lowercase())
}
impl Schema {
    pub fn validate(&self) -> Result<()> {
        if self.columns.is_empty() || self.columns.len() > MAX_COLUMNS {
            return Err(Error::Invalid("column count 1..256"));
        }
        let mut names = BTreeSet::new();
        for c in &self.columns {
            let name = ident(&c.name)?;
            if name == "id" || !names.insert(name) {
                return Err(Error::Invalid("duplicate or reserved column name"));
            }
        }
        Ok(())
    }
    pub fn column_index(&self, name: &str) -> Result<usize> {
        let n = ident(name)?;
        self.columns
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(&n))
            .ok_or(Error::Invalid("unknown column"))
    }
}
fn take<'a>(b: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    if n > b.len() {
        return Err(Error::Corrupt("truncated relational record"));
    }
    let (x, y) = b.split_at(n);
    *b = y;
    Ok(x)
}
fn get_u16(b: &mut &[u8]) -> Result<u16> {
    Ok(u16::from_le_bytes(take(b, 2)?.try_into().unwrap()))
}
fn get_u32(b: &mut &[u8]) -> Result<u32> {
    Ok(u32::from_le_bytes(take(b, 4)?.try_into().unwrap()))
}
fn get_u64(b: &mut &[u8]) -> Result<u64> {
    Ok(u64::from_le_bytes(take(b, 8)?.try_into().unwrap()))
}
fn put_name(b: &mut Vec<u8>, s: &str) -> Result<()> {
    let x = ident(s)?;
    b.extend_from_slice(&(x.len() as u16).to_le_bytes());
    b.extend_from_slice(x.as_bytes());
    Ok(())
}
fn get_name(b: &mut &[u8]) -> Result<String> {
    let n = get_u16(b)? as usize;
    if n > MAX_NAME {
        return Err(Error::Corrupt("name size"));
    }
    let s = std::str::from_utf8(take(b, n)?).map_err(|_| Error::Corrupt("identifier UTF8"))?;
    let x = ident(s).map_err(|_| Error::Corrupt("identifier invalid"))?;
    if x != s {
        return Err(Error::Corrupt("identifier not canonical"));
    }
    Ok(x)
}
fn make_predicate(columns:&[Column],column:u16,mut value:Value)->Result<IndexPredicate>{
    let ty=columns.get(column as usize).ok_or(Error::Invalid("partial predicate column"))?.data_type;
    if matches!(value,Value::Null)||!typed_component(&value,ty){return Err(Error::Invalid("partial predicate requires nonnull exact typed value"));}
    if let Value::Real(v)=&mut value{if !v.is_finite(){return Err(Error::Invalid("nonfinite partial predicate"));}if *v==0.{*v=0.;}}
    if match &value{Value::Text(s)=>s.len(),Value::Blob(b)=>b.len(),Value::Json(j)=>j.as_bytes().len(),_=>0}>MAX_PREDICATE_BYTES{return Err(Error::Invalid("partial predicate bytes"));}
    let p=IndexPredicate{column,value};predicate_bytes(columns,&p)?;Ok(p)
}
fn predicate_bytes(columns:&[Column],p:&IndexPredicate)->Result<Vec<u8>>{
    let col=columns.get(p.column as usize).ok_or(Error::Invalid("partial predicate column"))?.clone();
    let bytes=encode_row(&Schema{columns:vec![col]},std::slice::from_ref(&p.value))?;
    if bytes.len()>MAX_PREDICATE_BYTES{return Err(Error::Invalid("partial predicate bytes"));}
    Ok(bytes)
}
fn valid_retired(t:&TableInfo)->Result<()>{
 if t.retired_names.len()>MAX_RETIRED_NAMES||t.retired_names.windows(2).any(|x|x[0]>=x[1]){
  return Err(Error::Invalid("retired table names order/count"));
 }
 for name in &t.retired_names{
  if ident(name)?!=*name||*name==t.name{return Err(Error::Invalid("invalid retired table name"));}
 }
 Ok(())
}
fn cat_encode(t:&TableInfo)->Result<Vec<u8>>{
 let base=cat_encode_rename(t)?;
 let Some(high)=t.auto_high_water else{return Ok(base);};
 if t.rows>high.saturating_add(1){return Err(Error::Invalid("auto ID high-water below row count"));}
 let mut b=AUTO_ID_MAGIC.to_vec();
 b.extend_from_slice(&(u32::try_from(base.len()).map_err(|_|Error::Invalid("catalog length"))?).to_le_bytes());
 b.extend(base);b.extend_from_slice(&high.to_le_bytes());
 if b.len()>crate::MAX_VALUE{return Err(Error::Invalid("auto ID catalog limit"));}Ok(b)
}
fn cat_encode_rename(t:&TableInfo)->Result<Vec<u8>>{
 let base=cat_encode_fk(t)?;
 if t.retired_names.is_empty(){return Ok(base);}
 valid_retired(t)?;
 let mut b=RENAME_MAGIC.to_vec();
 b.extend_from_slice(&(u32::try_from(base.len()).map_err(|_|Error::Invalid("catalog length"))?).to_le_bytes());
 b.extend(base);
 b.extend_from_slice(&(t.retired_names.len() as u16).to_le_bytes());
 for name in &t.retired_names{b.extend_from_slice(&(name.len() as u16).to_le_bytes());b.extend_from_slice(name.as_bytes());}
 if b.len()>crate::MAX_VALUE{return Err(Error::Invalid("catalog limit"));}Ok(b)
}
fn cat_encode_fk(t:&TableInfo)->Result<Vec<u8>>{
 let base=cat_encode_constraints(t)?;
 if t.foreign_keys.is_empty()&&t.referenced_by.is_empty(){return Ok(base);}
 foreign_keys::validate(t)?;
 let mut b=FK_MAGIC.to_vec();b.extend_from_slice(&(u32::try_from(base.len()).map_err(|_|Error::Invalid("catalog length"))?).to_le_bytes());b.extend(base);
 b.extend_from_slice(&(t.foreign_keys.len() as u16).to_le_bytes());
 for f in &t.foreign_keys{b.extend_from_slice(&f.column.to_le_bytes());b.extend_from_slice(&f.parent_table.to_le_bytes());}
 b.extend_from_slice(&(t.referenced_by.len() as u32).to_le_bytes());
 for id in &t.referenced_by{b.extend_from_slice(&id.to_le_bytes());}
 if b.len()>crate::MAX_VALUE{return Err(Error::Invalid("catalog limit"));}Ok(b)
}
fn cat_encode_constraints(t:&TableInfo)->Result<Vec<u8>>{
    let base=cat_encode_base(t)?;
    if t.constraints.is_empty(){return Ok(base);}
    let constraints=t.constraints.encode(&t.schema)?;
    let len=u32::try_from(base.len()).map_err(|_|Error::Invalid("catalog length"))?;
    let mut b=Vec::new();b.extend_from_slice(CONSTRAINT_MAGIC);b.extend_from_slice(&len.to_le_bytes());b.extend_from_slice(&base);b.extend_from_slice(&constraints);
    if b.len()>crate::MAX_VALUE{return Err(Error::Invalid("constrained catalog exceeds value limit"));}
    Ok(b)
}
fn cat_encode_base(t: &TableInfo) -> Result<Vec<u8>> {
    t.schema.validate()?;
    let mut b = Vec::new();
    let fulltext=t.indexes.iter().any(|i|i.key_kind==IndexKeyKind::FullTextHash);
    let covering=fulltext||t.indexes.iter().any(|i|!i.included.is_empty());
    let partial=covering||t.indexes.iter().any(|i|i.predicate.is_some());
    let composite=partial||t.indexes.iter().any(|i|i.key_kind==IndexKeyKind::CompositeHash);
    let text=composite||t.indexes.iter().any(|i|i.key_kind==IndexKeyKind::TextHash);
    let posting=text||t.indexes.iter().any(|i|!i.unique);
    b.extend_from_slice(if t.indexes.is_empty(){CAT_MAGIC}else if fulltext{FULLTEXT_CAT_MAGIC}else if covering{COVER_CAT_MAGIC}else if partial{PARTIAL_CAT_MAGIC}else if composite{COMPOSITE_CAT_MAGIC}else if text{TEXT_CAT_MAGIC}else if posting{POSTING_CAT_MAGIC}else{INDEX_CAT_MAGIC});
    b.extend_from_slice(&t.root.to_le_bytes());
    b.extend_from_slice(&t.rows.to_le_bytes());
    put_name(&mut b, &t.name)?;
    b.extend_from_slice(&(t.schema.columns.len() as u16).to_le_bytes());
    for c in &t.schema.columns {
        put_name(&mut b, &c.name)?;
        b.push(c.data_type.tag());
        b.push(u8::from(c.nullable));
    }
    if !t.indexes.is_empty(){
        if t.indexes.len()>MAX_COLUMNS{return Err(Error::Invalid("index count"));}
        b.extend_from_slice(&(t.indexes.len() as u16).to_le_bytes());
        for i in &t.indexes {
            put_name(&mut b,&i.name)?;
            b.extend_from_slice(&i.column.to_le_bytes());
            b.extend_from_slice(&i.root.to_le_bytes());
            b.extend_from_slice(&i.entries.to_le_bytes());
            if posting{b.push(u8::from(i.unique));b.extend_from_slice(&i.distinct_values.to_le_bytes());}
            if text{b.push(match i.key_kind{IndexKeyKind::Numeric=>0,IndexKeyKind::TextHash=>1,IndexKeyKind::CompositeHash=>2,IndexKeyKind::FullTextHash=>3});}
            if composite{
                if i.columns.is_empty()||i.columns.len()>MAX_COMPOSITE{return Err(Error::Invalid("composite index descriptor count"));}
                b.push(i.columns.len()as u8);for c in &i.columns{b.extend_from_slice(&c.to_le_bytes());}
            }
            if partial{
                match &i.predicate{
                    None=>b.push(0),
                    Some(p)=>{
                        b.push(1);b.extend_from_slice(&p.column.to_le_bytes());
                        let encoded=predicate_bytes(&t.schema.columns,p)?;
                        b.extend_from_slice(&(encoded.len()as u16).to_le_bytes());b.extend_from_slice(&encoded);
                    }
                }
            }
            if covering{
                if i.included.len()>MAX_INCLUDE{return Err(Error::Invalid("covering included column count"));}
                b.push(i.included.len()as u8);for col in &i.included{b.extend_from_slice(&col.to_le_bytes());}
            }
        }
    }
    Ok(b)
}
fn cat_decode(id:u64,mut b:&[u8],catalog_root:u64,pages:u64)->Result<TableInfo>{
 if b.starts_with(AUTO_ID_MAGIC){
  take(&mut b,8)?;let len=get_u32(&mut b)?as usize;let base=take(&mut b,len)?;
  let mut t=cat_decode_rename(id,base,catalog_root,pages)?;
  let high=get_u64(&mut b)?;
  if !b.is_empty()||t.rows>high.saturating_add(1){return Err(Error::Corrupt("auto ID catalog bounds"));}
  t.auto_high_water=Some(high);Ok(t)
 }else{cat_decode_rename(id,b,catalog_root,pages)}
}
fn cat_decode_rename(id:u64,mut b:&[u8],catalog_root:u64,pages:u64)->Result<TableInfo>{
 if b.starts_with(RENAME_MAGIC){
  take(&mut b,8)?;let len=get_u32(&mut b)? as usize;let base=take(&mut b,len)?;
  let mut t=cat_decode_fk(id,base,catalog_root,pages)?;
  let n=get_u16(&mut b)? as usize;
  if n==0||n>MAX_RETIRED_NAMES{return Err(Error::Corrupt("retired name count"));}
  for _ in 0..n{
   let len=get_u16(&mut b)? as usize;if len==0||len>MAX_NAME{return Err(Error::Corrupt("retired name length"));}
   let name=std::str::from_utf8(take(&mut b,len)?).map_err(|_|Error::Corrupt("retired name UTF8"))?;
   t.retired_names.push(name.to_owned());
  }
  if !b.is_empty(){return Err(Error::Corrupt("retired name trailing bytes"));}
  valid_retired(&t).map_err(|_|Error::Corrupt("invalid retired table names"))?;Ok(t)
 }else{cat_decode_fk(id,b,catalog_root,pages)}
}
fn cat_decode_fk(id:u64,mut b:&[u8],catalog_root:u64,pages:u64)->Result<TableInfo>{
 if b.starts_with(FK_MAGIC){
  take(&mut b,8)?;let len=get_u32(&mut b)? as usize;let base=take(&mut b,len)?;
  let mut t=cat_decode_constraints(id,base,catalog_root,pages)?;
  let n=get_u16(&mut b)? as usize;if n>MAX_COLUMNS{return Err(Error::Corrupt("foreign key count"));}
  for _ in 0..n{t.foreign_keys.push(ForeignKey{column:get_u16(&mut b)?,parent_table:get_u64(&mut b)?});}
  let reverse=get_u32(&mut b)? as usize;if reverse as u64>MAX_TABLES{return Err(Error::Corrupt("foreign key reverse count"));}
  for _ in 0..reverse{t.referenced_by.push(get_u64(&mut b)?);}
  if !b.is_empty()||(n==0&&reverse==0){return Err(Error::Corrupt("foreign key trailing bytes or empty descriptor"));}
  foreign_keys::validate(&t).map_err(|_|Error::Corrupt("invalid foreign key descriptor"))?;Ok(t)
 }else{cat_decode_constraints(id,b,catalog_root,pages)}
}
fn cat_decode_constraints(id:u64,mut b:&[u8],catalog_root:u64,pages:u64)->Result<TableInfo>{
    if b.starts_with(CONSTRAINT_MAGIC){
        take(&mut b,8)?;let len=get_u32(&mut b)? as usize;let inner=take(&mut b,len)?;
        // Base decoder rejects nested ATCAT010; recursion and unbounded descriptors impossible.
        let mut table=cat_decode_base(id,inner,catalog_root,pages)?;
        table.constraints=TableConstraints::decode(&table.schema,b)?;
        Ok(table)
    }else{cat_decode_base(id,b,catalog_root,pages)}
}
fn cat_decode_base(id: u64, mut b: &[u8], catalog_root: u64, pages: u64) -> Result<TableInfo> {
    let magic=take(&mut b,8)?;
    if id==0 || (magic!=CAT_MAGIC && magic!=INDEX_CAT_MAGIC && magic!=POSTING_CAT_MAGIC && magic!=TEXT_CAT_MAGIC && magic!=COMPOSITE_CAT_MAGIC && magic!=PARTIAL_CAT_MAGIC && magic!=COVER_CAT_MAGIC && magic!=FULLTEXT_CAT_MAGIC){return Err(Error::Corrupt("catalog type"));}
    let indexed=magic!=CAT_MAGIC;
    let fulltext=magic==FULLTEXT_CAT_MAGIC;
    let covering=magic==COVER_CAT_MAGIC||fulltext;
    let partial=magic==PARTIAL_CAT_MAGIC||covering;
    let composite=magic==COMPOSITE_CAT_MAGIC||partial;
    let text=magic==TEXT_CAT_MAGIC||composite;
    let posting=magic==POSTING_CAT_MAGIC||text;
    let root = get_u64(&mut b)?;
    let rows = get_u64(&mut b)?;
    if root > pages || root >= catalog_root && root != 0 || root == 0 && rows != 0 {
        return Err(Error::Corrupt("table root outside snapshot"));
    }
    let name = get_name(&mut b)?;
    let n = get_u16(&mut b)? as usize;
    if n == 0 || n > MAX_COLUMNS {
        return Err(Error::Corrupt("column count"));
    }
    let mut columns = Vec::with_capacity(n);
    for _ in 0..n {
        let name = get_name(&mut b)?;
        let ty = Type::from_tag(take(&mut b, 1)?[0])?;
        let nullable = match take(&mut b, 1)?[0] {
            0 => false,
            1 => true,
            _ => return Err(Error::Corrupt("nullable flag")),
        };
        columns.push(Column {
            name,
            data_type: ty,
            nullable,
        });
    }
    let mut indexes=Vec::new();
    if indexed{
        let count=get_u16(&mut b)? as usize;
        if count==0||count>MAX_COLUMNS||!composite&&count>columns.len(){return Err(Error::Corrupt("index count"));}
        let mut names=BTreeSet::new();let mut positions=BTreeSet::new();let mut roots=BTreeSet::new();
        if root!=0{roots.insert(root);}
        for _ in 0..count{
            let name=get_name(&mut b)?;
            let column=get_u16(&mut b)?;
            let index_root=get_u64(&mut b)?;
            let entries=get_u64(&mut b)?;
            let (unique,distinct_values)=if posting{
                let flag=match take(&mut b,1)?[0]{0=>false,1=>true,_=>return Err(Error::Corrupt("invalid index kind"))};
                (flag,get_u64(&mut b)?)
            }else{(true,entries)};
            let key_kind=if text{match take(&mut b,1)?[0]{0=>IndexKeyKind::Numeric,1=>IndexKeyKind::TextHash,2 if composite=>IndexKeyKind::CompositeHash,3 if fulltext=>IndexKeyKind::FullTextHash,_=>return Err(Error::Corrupt("invalid index key kind"))}}else{IndexKeyKind::Numeric};
            let parts=if composite{
                let n=take(&mut b,1)?[0]as usize;
                if n==0||n>MAX_COMPOSITE{return Err(Error::Corrupt("composite index column count"));}
                (0..n).map(|_|get_u16(&mut b)).collect::<Result<Vec<_>>>()?
            }else{vec![column]};
            let valid_parts=parts.first()==Some(&column)&&parts.iter().all(|c|(*c as usize)<columns.len())&&parts.iter().copied().collect::<BTreeSet<_>>().len()==parts.len()&&
                match key_kind{
                    IndexKeyKind::Numeric=>parts.len()==1&&columns.get(column as usize).is_some_and(|c|c.data_type.is_ordered_key()),
                    IndexKeyKind::TextHash=>parts.len()==1&&columns.get(column as usize).is_some_and(|c|c.data_type==Type::Text),
                    IndexKeyKind::CompositeHash=>parts.len()>=2||(parts.len()==1&&columns.get(column as usize).is_some_and(|c|matches!(c.data_type,Type::Uuid|Type::Decimal|Type::Json))),
                    IndexKeyKind::FullTextHash=>parts.len()==1&&!unique&&columns.get(column as usize).is_some_and(|c|c.data_type==Type::Text),
                };
            let predicate=if partial{
                match take(&mut b,1)?[0]{
                    0=>None,
                    1=>{
                        let c=get_u16(&mut b)?;let len=get_u16(&mut b)?as usize;
                        if len==0||len>MAX_PREDICATE_BYTES{return Err(Error::Corrupt("partial predicate length"));}
                        let raw=take(&mut b,len)?;
                        let col=columns.get(c as usize).ok_or(Error::Corrupt("partial predicate column"))?.clone();
                        let mut row=decode_row(&Schema{columns:vec![col]},0,raw)?;
                        let val=row.values.pop().ok_or(Error::Corrupt("partial predicate value"))?;
                        let p=make_predicate(&columns,c,val).map_err(|_|Error::Corrupt("partial predicate invalid"))?;
                        if predicate_bytes(&columns,&p)?!=raw{return Err(Error::Corrupt("noncanonical partial predicate"));}
                        Some(p)
                    },
                    _=>return Err(Error::Corrupt("partial predicate flag")),
                }
            }else{None};
            let included=if covering{
                let n=take(&mut b,1)?[0]as usize;if n>MAX_INCLUDE{return Err(Error::Corrupt("covering included count"));}
                (0..n).map(|_|get_u16(&mut b)).collect::<Result<Vec<_>>>()?
            }else{vec![]};
            let valid_cover=included.is_empty()||(unique&&key_kind==IndexKeyKind::Numeric&&predicate.is_none()&&included.iter().all(|c|*c!=column&&(*c as usize)<columns.len())&&included.windows(2).all(|x|x[0]<x[1]));
            let signature=predicate.as_ref().map(|p|predicate_bytes(&columns,p).map(|b|(p.column,b))).transpose()?;
            let kind_tag=match key_kind{IndexKeyKind::Numeric=>0,IndexKeyKind::TextHash=>1,IndexKeyKind::CompositeHash=>2,IndexKeyKind::FullTextHash=>3};
            let entries_valid=if key_kind==IndexKeyKind::FullTextHash{u128::from(entries)<=u128::from(rows)*crate::fulltext::MAX_TOKENS as u128}else{entries<=rows};
            if !names.insert(name.clone())||!positions.insert((kind_tag,parts.clone(),signature,included.clone()))||!valid_parts||!valid_cover||predicate.is_some()&&key_kind!=IndexKeyKind::Numeric||
                !entries_valid||distinct_values>entries||(key_kind==IndexKeyKind::Numeric&&unique&&distinct_values!=entries)||
                (entries==0&&distinct_values!=0)||(entries!=0&&distinct_values==0)||(index_root==0&&distinct_values!=0)||index_root>pages||(index_root!=0&&(index_root>=catalog_root||!roots.insert(index_root))){
                return Err(Error::Corrupt("invalid unique index descriptor"));
            }
            indexes.push(IndexInfo{name,column,columns:parts,predicate,included,entries,unique,distinct_values,key_kind,root:index_root});
        }
    }
    if fulltext&&!indexes.iter().any(|i|i.key_kind==IndexKeyKind::FullTextHash){return Err(Error::Corrupt("noncanonical full-text catalog descriptor"));}
    if covering&&!fulltext&&!indexes.iter().any(|i|!i.included.is_empty()){return Err(Error::Corrupt("noncanonical covering catalog descriptor"));}
    if partial&&!covering&&!indexes.iter().any(|i|i.predicate.is_some()){return Err(Error::Corrupt("noncanonical partial catalog descriptor"));}
    if composite&&!partial&&!indexes.iter().any(|i|i.key_kind==IndexKeyKind::CompositeHash){return Err(Error::Corrupt("noncanonical composite catalog descriptor"));}
    if text&&!composite&&!indexes.iter().any(|i|i.key_kind==IndexKeyKind::TextHash){return Err(Error::Corrupt("noncanonical text catalog descriptor"));}
    if posting&&!text&&!indexes.iter().any(|i|!i.unique){return Err(Error::Corrupt("noncanonical posting catalog descriptor"));}
    if !b.is_empty() {return Err(Error::Corrupt("catalog trailing bytes"));}
    let schema = Schema { columns };
    schema
        .validate()
        .map_err(|_| Error::Corrupt("schema invalid"))?;
    Ok(TableInfo {
        id,
        name,
        schema,
        rows,
        indexes,
        constraints:TableConstraints::default(),foreign_keys:vec![],referenced_by:vec![],retired_names:vec![],auto_high_water:None,
        root,
    })
}
pub(crate) fn encode_checked_row(table:&TableInfo,values:&[Value],compression:bool)->Result<Vec<u8>>{
    let legacy_len=validated_row_size(&table.schema,values)?;table.constraints.enforce(values)?;
    let packed=packed_row::encode_with_capacity(values,legacy_len);
    #[cfg(feature="experimental-relational-lz4")]
    if compression&&packed.len()>=packed_row::MIN_COMPRESS_BYTES{
        if let Some(compressed)=packed_row::maybe_compress(&packed){
            if compressed.len()<legacy_len{return Ok(compressed);}
        }
    }
    #[cfg(not(feature="experimental-relational-lz4"))]
    let _=compression;
    if packed.len()<legacy_len{Ok(packed)}else{encode_row(&table.schema,values)}
}
pub(crate) fn decode_checked_row(table:&TableInfo,id:u64,bytes:&[u8])->Result<Row>{
    if table.auto_high_water.is_some_and(|high|id>high){return Err(Error::Corrupt("stored row exceeds auto ID high-water"));}
    let row=decode_row(&table.schema,id,bytes)?;
    table.constraints.enforce(&row.values).map_err(|_|Error::Corrupt("stored row violates CHECK constraint"))?;Ok(row)
}
/// The legacy encoding length is the original logical row-size bound.
fn validated_row_size(schema:&Schema,values:&[Value])->Result<usize>{
    if values.len()!=schema.columns.len(){return Err(Error::Invalid("column value count"));}
    let mut size=ROW_MAGIC.len();
    for (c,v) in schema.columns.iter().zip(values){
        let len=match(c.data_type,v){
            (_,Value::Null) if c.nullable=>0,
            (_,Value::Null)=>return Err(Error::Invalid("NOT NULL constraint")),
            (Type::Integer,Value::Integer(_))|(Type::Unsigned,Value::Unsigned(_))=>8,
            (Type::Real,Value::Real(v)) if v.is_finite()=>8,
            (Type::Boolean,Value::Boolean(_))=>1,
            (Type::Uuid,Value::Uuid(_))=>16,(Type::Decimal,Value::Decimal(_))=>17,
            (Type::Date,Value::Date(_))=>4,(Type::Time,Value::Time(_))|(Type::Timestamp,Value::Timestamp(_))=>8,
            (Type::Text,Value::Text(v))=>v.len().checked_add(4).ok_or(Error::Invalid("row byte limit"))?,
            (Type::Blob,Value::Blob(v))=>v.len().checked_add(4).ok_or(Error::Invalid("row byte limit"))?,
            (Type::Json,Value::Json(v))=>{let n=v.as_bytes().len();if n>MAX_JSON_BYTES{return Err(Error::Invalid("row JSON byte limit"));}n.checked_add(4).ok_or(Error::Invalid("row JSON byte limit"))?},
            _=>return Err(Error::Invalid("column type mismatch")),
        };
        size=size.checked_add(1).and_then(|n|n.checked_add(len)).ok_or(Error::Invalid("row byte limit"))?;
        if size>MAX_VALUE{return Err(Error::Invalid("row byte limit"));}
    }Ok(size)
}
fn encode_row(schema: &Schema, values: &[Value]) -> Result<Vec<u8>> {
    if values.len() != schema.columns.len() {
        return Err(Error::Invalid("column value count"));
    }
    let mut b = Vec::new();
    b.extend_from_slice(ROW_MAGIC);
    for (c, v) in schema.columns.iter().zip(values) {
        if matches!(v, Value::Null) {
            if !c.nullable {
                return Err(Error::Invalid("NOT NULL constraint"));
            }
            b.push(0);
            continue;
        }
        b.push(1);
        match (c.data_type, v) {
            (Type::Integer, Value::Integer(x)) => b.extend_from_slice(&x.to_le_bytes()),
            (Type::Unsigned, Value::Unsigned(x)) => b.extend_from_slice(&x.to_le_bytes()),
            (Type::Real, Value::Real(x)) if x.is_finite() => b.extend_from_slice(&x.to_le_bytes()),
            (Type::Boolean, Value::Boolean(x)) => b.push(u8::from(*x)),
            (Type::Text, Value::Text(s)) => {
                if s.len() > MAX_VALUE
                    || b.len()
                        .checked_add(4 + s.len())
                        .is_none_or(|n| n > MAX_VALUE)
                {
                    return Err(Error::Invalid("row byte limit"));
                }
                b.extend_from_slice(&(s.len() as u32).to_le_bytes());
                b.extend_from_slice(s.as_bytes());
            }
            (Type::Uuid, Value::Uuid(bytes)) => b.extend_from_slice(bytes),
            (Type::Decimal,Value::Decimal(value))=>b.extend_from_slice(value.as_bytes()),
            (Type::Date,Value::Date(value))=>b.extend_from_slice(value.as_bytes()),
            (Type::Time,Value::Time(value))=>b.extend_from_slice(value.as_bytes()),
            (Type::Timestamp,Value::Timestamp(value))=>b.extend_from_slice(value.as_bytes()),
            (Type::Json,Value::Json(value))=>{
                let n=value.as_bytes().len();
                if n>MAX_JSON_BYTES||b.len().checked_add(4+n).is_none_or(|n|n>MAX_VALUE){return Err(Error::Invalid("row JSON byte limit"));}
                b.extend_from_slice(&(n as u32).to_le_bytes());b.extend_from_slice(value.as_bytes());
            },
            (Type::Blob, Value::Blob(s)) => {
                if s.len() > MAX_VALUE
                    || b.len()
                        .checked_add(4 + s.len())
                        .is_none_or(|n| n > MAX_VALUE)
                {
                    return Err(Error::Invalid("row byte limit"));
                }
                b.extend_from_slice(&(s.len() as u32).to_le_bytes());
                b.extend_from_slice(s);
            }
            _ => return Err(Error::Invalid("column type mismatch")),
        }
        if b.len() > MAX_VALUE {
            return Err(Error::Invalid("row byte limit"));
        }
    }
    Ok(b)
}
pub(crate) fn decode_row(schema:&Schema,id:u64,b:&[u8])->Result<Row>{decode_row_selection(schema,id,b,None)}
fn decode_row_selection(schema:&Schema,id:u64,mut b:&[u8],selected:Option<usize>)->Result<Row>{
    if selected.is_some_and(|i|i>=schema.columns.len()){return Err(Error::Invalid("projection column index"));}
    if b.starts_with(packed_row::MAGIC){return packed_row::decode_selection(schema,id,b,selected);}
    if b.starts_with(packed_row::COMPRESSED_MAGIC){return packed_row::decode_compressed(schema,id,b,selected);}
    if take(&mut b, 8)? != ROW_MAGIC {
        return Err(Error::Corrupt("row format"));
    }
    let mut values=Vec::with_capacity(if selected.is_some(){1}else{schema.columns.len()});
    for (i,c) in schema.columns.iter().enumerate(){
        let wanted=selected.is_none_or(|x|x==i);
        let v = match take(&mut b, 1)?[0] {
            0 if c.nullable => Value::Null,
            1 => match c.data_type {
                Type::Integer => {
                    Value::Integer(i64::from_le_bytes(take(&mut b, 8)?.try_into().unwrap()))
                }
                Type::Unsigned => Value::Unsigned(get_u64(&mut b)?),
                Type::Real => {
                    let x = f64::from_le_bytes(take(&mut b, 8)?.try_into().unwrap());
                    if !x.is_finite() {
                        return Err(Error::Corrupt("nonfinite real"));
                    }
                    Value::Real(x)
                }
                Type::Boolean => match take(&mut b, 1)?[0] {
                    0 => Value::Boolean(false),
                    1 => Value::Boolean(true),
                    _ => return Err(Error::Corrupt("invalid Boolean")),
                },
                Type::Uuid=>Value::Uuid(take(&mut b,16)?.try_into().unwrap()),
                Type::Decimal=>Value::Decimal(Decimal::from_bytes(take(&mut b,17)?.try_into().unwrap()).map_err(|_|Error::Corrupt("invalid stored decimal"))?),
                Type::Date=>Value::Date(Date::from_bytes(take(&mut b,4)?.try_into().unwrap()).map_err(|_|Error::Corrupt("invalid stored date"))?),
                Type::Time=>Value::Time(Time::from_bytes(take(&mut b,8)?.try_into().unwrap()).map_err(|_|Error::Corrupt("invalid stored time"))?),
                Type::Timestamp=>Value::Timestamp(Timestamp::from_bytes(take(&mut b,8)?.try_into().unwrap()).map_err(|_|Error::Corrupt("invalid stored timestamp"))?),
                Type::Json=>{let n=get_u32(&mut b)? as usize;if n>MAX_JSON_BYTES{return Err(Error::Corrupt("stored JSON byte limit"));}let raw=take(&mut b,n)?;Value::Json(Json::parse(std::str::from_utf8(raw).map_err(|_|Error::Corrupt("stored JSON UTF8"))?).map_err(|_|Error::Corrupt("invalid stored JSON"))?)},
                Type::Text | Type::Blob => {
                    let n = get_u32(&mut b)? as usize;
                    if n > MAX_VALUE {
                        return Err(Error::Corrupt("row byte limit"));
                    }
                    let data = take(&mut b, n)?;
                    if c.data_type == Type::Text {
                        let s=std::str::from_utf8(data).map_err(|_|Error::Corrupt("row UTF8"))?;
                        if wanted{Value::Text(s.to_owned())}else{Value::Null}
                    }else if wanted{Value::Blob(data.to_vec())}else{Value::Null}
                }
            },
            _ => return Err(Error::Corrupt("NULL marker or constraint")),
        };
        if wanted{values.push(v);}
    }
    if !b.is_empty() {
        return Err(Error::Corrupt("row trailing bytes"));
    }
    Ok(Row { id, values })
}
pub(crate) fn lookup(db: &mut Db, m: Meta, name: &str) -> Result<TableInfo> {
    let name = ident(name)?;
    let mut result = None;
    if m.root != 0 {
        db.walk(m.root, m.pages, 0, 1, u64::MAX, &mut |k, v| {
            let t = cat_decode(k, v, m.root, m.pages)?;
            if t.name == name {
                result = Some(t);
                return Ok(false);
            }
            Ok(true)
        })?;
    }
    let t=result.ok_or(Error::NotFound)?;
    if let Some(lo)=t.auto_high_water.and_then(|high|high.checked_add(1)){
        if t.root!=0{db.walk(t.root,m.pages,0,lo,u64::MAX,&mut|_,_|Err(Error::Corrupt("auto ID watermark below existing row")))?;}
    }
    Ok(t)
}
pub(crate) fn table_meta(m: Meta, t: &TableInfo) -> Meta {
    Meta {
        root: t.root,
        count: t.rows,
        ..m
    }
}
pub struct RelDb {
    pub(crate) db: Db,
    history_present:bool,
    journal_path:Option<std::path::PathBuf>,
    // Only the exact committed generation/root is cacheable.
    last_table:Option<(Meta,TableInfo)>,
    pub(crate) cached_primary_sql:Option<(String,crate::sql::PreparedStatement)>,
}
impl RelDb {
    pub fn create(path: impl AsRef<Path>, ps: u32) -> Result<Self> {
        Self::from_db(Db::create_mode(path, ps, REL_VERSION)?)
    }
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::from_db(Db::open_mode(path, REL_VERSION)?)
    }
    pub(crate) fn from_db(mut db:Db)->Result<Self>{
        let m=db.m;let history=read_history(&mut db,m)?;let history_present=history.is_some();
        let compression=history.as_ref().is_some_and(|h|h.compression);
        if compression&&!db.file.pq_only(){return Err(Error::Invalid("compressed relational catalog requires mandatory PQ-only storage"));}
        db.relational_compression=compression;
        let logical=m.count.checked_sub(u64::from(history_present)).ok_or(Error::Corrupt("catalog count"))?;
        if logical>MAX_TABLES{return Err(Error::Corrupt("catalog size"));}
        Ok(Self{db,history_present,journal_path:None,last_table:None,cached_primary_sql:None})
    }
    pub fn create_encrypted(path:impl AsRef<Path>,ps:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        Self::from_db(Db::create_encrypted_mode(path,ps,REL_VERSION,password,key)?)
    }
    /// Opt into authenticated COW intent journal for every relational write
    /// transaction on this opened handle. Unix only; no plaintext mode.
    pub fn create_encrypted_journaled(path:impl AsRef<Path>,ps:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        let path=path.as_ref();let side=crate::journal::prepare_relational_journal(path)?;
        let mut db=Self::create_encrypted(path,ps,password,key)?;
        crate::journal::guard_relational_journal(&db.db,&side)?;
        crate::journal::sync_relational_journal_parent(&side)?;
        db.journal_path=Some(side);Ok(db)
    }
    pub fn open_encrypted_journaled(path:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        let path=path.as_ref();let side=crate::journal::prepare_relational_journal(path)?;
        let mut db=Self::open_encrypted(path,password,key)?;
        crate::journal::guard_relational_journal(&db.db,&side)?;
        db.journal_path=Some(side);Ok(db)
    }
    /// Attach existing locked encrypted handle to a prepared durable journal
    /// path, without reopening and losing the lock during managed cutover.
    #[cfg(unix)]
    pub(crate) fn enable_managed_journal(mut self,path:&Path)->Result<Self>{
        if self.db.reuse.is_some(){return Err(Error::Invalid("journal cannot attach to reuse-enabled database"));}
        let side=crate::journal::prepare_relational_journal(path)?;
        crate::journal::guard_relational_journal(&self.db,&side)?;
        self.journal_path=Some(side);
        Ok(self)
    }
    #[cfg(unix)]
    pub(crate) fn guard_managed_journal(&self)->Result<()>{
        let side=self.journal_path.as_ref().ok_or(Error::Invalid("managed rotation requires journaled handle"))?;
        crate::journal::guard_relational_journal(&self.db,side)
    }
    #[cfg(unix)]
    pub(crate) fn pitr_journal_path(&self)->Result<&Path>{
        self.journal_path.as_deref().ok_or(Error::Invalid("PITR requires journaled relational handle"))
    }
    pub fn create_encrypted_rotatable(path:impl AsRef<Path>,ps:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        Self::from_db(Db::create_rotatable_mode(path,ps,REL_VERSION,password,key)?)
    }
    pub fn credential_status(&self)->Result<Option<crate::rotation::CredentialStatus>>{self.db.credential_status()}
    pub fn rotate_credentials(&mut self,password:&[u8],key:Option<&[u8;32]>)->Result<crate::rotation::CredentialStatus>{self.db.rotate_credentials(password,key)}
    pub fn open_encrypted(path:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        Self::from_db(Db::open_encrypted_mode(path,REL_VERSION,password,key)?)
    }
    #[cfg(feature="pq-identity")]
    pub fn seal_pq_owner_dek(&self,recipient:&[u8])->Result<[u8;crate::pq_dek_envelope::ENVELOPE_BYTES]>{
        if self.journal_path.is_some(){return Err(Error::Invalid("journaled owner envelope unsupported"));}
        self.db.seal_pq_owner_dek(recipient)
    }
    #[cfg(feature="pq-identity")]
    pub fn open_pq_owner_anchored(path:impl AsRef<Path>,envelope:&[u8],owner:&dyn crate::pq_dek_envelope::OwnerDecapsulator,
        anchor:&crate::rollback_anchor::RollbackAnchor)->Result<Self>{
        let mut db=Self::from_db(Db::open_pq_owner_mode(path,REL_VERSION,envelope,owner)?)?;
        db.verify_rollback_anchor(anchor)?;Ok(db)
    }
    #[cfg(feature="pq-identity")]
    pub fn create_pq_only(path:impl AsRef<Path>,ps:u32,recipient:&[u8])->Result<Self>{
        Self::from_db(Db::create_pq_only_mode(path,ps,REL_VERSION,recipient)?)
    }
    /// Explicit no-clobber creation of a new adaptive-compression PQ database.
    /// Never upgrades existing files. Authenticated mandatory capability is
    /// committed before returning a usable handle.
    #[cfg(all(feature="pq-identity",feature="experimental-relational-lz4"))]
    pub fn create_pq_only_compressed(path:impl AsRef<Path>,ps:u32,recipient:&[u8])->Result<Self>{
        let mut db=Db::create_pq_only_mode(path,ps,REL_VERSION,recipient)?;
        let marker=CatalogHistory{compression:true,..CatalogHistory::default()}.encode()?;
        let mut tx=db.transaction()?;tx.put(0,&marker)?;tx.commit()?;
        Self::from_db(db)
    }
    pub fn relational_compression(&self)->bool{self.db.relational_compression}
    #[cfg(feature="pq-identity")]
    pub fn open_pq_only_anchored(path:impl AsRef<Path>,owner:&dyn crate::pq_dek_envelope::OwnerDecapsulator,
        anchor:&crate::rollback_anchor::RollbackAnchor)->Result<Self>{
        let mut db=Self::from_db(Db::open_pq_only_mode(path,REL_VERSION,owner)?)?;
        db.verify_rollback_anchor(anchor)?;Ok(db)
    }
    #[cfg(feature="pq-identity")]
    pub fn rotate_pq_owner(&mut self,recipient:&[u8])->Result<crate::rotation::CredentialStatus>{
        if self.journal_path.is_some(){return Err(Error::Invalid("journaled PQ-only credential rewrap unsupported"));}
        self.db.rotate_pq_owner(recipient)
    }
    pub fn open_encrypted_anchored(path:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>,anchor:&crate::rollback_anchor::RollbackAnchor)->Result<Self>{
        let mut db=Self::open_encrypted(path,password,key)?;
        db.verify_rollback_anchor(anchor)?;
        Ok(db)
    }
    pub fn capture_rollback_anchor(&mut self)->Result<crate::rollback_anchor::RollbackAnchor>{
        if !self.db.file.encrypted(){return Err(Error::Invalid("encrypted relational database required"));}
        self.check()?;
        crate::rollback_anchor::capture_verified(&self.db)
    }
    pub fn verify_rollback_anchor(&mut self,anchor:&crate::rollback_anchor::RollbackAnchor)->Result<()>{
        crate::rollback_anchor::verify(&self.db,anchor)?;
        self.check()?;
        Ok(())
    }
    pub fn stats(&self) -> Result<crate::Stats> {
        let mut stats=self.db.stats()?;
        stats.record_count=stats.record_count.checked_sub(u64::from(self.history_present)).ok_or(Error::Corrupt("catalog count"))?;
        Ok(stats)
    }
    /// Read-only page census for exclusive, ordinary relational databases.
    /// Does not authorize page reuse; retained journal/snapshot history is not
    /// included, and journaled handles are rejected.
    pub fn space_report(&mut self,bitmap_budget:usize)->Result<crate::packed_reuse::RelationalSpaceReport>{
        if self.journal_path.is_some(){return Err(Error::Invalid("space census does not cover journal history"));}
        self.db.relational_space_report(bitmap_budget)
    }
    /// Opt-in safe two-header reclamation for ordinary, exclusive local DBs.
    /// Reuse is memory-only, never enabled implicitly on open.
    pub fn enable_page_reuse(&mut self,policy:crate::packed_reuse::ReusePolicy)->Result<()>{
        if self.journal_path.is_some()||self.db.credential_status()?.is_some(){return Err(Error::Invalid("relational reuse excludes journaled/rotatable databases"));}
        self.check()?;
        self.db.configure_relational_reuse(policy)
    }
    pub(crate) fn enable_pinned_page_reuse(&mut self,policy:crate::packed_reuse::ReusePolicy,
        pins:std::sync::Arc<crate::packed_reuse::SnapshotPins>)->Result<()>{
        if self.journal_path.is_some()||self.db.credential_status()?.is_some(){return Err(Error::Invalid("shared reuse excludes journaled/rotatable databases"));}
        self.check()?;
        self.db.configure_relational_reuse_pinned(policy,Some(pins))
    }
    pub fn reuse_stats(&self)->crate::packed_reuse::ReuseStats{self.db.reuse.as_ref().map(|p|p.stats()).unwrap_or_default()}
    pub fn configure_buffers(&mut self, read: usize, dirty: usize) -> Result<()> {
        self.db.configure_buffers(read, dirty)
    }
    pub fn table(&mut self, name: &str) -> Result<TableInfo> {
        self.db.usable()?;
        let m=self.db.m;let normalized=ident(name)?;
        if let Some((cached,t))=&self.last_table{
            if *cached==m&&t.name==normalized{return Ok(t.clone());}
        }
        let t=lookup(&mut self.db,m,&normalized)?;
        self.last_table=Some((m,t.clone()));Ok(t)
    }
    pub fn list_tables(&mut self, mut f: impl FnMut(&TableInfo) -> Result<bool>) -> Result<()> {
        self.db.usable()?;
        let m = self.db.m;
        if m.root != 0 {
            self.db.walk(m.root, m.pages, 0, 1, u64::MAX, &mut |k, v| {
                f(&cat_decode(k, v, m.root, m.pages)?)
            })?;
        }
        Ok(())
    }
    pub fn get(&mut self, name: &str, id: u64) -> Result<Option<Row>> {
        let t = self.table(name)?;
        let m = table_meta(self.db.m, &t);
        self.db
            .get_at(m, id)?
            .map(|v| decode_checked_row(&t, id, &v))
            .transpose()
    }
    pub fn scan(
        &mut self,
        name: &str,
        lo: u64,
        hi: u64,
        mut f: impl FnMut(Row) -> Result<bool>,
    ) -> Result<()> {
        let t = self.table(name)?;
        let m = table_meta(self.db.m, &t);
        if lo <= hi && m.root != 0 {
            self.db.walk(m.root, m.pages, 0, lo, hi, &mut |k, v| {
                f(decode_checked_row(&t, k, v)?)
            })?;
        }
        Ok(())
    }
    pub fn transaction(&mut self) -> Result<RelTx<'_>> {
        if let Some(p)=&self.journal_path{crate::journal::guard_relational_journal(&self.db,p)?;}
        let pending_history=self.history_present;
        Ok(RelTx {
            tx: self.db.transaction()?,
            failed: false,
            history_present:&mut self.history_present,
            pending_history,
            journal_path:self.journal_path.as_deref(),
            savepoints:Vec::new(),
            last_table:&mut self.last_table,
            mixed_numeric:None,
            mixed_catalog:None,
        })
    }
    /// Internal SQL snapshot reader. Even a mistaken write path may not
    /// stage/append/commit on a retained older root.
    pub(crate) fn snapshot_read_transaction(&mut self,m:Meta)->Result<RelTx<'_>>{
        if m.version!=self.db.m.version||m.ps!=self.db.m.ps||m.generation>self.db.m.generation||m.pages>self.db.m.pages{
            return Err(Error::Corrupt("SQL read snapshot outside retained committed state"));
        }
        let history=read_history(&mut self.db,m)?;
        let pending_history=history.is_some();
        if history.as_ref().is_some_and(|h|h.compression)!=self.db.relational_compression{return Err(Error::Corrupt("catalog capability changed"));}
        let mut tx=self.db.transaction()?;tx.m=m;tx.snapshot_only=true;
        Ok(RelTx{tx,failed:false,history_present:&mut self.history_present,pending_history,journal_path:None,savepoints:Vec::new(),last_table:&mut self.last_table,mixed_numeric:None,mixed_catalog:None})
    }
    pub fn check(&mut self) -> Result<(u64, u64)> {
        self.db.usable()?;
        let m = self.db.m;
        let history=read_history(&mut self.db,m)?;
        if history.is_some()!=self.history_present||history.as_ref().is_some_and(|h|h.compression)!=self.db.relational_compression{return Err(Error::Corrupt("catalog history/capability state"));}
        let logical=m.count.checked_sub(u64::from(history.is_some())).ok_or(Error::Corrupt("catalog count"))?;
        if logical>MAX_TABLES{return Err(Error::Corrupt("catalog size"));}
        // Validate the catalog tree first, then load descriptors one at a time.
        // In particular, do not retain all tables' DEFAULT/CHECK metadata.
        let n = self.db.verify_each(|id, b| {if id==0{CatalogHistory::decode(b)?;}else{cat_decode(id,b,m.root,m.pages)?;}Ok(())})?;
        if n!=m.count{return Err(Error::Corrupt("catalog count mismatch"));}
        let history=history.unwrap_or_default();
        let mut retired_count=history.names.len();
        let mut names=history.names.into_iter().collect::<BTreeSet<_>>();

        let compression=self.db.relational_compression;
        let mut index_names=BTreeSet::new();
        let mut roots = BTreeSet::new();
        let mut total = 0u64;
        let mut next=if m.root==0{None}else{Some(1u64)};
        while let Some(lo)=next{
            let mut ids=Vec::with_capacity(INDEX_BATCH);
            self.db.walk(m.root,m.pages,0,lo,u64::MAX,&mut|id,_|{ids.push(id);Ok(ids.len()<INDEX_BATCH)})?;
            next=if ids.len()==INDEX_BATCH{ids.last().and_then(|id|id.checked_add(1))}else{None};
            for id in ids{
            let bytes=self.db.get_at(m,id)?.ok_or(Error::Corrupt("missing catalog descriptor"))?;
            let t=cat_decode(id,&bytes,m.root,m.pages)?;
            if !names.insert(t.name.clone()) || t.root != 0 && !roots.insert(t.root) {
                return Err(Error::Corrupt("duplicate catalog name/root"));
            }
            retired_count=retired_count.checked_add(t.retired_names.len()).ok_or(Error::Corrupt("retired name count overflow"))?;
            if retired_count>MAX_CATALOG_RETIRED{return Err(Error::Corrupt("catalog retired name limit"));}
            for name in &t.retired_names{if !names.insert(name.clone()){return Err(Error::Corrupt("duplicate active/retired table name"));}}
            let rows = if t.root == 0 {
                0
            } else {
                self.db
                    .verify_tree(t.root, 0, None, None, &mut |k, v| {
                        if !compression&&v.starts_with(packed_row::COMPRESSED_MAGIC){return Err(Error::Corrupt("compressed row without authenticated catalog capability"));}
                        decode_checked_row(&t, k, v)?;
                        Ok(())
                    })?
                    .0
            };
            if rows != t.rows {
                return Err(Error::Corrupt("table count mismatch"));
            }
            foreign_keys::verify(&mut self.db,m,&t)?;
            for i in &t.indexes{
                if !index_names.insert(i.name.clone())||(i.root!=0&&!roots.insert(i.root)){
                    return Err(Error::Corrupt("duplicate index name/root"));
                }
                verify_index(&mut self.db,m,&t,i)?;
            }
            total = total
                .checked_add(rows)
                .ok_or(Error::Corrupt("total row overflow"))?;
            }
        }
        Ok((logical, total))
    }
}
pub struct RelTx<'a> {
    tx: Tx<'a>,
    failed: bool,
    history_present:&'a mut bool,
    pending_history:bool,
    journal_path:Option<&'a Path>,
    savepoints:Vec<(String,Meta,bool)>,
    last_table:&'a mut Option<(Meta,TableInfo)>,
    // Original and current membership for deferred nonunique numeric postings.
    mixed_numeric:Option<BTreeMap<(usize,u64,u64),(bool,bool)>>,
    mixed_catalog:Option<Meta>,
}
impl RelTx<'_> {
    fn ensure(&self) -> Result<()> {
        if self.failed || self.tx.failed {
            Err(Error::Invalid(
                "failed relational transaction; rollback required",
            ))
        } else {
            Ok(())
        }
    }
    /// A run never exposes intermediate roots to a statement, savepoint or
    /// snapshot. The pool starts above every prior transaction/savepoint
    /// page and is discarded before any other statement may observe roots.
    /// Journaled and rotatable handles retain existing allocation behavior.
    fn with_private_index_run<T>(&mut self,f:impl FnOnce(&mut Self)->Result<T>)->Result<T>{
        self.ensure()?;
        let eligible=self.journal_path.is_none()&&self.tx.db.credential_status()?.is_none();
        if eligible{self.tx.begin_private_run_recycle()?;}
        let result=f(self);
        if eligible{self.tx.end_private_run_recycle();}
        result
    }
    fn fail<T>(&mut self, r: Result<T>) -> Result<T> {
        if r.is_err() {
            self.failed = true;
        }
        r
    }
    pub(crate) fn authorize_fk_dependencies(&mut self,t:&TableInfo,deleting:bool,mut authorize:impl FnMut(&str,u64,bool)->Result<()>)->Result<()>{
        let m=self.tx.m;let mut ids=t.foreign_keys.iter().map(|f|f.parent_table).collect::<BTreeSet<_>>();
        if deleting{ids.extend(foreign_keys::children(self.tx.db,m,t.id)?);}
        for id in ids{let b=self.tx.db.get_at(m,id)?.ok_or(Error::Corrupt("missing referenced table"))?;let d=cat_decode(id,&b,m.root,m.pages)?;authorize(&d.name,id,false)?;}Ok(())
    }
    pub(crate) fn find(&mut self, name: &str) -> Result<TableInfo> {
        self.ensure()?;
        self.tx.flush_staged()?;
        let m=self.tx.m;let normalized=ident(name)?;
        // Never cache a staged/rolled-back root or an old MVCC snapshot.
        // Uncommitted page IDs may be reused after rollback.
        if m==self.tx.db.m{
            if let Some((cached,t))=&*self.last_table{
                if *cached==m&&t.name==normalized{return Ok(t.clone());}
            }
            let t=lookup(self.tx.db,m,&normalized)?;
            *self.last_table=Some((m,t.clone()));Ok(t)
        }else{lookup(self.tx.db,m,&normalized)}
    }
    pub fn create_table(&mut self,name:&str,schema:Schema)->Result<u64>{self.create_table_with_constraints(name,schema,TableConstraints::default())}
    pub fn create_table_with_constraints(&mut self,name:&str,schema:Schema,constraints:TableConstraints)->Result<u64>{self.create_table_with_foreign_keys(name,schema,constraints,vec![])}
    pub fn create_table_with_foreign_keys(&mut self,name:&str,schema:Schema,constraints:TableConstraints,refs:Vec<(u16,String)>)->Result<u64>{
        self.create_table_with_options(name,schema,constraints,refs,false)
    }
    pub fn create_table_with_options(&mut self,name:&str,mut schema:Schema,constraints:TableConstraints,refs:Vec<(u16,String)>,auto_increment:bool)->Result<u64>{
        self.ensure()?;
        let result = (|| {
            let name = ident(name)?;
            schema.validate()?;constraints.validate(&schema)?;
            for c in &mut schema.columns {
                c.name = ident(&c.name)?
            }
            self.tx.flush_staged()?;
            let m = self.tx.m;
            let history=read_history(self.tx.db,m)?;
            if history.is_some()!=self.pending_history{return Err(Error::Corrupt("catalog history state"));}
            let active=m.count.checked_sub(u64::from(history.is_some())).ok_or(Error::Corrupt("catalog count"))?;
            if active>=MAX_TABLES{return Err(Error::Invalid("active table limit 65536"));}
            let history=history.unwrap_or_default();
            if history.names.binary_search(&name).is_ok(){return Err(Error::Exists);}
            let mut max=history.retired_max_id;
            if m.root != 0 {
                self.tx
                    .db
                    .walk(m.root, m.pages, 0, 1, u64::MAX, &mut |id, b| {
                        let t = cat_decode(id, b, m.root, m.pages)?;
                        if t.name == name || t.retired_names.binary_search(&name).is_ok() {
                            return Err(Error::Exists);
                        }
                        max = max.max(id);
                        Ok(true)
                    })?;
            }
            let id = max
                .checked_add(1)
                .ok_or(Error::Invalid("table ID exhausted"))?;
            if refs.len()>MAX_COLUMNS{return Err(Error::Invalid("foreign key count"));}
            let mut foreign_keys=Vec::new();
            for (column,parent) in refs{
             if ident(&parent)?==name{return Err(Error::Invalid("self foreign key unsupported"));}
             let p=lookup(self.tx.db,m,&parent)?;
             foreign_keys.push(ForeignKey{column,parent_table:p.id});
            }
            foreign_keys.sort_by_key(|f|f.column);
            let t = TableInfo {
                id,
                name,
                schema,
                rows: 0,
                indexes: Vec::new(),
                constraints,
                foreign_keys,
                referenced_by:vec![],retired_names:vec![],auto_high_water:if auto_increment{Some(0)}else{None},
                root: 0,
            };
            let encoded=cat_encode(&t)?;
            let parents=t.foreign_keys.iter().map(|f|f.parent_table).collect::<BTreeSet<_>>();
            for parent in parents{
                let cat=self.tx.m;
                let b=self.tx.db.get_at(cat,parent)?.ok_or(Error::Corrupt("missing parent catalog"))?;
                let mut p=cat_decode(parent,&b,cat.root,cat.pages)?;
                p.referenced_by.push(id);
                p.referenced_by.sort_unstable();
                self.tx.put(parent,&cat_encode(&p)?)?;
                self.tx.flush_staged()?;
            }
            self.tx.insert(id, &encoded)?;
            self.tx.flush_staged()?;
            Ok(id)
        })();
        self.fail(result)
    }
    fn with_table<T>(
        &mut self,
        name: &str,
        op: impl FnOnce(&mut Tx<'_>, &mut TableInfo,Meta) -> Result<T>,
    ) -> Result<T> {
        self.ensure()?;
        let result = (|| {
            let mut t = self.find(name)?;
            if !t.indexes.is_empty(){return Err(Error::Invalid("indexed table mutation must maintain unique indexes"));}
            let cat = self.tx.m;
            self.tx.m = table_meta(cat, &t);
            let out=self.tx.with_rel_reuse_role(crate::RelReuseRole::Plain,|tx|{
                let out=op(tx,&mut t,cat)?;tx.flush_staged()?;Ok(out)
            })?;
            t.root = self.tx.m.root;
            t.rows = self.tx.m.count;
            let pages = self.tx.m.pages;
            self.tx.m = Meta { pages, ..cat };
            self.save_table(&t)?;
            Ok(out)
        })();
        self.fail(result)
    }
    fn is_indexed(&mut self,name:&str)->Result<bool>{
        let result=self.find(name).map(|t|!t.indexes.is_empty());self.fail(result)
    }
    pub fn insert_with_defaults(&mut self,name:&str,id:u64,values:Vec<Option<Value>>)->Result<()>{
        let result=(||{let table=self.find(name)?;let values=table.materialize_values(values)?;self.insert(name,Row{id,values})})();
        self.fail(result)
    }
    /// Returns the ID assigned in this transaction; commit is still required.
    pub fn insert_auto(&mut self,name:&str,values:Vec<Option<Value>>)->Result<u64>{
        let result=(||{let table=self.find(name)?;let id=table.next_auto_id()?;let values=table.materialize_values(values)?;self.insert(name,Row{id,values})?;Ok(id)})();
        self.fail(result)
    }
    pub fn insert(&mut self, name: &str, row: Row) -> Result<()> {
        if !self.is_indexed(name)?{
            self.with_table(name, |tx, schema,cat| {let b=encode_checked_row(schema,&row.values,tx.db.relational_compression)?;let targets=foreign_keys::targets(tx.db,cat,schema)?;foreign_keys::enforce(tx.db,&targets,&row.values)?;tx.insert(row.id,&b)?;schema.observe_insert_id(row.id);Ok(())})
        }else{self.indexed_change(name,row.id,Some(row),Change::Insert).map(|_|())}
    }
    pub fn insert_many(
        &mut self,
        name: &str,
        rows: impl IntoIterator<Item = Result<Row>>,
    ) -> Result<u64> {
        if self.is_indexed(name)?{
            let result=self.with_private_index_run(|rel|{
                let mut t=rel.find(name)?;let mut n=0u64;
                for row in rows{
                    let row=row?;let id=row.id;let old=rel.read_batch_row(&t,id)?;
                    rel.indexed_change_resolved(&mut t,id,Some(row),old,Change::Insert)?;
                    n=n.checked_add(1).ok_or(Error::Invalid("count overflow"))?;
                }
                if n>0{rel.save_table(&t)?;}Ok(n)
            });return self.fail(result);
        }
        self.with_table(name, |tx, schema,cat| {
            let targets=foreign_keys::targets(tx.db,cat,schema)?;
            let mut memo=foreign_keys::ReferenceMemo::new();
            let mut n = 0u64;
            for row in rows {
                let r = row?;
                let b=encode_checked_row(schema,&r.values,tx.db.relational_compression)?;memo.enforce(tx.db,&targets,&r.values)?;tx.insert(r.id,&b)?;schema.observe_insert_id(r.id);
                n = n.checked_add(1).ok_or(Error::Invalid("count overflow"))?;
            }
            Ok(n)
        })
    }
    /// Same-table SQL INSERT statements streamed as row items and explicit
    /// statement boundaries. Counts are provisional until outer commit.
    pub(crate) fn insert_many_events(
        &mut self,name:&str,items:impl IntoIterator<Item=Result<Option<Row>>>,
        mut affected:impl FnMut(u64)->Result<()>,
    )->Result<()>{
        if self.is_indexed(name)?{
            let result=self.with_private_index_run(|rel|{
                let mut t=rel.find(name)?;let mut n=0u64;let mut changed=false;
                for item in items{
                    if let Some(row)=item?{
                        let id=row.id;let old=rel.read_batch_row(&t,id)?;
                        rel.indexed_change_resolved(&mut t,id,Some(row),old,Change::Insert)?;
                        changed=true;n=n.checked_add(1).ok_or(Error::Invalid("count overflow"))?;
                    }else{affected(n)?;n=0;}
                }
                if n!=0{return Err(Error::Invalid("missing INSERT statement boundary"));}
                if changed{rel.save_table(&t)?;}Ok(())
            });return self.fail(result);
        }
        self.with_table(name,|tx,t,cat|{
            let targets=foreign_keys::targets(tx.db,cat,t)?;
            let mut memo=foreign_keys::ReferenceMemo::new();let mut n=0u64;
            for item in items{
                if let Some(row)=item?{
                    let bytes=encode_checked_row(t,&row.values,tx.db.relational_compression)?;
                    memo.enforce(tx.db,&targets,&row.values)?;
                    tx.insert(row.id,&bytes)?;t.observe_insert_id(row.id);
                    n=n.checked_add(1).ok_or(Error::Invalid("count overflow"))?;
                }else{affected(n)?;n=0;}
            }
            if n!=0{return Err(Error::Invalid("missing INSERT statement boundary"));}Ok(())
        })
    }
    /// Stream newly generated IDs into an empty, nonindexed row tree.
    /// Dense values obey the ordinary typed row/foreign key constraints.
    /// Uses persisted sequence even if all old rows were deleted.
    pub fn bulk_insert_auto_sorted(&mut self,name:&str,rows:impl IntoIterator<Item=Result<Vec<Value>>>)->Result<u64>{
        let result=(||{
            let table=self.find(name)?;
            let mut high=table.auto_high_water.ok_or(Error::Invalid("table does not use AUTOINCREMENT"))?;
            self.bulk_insert_sorted(name,rows.into_iter().map(|values|{
                let values=values?;
                high=high.checked_add(1).ok_or(Error::Invalid("auto ID exhausted"))?;
                Ok(Row{id:high,values})
            }))
        })();
        self.fail(result)
    }
    pub fn bulk_insert_sorted(
        &mut self,
        name: &str,
        rows: impl IntoIterator<Item = Result<Row>>,
    ) -> Result<u64> {
        if self.is_indexed(name)?{
            self.failed=true;
            return Err(Error::Invalid("indexed sorted bulk load not implemented; use insert_many"));
        }
        self.with_table(name, |tx, schema,cat| {
            // A tree emptied by deletion may still have an empty physical root.
            // Confirm no reachable rows before replacing that root, in this
            // transaction only; historical snapshots remain unchanged.
            if tx.m.count==0&&tx.m.root!=0{
                tx.db.walk(tx.m.root,tx.m.pages,0,0,u64::MAX,&mut|_,_|Err(Error::Corrupt("empty bulk table contains rows")))?;
                tx.m.root=0;
            }
            if schema.foreign_keys.is_empty(){
                let mut high=schema.auto_high_water;
                let compression=tx.db.relational_compression;
                let count=tx.bulk_load_sorted_owned(rows.into_iter().map(|r|{let r=r?;let bytes=encode_checked_row(schema,&r.values,compression)?;if let Some(h)=high.as_mut(){*h=(*h).max(r.id);}Ok((r.id,bytes))}))?;
                schema.auto_high_water=high;return Ok(count);
            }
            if tx.m.root!=0{return Err(Error::Invalid("bulk load requires a new empty store"));}
            let targets=foreign_keys::targets(tx.db,cat,schema)?;
            let mut builder=crate::PackedBuilder::new();
            let mut memo=foreign_keys::ReferenceMemo::new();
            for r in rows{let r=r?;let b=encode_checked_row(schema,&r.values,tx.db.relational_compression)?;memo.enforce(tx.db,&targets,&r.values)?;builder.push(tx,r.id,&b)?;schema.observe_insert_id(r.id);}
            builder.finish(tx)
        })
    }
    pub fn update(&mut self, name: &str, row: Row) -> Result<()> {
        if !self.is_indexed(name)?{
            self.with_table(name, |tx,schema,cat|{let b=encode_checked_row(schema,&row.values,tx.db.relational_compression)?;let targets=foreign_keys::targets(tx.db,cat,schema)?;foreign_keys::enforce(tx.db,&targets,&row.values)?;tx.update(row.id,&b)})
        }else{self.indexed_change(name,row.id,Some(row),Change::Update).map(|_|())}
    }
    /// Stream fully specified replacements in input order inside this transaction.
    /// Missing IDs, invalid values, index conflicts and iterator errors poison
    /// the transaction; repeated IDs have normal sequential update semantics.
    /// Unindexed tables keep the row root staged across the batch, subject to
    /// the existing dirty-page budget, then publish one catalog descriptor.
    /// Indexed tables retain per-row index maintenance and exact sequential
    /// constraint checks, while publishing one catalog descriptor per run.
    pub fn update_many(
        &mut self,
        name: &str,
        rows: impl IntoIterator<Item = Result<Row>>,
    ) -> Result<u64> {
        let indexed = self.is_indexed(name)?;
        let mut rows = rows.into_iter().peekable();
        if rows.peek().is_none() { return Ok(0); }
        if indexed {
            let result=self.with_private_index_run(|rel| {
                let mut t=rel.find(name)?;let mut n=0u64;
                for row in rows{
                    let row=row?;let id=row.id;let old=rel.read_batch_row(&t,id)?;
                    rel.indexed_change_resolved(&mut t,id,Some(row),old,Change::Update)?;
                    n=n.checked_add(1).ok_or(Error::Invalid("count overflow"))?;
                }
                if n>0{rel.save_table(&t)?;}Ok(n)
            });
            return self.fail(result);
        }
        self.with_table(name, |tx, schema, cat| {
            // Foreign targets are other immutable table roots. No parent
            // mutation occurs inside this operation, and self-FKs are denied.
            let targets=foreign_keys::targets(tx.db,cat,schema)?;
            let mut memo=foreign_keys::ReferenceMemo::new();
            let mut n=0u64;
            for row in rows {
                let r=row?;
                let b=encode_checked_row(schema,&r.values,tx.db.relational_compression)?;
                memo.enforce(tx.db,&targets,&r.values)?;
                tx.update(r.id,&b)?;
                n=n.checked_add(1).ok_or(Error::Invalid("count overflow"))?;
            }
            Ok(n)
        })
    }
    /// Consecutive point SQL UPDATE statements on the same table.
    /// The input iterator charges query work before each read; transform and
    /// per-statement affected event preserve ordered read-your-writes.
    /// Every intermediate row is checked and every output remains provisional.
    pub(crate) fn update_many_mapped<T>(
        &mut self,
        name: &str,
        entries: impl IntoIterator<Item = Result<(u64,T)>>,
        mut transform: impl FnMut(&Schema,&mut Row,T)->Result<()>,
        mut affected: impl FnMut()->Result<()>,
    )->Result<()> {
        if self.is_indexed(name)?{
            let result=self.with_private_index_run(|rel|{
                let mut t=rel.find(name)?;let mut n=0u64;
                for entry in entries{
                    let(id,change)=entry?;let old=rel.read_batch_row(&t,id)?.ok_or(Error::NotFound)?;
                    let mut row=old.clone();transform(&t.schema,&mut row,change)?;
                    if row.id!=id{return Err(Error::Invalid("primary ID cannot be updated"));}
                    rel.indexed_change_resolved(&mut t,id,Some(row),Some(old),Change::Update)?;
                    affected()?;n=n.checked_add(1).ok_or(Error::Invalid("count overflow"))?;
                }
                if n>0{rel.save_table(&t)?;}Ok(())
            });return self.fail(result);
        }
        self.with_table(name, |tx,schema,cat| {
            let targets=foreign_keys::targets(tx.db,cat,schema)?;
            let mut memo=foreign_keys::ReferenceMemo::new();
            for entry in entries {
                let (id,change)=entry?;
                // Use the private staged root, not the committed catalog or
                // an old snapshot: multiple updates to one row are sequential.
                let old=tx.get(id)?.ok_or(Error::NotFound)?;
                let mut row=decode_checked_row(schema,id,&old)?;
                transform(&schema.schema,&mut row,change)?;
                if row.id!=id { return Err(Error::Invalid("primary ID cannot be updated")); }
                let bytes=encode_checked_row(schema,&row.values,tx.db.relational_compression)?;
                memo.enforce(tx.db,&targets,&row.values)?;
                tx.put(id,&bytes)?;
                affected()?;
            }
            Ok(())
        })
    }
    pub fn delete(&mut self, name: &str, id: u64) -> Result<bool> {
        let result=(||{let t=self.find(name)?;let m=self.tx.m;
        if !self.tx.db.contains_at(table_meta(m,&t),id)?{return Ok(false);}
        foreign_keys::restrict(self.tx.db,m,t.id,id)?;
        if t.indexes.is_empty(){self.with_table(name,|tx,_,_|tx.delete(id))}
        else{self.indexed_change(name,id,None,Change::Delete)}})();self.fail(result)
    }
    /// Sequential point deletes from the same table in one transaction.
    /// Each ID emits an affected count (including repeated/missing IDs).
    /// Other table roots are immutable during the run, and self-FKs are prohibited.
    pub(crate) fn delete_many_mapped(
        &mut self,name:&str,ids:impl IntoIterator<Item=Result<u64>>,
        mut affected:impl FnMut(bool)->Result<()>,
    )->Result<()>{
        self.ensure()?;
        let result=(||{
            let mut t=self.find(name)?;
            if !t.indexes.is_empty(){
                return self.with_private_index_run(|rel|{
                    let mut changed=false;
                    for id in ids{
                        let id=id?;let old=rel.read_batch_row(&t,id)?;
                        if old.is_none(){affected(false)?;continue;}
                        foreign_keys::restrict(rel.tx.db,rel.tx.m,t.id,id)?;
                        rel.indexed_change_resolved(&mut t,id,None,old,Change::Delete)?;
                        changed=true;affected(true)?;
                    }
                    if changed{rel.save_table(&t)?;}Ok(())
                });
            }
            let cat=self.tx.m;self.tx.m=table_meta(cat,&t);
            let changed=self.tx.with_rel_reuse_role(crate::RelReuseRole::Plain,|tx|{
                let mut changed=false;
                for id in ids{
                    let id=id?;
                    if tx.get(id)?.is_none(){affected(false)?;continue;}
                    foreign_keys::restrict(tx.db,cat,t.id,id)?;
                    if !tx.delete(id)?{return Err(Error::Corrupt("table delete missing"));}
                    changed=true;affected(true)?;
                }
                tx.flush_staged()?;Ok(changed)
            })?;
            t.root=self.tx.m.root;t.rows=self.tx.m.count;
            self.tx.m=Meta{pages:self.tx.m.pages,..cat};
            if changed{self.save_table(&t)?;}Ok(())
        })();self.fail(result)
    }
    pub fn get(&mut self, name: &str, id: u64) -> Result<Option<Row>> {
        let t = self.find(name)?;
        self.get_resolved(&t,id)
    }
    /// Internal SQL point lookup with the already resolved descriptor from
    /// the same read operation in this transaction. No user-supplied plan,
    /// and callers must not mutate between table() and this operation.
    pub(crate) fn get_resolved(&mut self,t:&TableInfo,id:u64)->Result<Option<Row>>{
        self.ensure()?;
        let m=table_meta(self.tx.m,t);
        self.tx.db.get_at(m,id)?.map(|b|decode_checked_row(t,id,&b)).transpose()
    }
    pub fn table(&mut self, name: &str) -> Result<TableInfo> {
        self.find(name)
    }
    /// Stream descriptors in persistent table-ID order from this transaction.
    pub fn list_tables(&mut self,mut f:impl FnMut(&TableInfo)->Result<bool>)->Result<()>{
        self.ensure()?;self.tx.flush_staged()?;let m=self.tx.m;
        if m.root!=0{self.tx.db.walk(m.root,m.pages,0,1,u64::MAX,&mut |id,raw|f(&cat_decode(id,raw,m.root,m.pages)?))?;}Ok(())
    }
    /// Committed physical statistics; intentionally not an estimate of uncommitted writes.
    pub fn committed_stats(&self)->Result<crate::Stats>{
        self.ensure()?;let mut stats=self.tx.db.stats()?;
        stats.record_count=stats.record_count.checked_sub(u64::from(*self.history_present)).ok_or(Error::Corrupt("catalog count"))?;Ok(stats)
    }
    /// Scan one grouping column while validating the entire row encoding.
    /// CHECK-constrained tables use the full checked decode.
    pub(crate) fn scan_group_value(&mut self,t:&TableInfo,column:usize,mut f:impl FnMut(Value)->Result<bool>)->Result<()>{
        self.ensure()?;
        if column>=t.schema.columns.len(){return Err(Error::Invalid("group column index"));}
        let m=table_meta(self.tx.m,t);
        if m.root!=0{self.tx.db.walk(m.root,m.pages,0,0,u64::MAX,&mut|id,raw|{
            if t.auto_high_water.is_some_and(|high|id>high){return Err(Error::Corrupt("stored row exceeds auto ID high-water"));}
            if t.constraints==TableConstraints::default()&&raw.starts_with(packed_row::MAGIC){
                return f(packed_row::decode_column(&t.schema,raw,column)?);
            }
            let mut row=if t.constraints==TableConstraints::default(){decode_row_selection(&t.schema,id,raw,Some(column))?}
                else{let mut r=decode_checked_row(t,id,raw)?;r.values=vec![r.values.swap_remove(column)];r};
            f(row.values.pop().ok_or(Error::Corrupt("missing group value"))?)
        })?;}
        Ok(())
    }
    pub fn scan(
        &mut self,
        name: &str,
        lo: u64,
        hi: u64,
        mut f: impl FnMut(Row) -> Result<bool>,
    ) -> Result<()> {
        let t = self.find(name)?;
        let m = table_meta(self.tx.m, &t);
        if lo <= hi && m.root != 0 {
            self.tx.db.walk(m.root, m.pages, 0, lo, hi, &mut |k, v| {
                f(decode_checked_row(&t, k, v)?)
            })?;
        }
        Ok(())
    }
    /// A bounded named savepoint inside this transaction. Materialize staged
    /// COW pages so the saved catalog and all referenced roots are immutable.
    /// No committed header is updated. Duplicate names shadow earlier ones.
    pub fn savepoint(&mut self,name:&str)->Result<()>{
        self.ensure()?;let name=ident(name)?;
        if self.savepoints.len()>=64{return Err(Error::Invalid("savepoint count exceeds 64"));}
        if let Err(e)=self.tx.flush_staged(){self.failed=true;return Err(e);}
        self.savepoints.push((name,self.tx.m,self.pending_history));Ok(())
    }
    /// Restore the named checkpoint, retaining it and discarding younger
    /// checkpoints. Never rewrites committed pages; a later append may reuse
    /// uncommitted page IDs with fresh AEAD nonces. After any engine error a
    /// full rollback is required, rather than attempting to revive the tx.
    pub fn rollback_to_savepoint(&mut self,name:&str)->Result<()>{
        self.ensure()?;let name=ident(name)?;
        let index=self.savepoints.iter().rposition(|s|s.0==name).ok_or(Error::Invalid("unknown savepoint"))?;
        let (_,meta,history)=&self.savepoints[index];
        self.tx.m=*meta;self.tx.staged.clear();self.tx.next_virtual=crate::VIRTUAL_ID;
        self.pending_history=*history;self.savepoints.truncate(index+1);Ok(())
    }
    /// Release the named checkpoint and all nested checkpoints.
    pub fn release_savepoint(&mut self,name:&str)->Result<()>{
        self.ensure()?;let name=ident(name)?;
        let index=self.savepoints.iter().rposition(|s|s.0==name).ok_or(Error::Invalid("unknown savepoint"))?;
        self.savepoints.truncate(index);Ok(())
    }
    pub fn rollback(self) {
        self.tx.rollback()
    }
    pub fn commit(self) -> Result<()> {
        self.ensure()?;
        if let Some(path)=self.journal_path{self.tx.commit_journal(path)?;}else{self.tx.commit()?;}
        *self.history_present=self.pending_history;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn retained_snapshot_write_paths_cannot_modify_newer_file(){
        let d=tempfile::tempdir().unwrap();let path=d.path().join("snapshot-guard.atomdb");
        let mut db=RelDb::create_encrypted(&path,4096,b"snapshot guard fixture",None).unwrap();
        crate::sql::execute_script(&mut db,"CREATE TABLE t(id UNSIGNED PRIMARY KEY,v TEXT); INSERT INTO t VALUES(1,'old')", |_|Ok(())).unwrap();
        let old=db.db.m;
        crate::sql::execute_script(&mut db,"UPDATE t SET v='new' WHERE id=1", |_|Ok(())).unwrap();
        drop(db); // Windows exclusive locks also protect against external raw reads.
        let before=std::fs::read(&path).unwrap();
        let mut db=RelDb::open_encrypted(&path,b"snapshot guard fixture",None).unwrap();
        let mut reader=db.snapshot_read_transaction(old).unwrap();
        assert_eq!(reader.get("t",1).unwrap().unwrap().values,vec![Value::Text("old".into())]);
        assert!(reader.insert("t",Row{id:2,values:vec![Value::Text("x".repeat(10000))]}).is_err());
        assert!(reader.commit().is_err());
        assert_eq!(db.get("t",1).unwrap().unwrap().values,vec![Value::Text("new".into())]);
        assert!(db.get("t",2).unwrap().is_none());
        drop(db);assert_eq!(std::fs::read(&path).unwrap(),before);
    }
    #[test]
    fn auto_id_catalog_bounds_and_semantic_watermark_corruption(){
        let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("auto-corrupt.atomdb"),4096).unwrap();
        let mut tx=db.transaction().unwrap();tx.create_table_with_options("t",Schema{columns:vec![Column{name:"v".into(),data_type:Type::Unsigned,nullable:false}]},TableConstraints::default(),vec![],true).unwrap();
        tx.insert("t",Row{id:100,values:vec![Value::Unsigned(1)]}).unwrap();tx.commit().unwrap();
        let mut t=db.table("t").unwrap();let m=db.db.m;let bytes=cat_encode(&t).unwrap();assert!(bytes.starts_with(AUTO_ID_MAGIC));
        assert_eq!(cat_decode(t.id,&bytes,m.root,m.pages).unwrap(),t);
        for end in 0..bytes.len(){assert!(cat_decode(t.id,&bytes[..end],m.root,m.pages).is_err());}
        t.auto_high_water=Some(10);let mut tx=db.db.transaction().unwrap();
        tx.put(t.id,&cat_encode(&t).unwrap()).unwrap();tx.commit().unwrap();
        assert!(matches!(db.check(),Err(Error::Corrupt(_))));
        assert!(matches!(db.table("t"),Err(Error::Corrupt(_))));
        let mut tx=db.transaction().unwrap();assert!(tx.insert_auto("t",vec![Some(Value::Unsigned(2))]).is_err());assert!(tx.commit().is_err());
    }
    #[test]
    fn decimal_hash_collision_and_canonical_duplicate(){
        let mut seen=std::collections::BTreeMap::new();let mut pair=None;
        for i in 1..1024i128{
            let v=Value::Decimal(Decimal::new(i*10+1,2).unwrap());let hash=tuple_hash(std::iter::once(&v)).unwrap().unwrap();
            if let Some(old)=seen.insert(hash,v.clone()){pair=Some((old,v));break;}
        }
        let (a,b)=pair.unwrap();assert_ne!(a,b);
        let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("decimal-collision.atomdb"),4096).unwrap();
        let mut tx=db.transaction().unwrap();tx.create_table("t",Schema{columns:vec![Column{name:"d".into(),data_type:Type::Decimal,nullable:false}]}).unwrap();
        tx.insert("t",Row{id:1,values:vec![a.clone()]}).unwrap();tx.insert("t",Row{id:2,values:vec![b.clone()]}).unwrap();tx.create_unique_index("ix","t","d").unwrap();tx.commit().unwrap();
        assert_eq!(db.lookup_unique("t","d",&a).unwrap().unwrap().id,1);assert_eq!(db.lookup_unique("t","d",&b).unwrap().unwrap().id,2);
        let Value::Decimal(a_dec)=a else{unreachable!()};let equal=Value::Decimal(Decimal::new(a_dec.coefficient()*10,a_dec.scale()+1).unwrap());
        let mut tx=db.transaction().unwrap();assert!(tx.insert("t",Row{id:3,values:vec![equal]}).is_err());assert!(tx.commit().is_err());assert_eq!(db.check().unwrap(),(1,2));
    }
    #[test]
    fn uuid_hash_collision_preserves_exact_unique_values(){
        let mut seen=std::collections::BTreeMap::new();let mut pair=None;
        for i in 0..1024u128{
            let v=Value::Uuid(i.to_be_bytes());let hash=tuple_hash(std::iter::once(&v)).unwrap().unwrap();
            if let Some(old)=seen.insert(hash,v.clone()){pair=Some((old,v));break;}
        }
        let (a,b)=pair.unwrap();assert_ne!(a,b);
        let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("uuid-collision.atomdb"),4096).unwrap();
        let mut tx=db.transaction().unwrap();tx.create_table("t",Schema{columns:vec![Column{name:"u".into(),data_type:Type::Uuid,nullable:false}]}).unwrap();
        tx.insert("t",Row{id:1,values:vec![a.clone()]}).unwrap();tx.insert("t",Row{id:2,values:vec![b.clone()]}).unwrap();tx.create_unique_index("ix","t","u").unwrap();tx.commit().unwrap();
        assert_eq!(db.lookup_unique("t","u",&a).unwrap().unwrap().id,1);assert_eq!(db.lookup_unique("t","u",&b).unwrap().unwrap().id,2);
        let mut tx=db.transaction().unwrap();assert!(tx.insert("t",Row{id:3,values:vec![a.clone()]}).is_err());assert!(tx.commit().is_err());assert_eq!(db.check().unwrap(),(1,2));
    }
    #[test]
    fn mandatory_compression_marker_strict_and_plain_rejected(){
        let marker=CatalogHistory{compression:true,..CatalogHistory::default()};
        let m=marker.encode().unwrap();assert_eq!(&m[..8],PQ_COMPRESSED_HISTORY_MAGIC);assert_eq!(CatalogHistory::decode(&m).unwrap(),marker);
        for i in 0..m.len(){assert!(CatalogHistory::decode(&m[..i]).is_err());}
        let mut invalid=m.clone();invalid[7]=b'9';assert!(CatalogHistory::decode(&invalid).is_err());
        let mut invalid=m.clone();invalid[8]=1;assert!(CatalogHistory::decode(&invalid).is_err());
        let mut invalid=m.clone();invalid[16]=1;assert!(CatalogHistory::decode(&invalid).is_err());
        let tmp=tempfile::tempdir().unwrap();let path=tmp.path().join("plain");
        let mut db=Db::create_mode(&path,4096,REL_VERSION).unwrap();let mut tx=db.transaction().unwrap();tx.put(0,&m).unwrap();tx.commit().unwrap();drop(db);
        assert!(RelDb::open(&path).is_err());
    }
    #[test]
    fn catalog_history_encoding_corruption_and_retired_cap_fail_closed(){
        let hist=CatalogHistory{retired_max_id:9,names:vec!["a".into(),"old".into()],compression:false};
        let bytes=hist.encode().unwrap();assert_eq!(CatalogHistory::decode(&bytes).unwrap(),hist);
        for i in 0..bytes.len(){assert!(CatalogHistory::decode(&bytes[..i]).is_err());}
        let mut bad=hist.clone();bad.names=vec!["x".into(),"x".into()];assert!(bad.encode().is_err());
        bad.names=vec!["UPPER".into()];assert!(bad.encode().is_err());
        bad=hist.clone();bad.retired_max_id=0;assert!(bad.encode().is_err());
        let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("hist.atomdb"),4096).unwrap();
        let schema=Schema{columns:vec![Column{name:"v".into(),data_type:Type::Text,nullable:true}]};
        let mut tx=db.transaction().unwrap();tx.create_table("active",schema).unwrap();tx.commit().unwrap();
        let history=CatalogHistory{retired_max_id:100_000,names:(0..MAX_CATALOG_RETIRED).map(|i|format!("old_{i:06}")).collect(),compression:false};
        let mut tx=db.db.transaction().unwrap();tx.put(0,&history.encode().unwrap()).unwrap();tx.commit().unwrap();db.history_present=true;
        assert_eq!(db.check().unwrap(),(1,0));let generation=db.stats().unwrap().generation;
        let mut tx=db.transaction().unwrap();assert!(tx.drop_table("active").is_err());assert!(tx.commit().is_err());assert_eq!(db.stats().unwrap().generation,generation);assert_eq!(db.check().unwrap(),(1,0));
        let mut corrupt=hist;corrupt.names=vec!["active".into()];
        let mut tx=db.db.transaction().unwrap();tx.put(0,&corrupt.encode().unwrap()).unwrap();tx.commit().unwrap();
        assert!(matches!(db.check(),Err(Error::Corrupt(_))));
    }
    #[test]
    fn retired_name_descriptor_and_global_collision_fail_closed(){
        let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("retired.atomdb"),4096).unwrap();
        let schema=Schema{columns:vec![Column{name:"v".into(),data_type:Type::Text,nullable:true}]};
        let mut tx=db.transaction().unwrap();tx.create_table("a",schema.clone()).unwrap();tx.create_table("b",schema).unwrap();tx.rename_table("a","new_a").unwrap();tx.commit().unwrap();
        let mut t=db.table("new_a").unwrap();let m=db.db.m;let bytes=cat_encode(&t).unwrap();
        assert!(bytes.starts_with(RENAME_MAGIC));assert_eq!(cat_decode(t.id,&bytes,m.root,m.pages).unwrap(),t);
        for end in 0..bytes.len(){assert!(cat_decode(t.id,&bytes[..end],m.root,m.pages).is_err());}
        let mut invalid=t.clone();invalid.retired_names=vec!["a".into(),"a".into()];assert!(cat_encode(&invalid).is_err());
        invalid.retired_names=vec!["new_a".into()];assert!(cat_encode(&invalid).is_err());
        t.retired_names=vec!["b".into()];
        let mut tx=db.db.transaction().unwrap();tx.put(t.id,&cat_encode(&t).unwrap()).unwrap();tx.commit().unwrap();
        assert!(matches!(db.check(),Err(Error::Corrupt(_))));
    }
    use super::*;
    #[test]
    fn rejects_malformed_catalog_and_typed_rows() {
        let schema = Schema {
            columns: vec![Column {
                name: "text".into(),
                data_type: Type::Text,
                nullable: false,
            }],
        };
        let t = TableInfo {
            id: 1,
            name: "t".into(),
            schema: schema.clone(),
            rows: 1,
            indexes: Vec::new(),
            constraints:TableConstraints::default(),foreign_keys:vec![],referenced_by:vec![],retired_names:vec![],auto_high_water:None,
            root: 2,
        };
        let b = cat_encode(&t).unwrap();
        assert!(cat_decode(1, &b, 3, 3).is_ok());
        assert!(cat_decode(1, &b, 2, 3).is_err());
        let p = encode_row(&schema, &[Value::Text("မြန်မာ".into())]).unwrap();
        assert_eq!(
            decode_row(&schema, 9, &p).unwrap().values,
            vec![Value::Text("မြန်မာ".into())]
        );
        for n in 0..p.len() {
            assert!(decode_row(&schema, 9, &p[..n]).is_err());
        }
        let mut p = p;
        p.push(0);
        assert!(decode_row(&schema, 9, &p).is_err());
        assert!(encode_row(&schema, &[Value::Null]).is_err());
    }
    #[test]
    fn semantic_unique_index_corruption_detected_even_with_valid_page_checksums(){
        let dir=tempfile::tempdir().unwrap();
        let path=dir.path().join("semantic.atomdb");
        let mut db=RelDb::create(&path,4096).unwrap();
        let mut tx=db.transaction().unwrap();
        tx.create_table("t",Schema{columns:vec![Column{name:"number".into(),data_type:Type::Unsigned,nullable:false}]}).unwrap();
        tx.insert("t",Row{id:1,values:vec![Value::Unsigned(30)]}).unwrap();
        tx.create_unique_index("ix","t","number").unwrap();tx.commit().unwrap();
        let mut table=db.table("t").unwrap();
        // Test-only deliberate corruption with valid COW page CRC: redirect index
        // entry to a nonexistent row, then commit a structurally valid catalog.
        let mut tx=db.db.transaction().unwrap();
        let cat=tx.m;
        tx.m=index_meta(cat,&table.indexes[0]);
        tx.put(30,&99u64.to_le_bytes()).unwrap();tx.flush_staged().unwrap();
        table.indexes[0].root=tx.m.root;table.indexes[0].entries=tx.m.count;
        tx.m=Meta{pages:tx.m.pages,..cat};
        tx.put(table.id,&cat_encode(&table).unwrap()).unwrap();tx.commit().unwrap();
        assert!(matches!(db.check(),Err(Error::Corrupt(_))));
        assert!(matches!(db.lookup_unique("t","number",&Value::Unsigned(30)),Err(Error::Corrupt(_))));
    }
    #[test]
    fn forced_fulltext_collision_exact_membership_same_hash_update_and_corruption(){
        let mut map=std::collections::BTreeMap::<u64,Vec<String>>::new();
        let (a,b,c)=(0..5000).find_map(|n|{
            let word=format!("word{n}");let values=map.entry(crate::fulltext::hash(&word)).or_default();values.push(word);
            if values.len()==3{Some((values[0].clone(),values[1].clone(),values[2].clone()))}else{None}
        }).unwrap();
        let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("ft.atomdb"),4096).unwrap();
        let mut tx=db.transaction().unwrap();tx.create_table("t",Schema{columns:vec![Column{name:"body".into(),data_type:Type::Text,nullable:true}]}).unwrap();
        tx.insert("t",Row{id:1,values:vec![Value::Text(format!("{a} {b}"))]}).unwrap();tx.insert("t",Row{id:2,values:vec![Value::Text(b.clone())]}).unwrap();
        tx.create_fulltext_index("ix","t","body").unwrap();tx.commit().unwrap();
        let t=db.table("t").unwrap();assert_eq!(t.indexes[0].entries,2);assert_eq!(t.indexes[0].distinct_values,1);
        let lookup=|db:&mut RelDb,q:&str|{let mut ids=vec![];db.scan_fulltext_match("t","body",q,|r|{ids.push(r.id);Ok(true)}).unwrap();ids};
        assert_eq!(lookup(&mut db,&a),vec![1]);assert_eq!(lookup(&mut db,&b),vec![1,2]);assert!(lookup(&mut db,&c).is_empty());
        let mut tx=db.transaction().unwrap();tx.update("t",Row{id:1,values:vec![Value::Text(c.clone())]}).unwrap();tx.commit().unwrap();
        assert!(lookup(&mut db,&a).is_empty());assert_eq!(lookup(&mut db,&b),vec![2]);assert_eq!(lookup(&mut db,&c),vec![1]);assert_eq!(db.check().unwrap(),(1,2));
        let mut tx=db.transaction().unwrap();tx.delete("t",2).unwrap();tx.commit().unwrap();assert_eq!(lookup(&mut db,&c),vec![1]);assert!(lookup(&mut db,&b).is_empty());
        let mut table=db.table("t").unwrap();let m=db.db.m;let cat=cat_encode(&table).unwrap();assert_eq!(&cat[..8],FULLTEXT_CAT_MAGIC);
        let mut rng=crate::fuzz_regression::Rng(0x047a79009203772f);let mut accepted=0;
        for _ in 0..100_000{let b=crate::fuzz_regression::mutate(&mut rng,cat.clone(),true);if let Ok(t)=cat_decode(table.id,&b,m.root,m.pages){accepted+=1;assert_eq!(cat_decode(t.id,&cat_encode(&t).unwrap(),m.root,m.pages).unwrap(),t);}}
        assert!(accepted>0&&accepted<100_000);
        let key=crate::fulltext::hash(&c);let mut tx=db.db.transaction().unwrap();let cat=tx.m;tx.m=index_meta(cat,&table.indexes[0]);tx.put(key,&text_bucket_encode(TextBucket::Single(99))).unwrap();tx.flush_staged().unwrap();table.indexes[0].root=tx.m.root;tx.m=Meta{pages:tx.m.pages,..cat};tx.put(table.id,&cat_encode(&table).unwrap()).unwrap();tx.commit().unwrap();
        assert!(matches!(db.check(),Err(Error::Corrupt(_))));assert!(matches!(db.scan_fulltext_match("t","body",&c,|_|Ok(true)),Err(Error::Corrupt(_))));
    }
    #[test]
    fn covering_semantic_payload_corruption_and_descriptor_mutations_fail_closed(){
        let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("cover.atomdb"),4096).unwrap();
        let mut t=db.transaction().unwrap();t.create_table("t",Schema{columns:vec![Column{name:"n".into(),data_type:Type::Unsigned,nullable:false},Column{name:"word".into(),data_type:Type::Text,nullable:false}]}).unwrap();
        t.insert("t",Row{id:1,values:vec![Value::Unsigned(7),Value::Text("real".into())]}).unwrap();t.create_covering_index("ic","t","n",&["word".into()]).unwrap();t.commit().unwrap();
        let mut table=db.table("t").unwrap();let m=db.db.m;let catalog=cat_encode(&table).unwrap();assert_eq!(&catalog[..8],COVER_CAT_MAGIC);
        let mut rng=crate::fuzz_regression::Rng(0x8911ca0084a376df);let mut valid=0;
        for _ in 0..100_000{
            let b=crate::fuzz_regression::mutate(&mut rng,catalog.clone(),true);
            if let Ok(t)=cat_decode(table.id,&b,m.root,m.pages){valid+=1;assert_eq!(cat_decode(table.id,&cat_encode(&t).unwrap(),m.root,m.pages).unwrap(),t);}
        }
        assert!(valid>0&&valid<100_000);
        let fake=Row{id:1,values:vec![Value::Unsigned(7),Value::Text("forged".into())]};
        let bytes=cover_payload(&table,&table.indexes[0],&fake).unwrap();
        let mut tx=db.db.transaction().unwrap();let cat=tx.m;tx.m=index_meta(cat,&table.indexes[0]);tx.put(7,&bytes).unwrap();tx.flush_staged().unwrap();
        table.indexes[0].root=tx.m.root;tx.m=Meta{pages:tx.m.pages,..cat};tx.put(table.id,&cat_encode(&table).unwrap()).unwrap();tx.commit().unwrap();
        // A valid CRC is not authentication. Exact table-vs-index checker must reject.
        assert!(matches!(db.check(),Err(Error::Corrupt(_))));
        let mut malformed=table.clone();malformed.indexes[0].included=vec![0];assert!(cat_decode(table.id,&cat_encode(&malformed).unwrap(),db.db.m.root,db.db.m.pages).is_err());
        assert!(cover_decode(&table,&table.indexes[0],&bytes[..bytes.len()-1]).is_err());
    }
    #[test]
    fn partial_semantic_corruption_and_predicate_descriptor_bounds(){
        let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("p.atomdb"),4096).unwrap();
        let mut tx=db.transaction().unwrap();tx.create_table("t",Schema{columns:vec![Column{name:"n".into(),data_type:Type::Unsigned,nullable:false},Column{name:"active".into(),data_type:Type::Boolean,nullable:false}]}).unwrap();
        tx.insert("t",Row{id:1,values:vec![Value::Unsigned(7),Value::Boolean(true)]}).unwrap();tx.insert("t",Row{id:2,values:vec![Value::Unsigned(7),Value::Boolean(false)]}).unwrap();
        tx.create_partial_index("ix","t","n","active",Value::Boolean(true),true).unwrap();tx.commit().unwrap();
        let mut table=db.table("t").unwrap();let m=db.db.m;let catalog=cat_encode(&table).unwrap();assert_eq!(&catalog[..8],PARTIAL_CAT_MAGIC);
        let mut rng=crate::fuzz_regression::Rng(0x7137ad020702d9ef);let mut valid=0;
        for _ in 0..100_000{
            let b=crate::fuzz_regression::mutate(&mut rng,catalog.clone(),true);
            if let Ok(t)=cat_decode(table.id,&b,m.root,m.pages){valid+=1;assert_eq!(cat_decode(table.id,&cat_encode(&t).unwrap(),m.root,m.pages).unwrap(),t);}
        }
        assert!(valid>0&&valid<100_000);
        let mut tx=db.db.transaction().unwrap();let cat=tx.m;tx.m=index_meta(cat,&table.indexes[0]);tx.put(7,&2u64.to_le_bytes()).unwrap();tx.flush_staged().unwrap();
        table.indexes[0].root=tx.m.root;tx.m=Meta{pages:tx.m.pages,..cat};tx.put(table.id,&cat_encode(&table).unwrap()).unwrap();tx.commit().unwrap();
        assert!(matches!(db.check(),Err(Error::Corrupt(_))));
        assert!(matches!(db.scan_partial_eq("t","ix",&Value::Unsigned(7),|_|Ok(true)),Err(Error::Corrupt(_))));
    }
    #[test]
    fn composite_descriptor_and_semantic_bucket_corruption_rejected(){
        let d=tempfile::tempdir().unwrap();let p=d.path().join("semantic.atomdb");let mut db=RelDb::create(&p,4096).unwrap();
        let mut tx=db.transaction().unwrap();tx.create_table("t",Schema{columns:vec![Column{name:"a".into(),data_type:Type::Text,nullable:false},Column{name:"b".into(),data_type:Type::Unsigned,nullable:false}]}).unwrap();
        let values=vec![Value::Text("fixture".into()),Value::Unsigned(7)];tx.insert("t",Row{id:1,values:values.clone()}).unwrap();
        tx.create_composite_index("ix","t",&["a".into(),"b".into()],false).unwrap();tx.commit().unwrap();
        let mut table=db.table("t").unwrap();let m=db.db.m;
        let mut malformed=table.clone();malformed.indexes[0].columns=vec![0,0];
        assert!(cat_decode(table.id,&cat_encode(&malformed).unwrap(),m.root,m.pages).is_err());
        malformed.indexes[0].columns=vec![0,99];assert!(cat_decode(table.id,&cat_encode(&malformed).unwrap(),m.root,m.pages).is_err());
        let key=tuple_hash(values.iter()).unwrap().unwrap();let mut tx=db.db.transaction().unwrap();let cat=tx.m;
        tx.m=index_meta(cat,&table.indexes[0]);tx.put(key,&text_bucket_encode(TextBucket::Single(99))).unwrap();tx.flush_staged().unwrap();
        table.indexes[0].root=tx.m.root;tx.m=Meta{pages:tx.m.pages,..cat};tx.put(table.id,&cat_encode(&table).unwrap()).unwrap();tx.commit().unwrap();
        assert!(matches!(db.check(),Err(Error::Corrupt(_))));
        assert!(matches!(db.scan_composite_eq("t","ix",&values,|_|Ok(true)),Err(Error::Corrupt(_))));
    }
    #[test]
    fn forced_composite_hash_collision_exact_tuple_uniqueness_and_same_hash_update(){
        let mut seen=std::collections::BTreeMap::<u64,Vec<String>>::new();
        let (a,b,c)=(0..5000).find_map(|n|{
            let word=format!("မြန်မာ-{n}");let v=Value::Text(word.clone());let u=Value::Unsigned(7);
            let hash=tuple_hash([&v,&u].into_iter()).unwrap().unwrap();
            let g=seen.entry(hash).or_default();g.push(word);if g.len()==3{Some((g[0].clone(),g[1].clone(),g[2].clone()))}else{None}
        }).unwrap();
        let d=tempfile::tempdir().unwrap();let p=d.path().join("collision.atomdb");let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
        let schema=Schema{columns:vec![Column{name:"word".into(),data_type:Type::Text,nullable:false},Column{name:"n".into(),data_type:Type::Unsigned,nullable:false}]};
        let cols=vec!["word".into(),"n".into()];
        let row=|id,word:&str|Row{id,values:vec![Value::Text(word.into()),Value::Unsigned(7)]};
        let mut t=db.transaction().unwrap();t.create_table("u",schema.clone()).unwrap();t.create_table("n",schema).unwrap();
        t.insert("u",row(1,&a)).unwrap();t.insert("u",row(2,&b)).unwrap();
        t.insert("n",row(1,&a)).unwrap();t.insert("n",row(2,&b)).unwrap();t.insert("n",row(3,&a)).unwrap();
        t.create_composite_index("iu","u",&cols,true).unwrap();t.create_composite_index("in","n",&cols,false).unwrap();t.commit().unwrap();
        assert_eq!(db.table("u").unwrap().indexes[0].distinct_values,1);
        let mut ids=vec![];db.scan_composite_eq("n","in",&row(0,&a).values,|r|{ids.push(r.id);Ok(true)}).unwrap();assert_eq!(ids,vec![1,3]);
        let mut t=db.transaction().unwrap();assert!(t.update("u",row(2,&a)).is_err());assert!(t.commit().is_err());
        let mut t=db.transaction().unwrap();t.update("u",row(2,&c)).unwrap();t.commit().unwrap();
        let mut ids=vec![];db.scan_composite_eq("u","iu",&row(0,&c).values,|r|{ids.push(r.id);Ok(true)}).unwrap();assert_eq!(ids,vec![2]);
        assert_eq!(db.check().unwrap(),(2,5));
        let out=d.path().join("packed.atomdb");crate::compact::encrypted_relational(&mut db,&out,b"output",None).unwrap();
        let mut copy=RelDb::open_encrypted(&out,b"output",None).unwrap();assert_eq!(copy.check().unwrap(),(2,5));
        let mut ids=vec![];copy.scan_composite_eq("u","iu",&row(0,&b).values,|r|{ids.push(r.id);Ok(true)}).unwrap();assert!(ids.is_empty());
    }
    #[test]
    fn forced_text_hash_collision_preserves_exact_unique_and_nonunique_equality(){
        let mut seen=std::collections::BTreeMap::<u64,Vec<String>>::new();
        let (a,b,c)= (0..5000).find_map(|n|{
            let word=format!("မြန်မာ-{n}");let group=seen.entry(text_hash(&word)).or_default();group.push(word);
            if group.len()==3{Some((group[0].clone(),group[1].clone(),group[2].clone()))}else{None}
        }).expect("test-only 8-bit collision");
        assert_eq!(text_hash(&a),text_hash(&b));assert_eq!(text_hash(&b),text_hash(&c));assert_ne!(a,b);
        let dir=tempfile::tempdir().unwrap();let p=dir.path().join("collision.atomdb");let out=dir.path().join("packed.atomdb");
        let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
        let schema=Schema{columns:vec![Column{name:"word".into(),data_type:Type::Text,nullable:true}]};
        let mut tx=db.transaction().unwrap();
        tx.create_table("u",schema.clone()).unwrap();tx.create_table("n",schema).unwrap();
        for (id,word) in [(1,&a),(2,&b)]{tx.insert("u",Row{id,values:vec![Value::Text(word.clone())]}).unwrap();}
        for (id,word) in [(1,&a),(2,&b),(3,&a)]{tx.insert("n",Row{id,values:vec![Value::Text(word.clone())]}).unwrap();}
        tx.create_unique_index("iu","u","word").unwrap();tx.create_index("in","n","word").unwrap();tx.commit().unwrap();
        assert_eq!(db.check().unwrap(),(2,5));
        assert_eq!(db.table("u").unwrap().indexes[0].distinct_values,1);
        assert_eq!(db.lookup_unique("u","word",&Value::Text(a.clone())).unwrap().unwrap().id,1);
        assert_eq!(db.lookup_unique("u","word",&Value::Text(b.clone())).unwrap().unwrap().id,2);
        assert!(db.lookup_unique("u","word",&Value::Text(c.clone())).unwrap().is_none());
        let mut ids=Vec::new();db.scan_text_eq("n","word",&Value::Text(a.clone()),|r|{ids.push(r.id);Ok(true)}).unwrap();assert_eq!(ids,vec![1,3]);
        let mut tx=db.transaction().unwrap();
        assert!(tx.update("u",Row{id:2,values:vec![Value::Text(a.clone())]}).is_err());assert!(tx.commit().is_err());
        let mut tx=db.transaction().unwrap();
        tx.update("u",Row{id:2,values:vec![Value::Text(c.clone())]}).unwrap();
        tx.update("n",Row{id:2,values:vec![Value::Text(a.clone())]}).unwrap();tx.commit().unwrap();
        assert_eq!(db.lookup_unique("u","word",&Value::Text(c.clone())).unwrap().unwrap().id,2);
        assert!(db.lookup_unique("u","word",&Value::Text(b.clone())).unwrap().is_none());
        compact_collision(&mut db,&out);
        let mut copy=RelDb::open_encrypted(&out,b"output",None).unwrap();
        assert_eq!(copy.check().unwrap(),(2,5));
        assert_eq!(copy.lookup_unique("u","word",&Value::Text(c)).unwrap().unwrap().id,2);
        let mut ids=Vec::new();copy.scan_text_eq("n","word",&Value::Text(a),|r|{ids.push(r.id);Ok(true)}).unwrap();assert_eq!(ids,vec![1,2,3]);
        fn compact_collision(db:&mut RelDb,path:&Path){crate::compact::encrypted_relational(db,path,b"output",None).unwrap();}
    }
    #[test]
    fn malformed_small_posting_with_valid_page_crc_fails_closed(){
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("small-corrupt.atomdb");
        let mut db=RelDb::create(&path,4096).unwrap();let mut tx=db.transaction().unwrap();
        tx.create_table("t",Schema{columns:vec![Column{name:"n".into(),data_type:Type::Unsigned,nullable:false}]}).unwrap();
        for id in 1..=2{tx.insert("t",Row{id,values:vec![Value::Unsigned(5)]}).unwrap();}
        tx.create_index("ix","t","n").unwrap();tx.commit().unwrap();
        let mut t=db.table("t").unwrap();
        let mut invalid=vec![2];invalid.extend_from_slice(&1u64.to_le_bytes());invalid.extend_from_slice(&1u64.to_le_bytes());
        let mut tx=db.db.transaction().unwrap();let cat=tx.m;tx.m=index_meta(cat,&t.indexes[0]);
        tx.put(5,&invalid).unwrap();tx.flush_staged().unwrap();
        t.indexes[0].root=tx.m.root;tx.m=Meta{pages:tx.m.pages,..cat};tx.put(t.id,&cat_encode(&t).unwrap()).unwrap();tx.commit().unwrap();
        assert!(matches!(db.check(),Err(Error::Corrupt(_))));
        assert!(matches!(db.scan_posting_range("t","n",&Value::Unsigned(5),&Value::Unsigned(5),|_|Ok(true)),Err(Error::Corrupt(_))));
    }
    #[test]
    fn delta_hash_codec_exact_full_range_and_malformed_fail_closed(){
        let mut ids=(0..127).map(|x|x*10).collect::<Vec<u64>>();ids.push(u64::MAX);
        let TextBucket::Delta{count,len,bytes}=text_inline(&ids).unwrap().unwrap()else{panic!("expected delta");};
        assert_eq!(hash_delta_ids(count as usize,&bytes[..len as usize]).unwrap(),ids);
        for n in 0..len as usize{assert!(hash_delta_ids(count as usize,&bytes[..n]).is_err());}
        let mut bad=bytes[..len as usize].to_vec();bad.push(0);assert!(hash_delta_ids(count as usize,&bad).is_err());
        let mut bad=bytes[..len as usize].to_vec();bad[1]=0;assert!(hash_delta_ids(count as usize,&bad).is_err());
        let mut bad=vec![0x80,0];bad.extend_from_slice(&bytes[1..len as usize]);assert!(hash_delta_ids(count as usize,&bad).is_err());
        let sparse=(0..128).map(|x|x*(u64::MAX/128)).collect::<Vec<_>>();assert!(text_inline(&sparse).unwrap().is_none());
        assert!(text_inline(&(0..129).collect::<Vec<u64>>()).unwrap().is_none());
        assert!(text_inline(&[1,1]).is_err());
    }
    #[test]
    fn malformed_small_hash_posting_with_valid_page_crc_fails_closed(){
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("hash-corrupt.atomdb");
        let mut db=RelDb::create(&path,4096).unwrap();let mut tx=db.transaction().unwrap();
        tx.create_table("t",Schema{columns:vec![Column{name:"word".into(),data_type:Type::Text,nullable:false}]}).unwrap();
        for id in 1..=2{tx.insert("t",Row{id,values:vec![Value::Text("word".into())]}).unwrap();}
        tx.create_index("ix","t","word").unwrap();tx.commit().unwrap();
        let mut t=db.table("t").unwrap();let key=text_hash("word");
        let m=db.db.m;assert!(matches!(text_bucket_for(&mut db.db,m,&t.indexes[0],key).unwrap(),Some(TextBucket::Small{len:2,..})));
        let mut invalid=vec![2,2];invalid.extend_from_slice(&1u64.to_le_bytes());invalid.extend_from_slice(&1u64.to_le_bytes());
        let mut tx=db.db.transaction().unwrap();let cat=tx.m;tx.m=index_meta(cat,&t.indexes[0]);
        tx.put(key,&invalid).unwrap();tx.flush_staged().unwrap();
        t.indexes[0].root=tx.m.root;tx.m=Meta{pages:tx.m.pages,..cat};tx.put(t.id,&cat_encode(&t).unwrap()).unwrap();tx.commit().unwrap();
        assert!(matches!(db.check(),Err(Error::Corrupt(_))));
        assert!(matches!(db.scan_text_eq("t","word",&Value::Text("word".into()),|_|Ok(true)),Err(Error::Corrupt(_))));
    }
    #[test]
    fn malformed_posting_count_detected_with_valid_page_crc(){
        let dir=tempfile::tempdir().unwrap();let p=dir.path().join("posting.atomdb");
        let mut db=RelDb::create(&p,4096).unwrap();let mut tx=db.transaction().unwrap();
        tx.create_table("t",Schema{columns:vec![Column{name:"n".into(),data_type:Type::Unsigned,nullable:false}]}).unwrap();
        for id in 1..=9{tx.insert("t",Row{id,values:vec![Value::Unsigned(5)]}).unwrap();}
        tx.create_index("ix","t","n").unwrap();tx.commit().unwrap();
        let mut t=db.table("t").unwrap();let m=db.db.m;
        let mut posting=posting_for(&mut db.db,m,&t.indexes[0],5).unwrap().unwrap();posting.count=1;
        let mut tx=db.db.transaction().unwrap();let cat=tx.m;tx.m=index_meta(cat,&t.indexes[0]);
        tx.put(5,&posting_encode(posting)).unwrap();tx.flush_staged().unwrap();
        t.indexes[0].root=tx.m.root;tx.m=Meta{pages:tx.m.pages,..cat};tx.put(t.id,&cat_encode(&t).unwrap()).unwrap();tx.commit().unwrap();
        assert!(matches!(db.check(),Err(Error::Corrupt(_))));
        assert!(matches!(db.scan_posting_range("t","n",&Value::Unsigned(5),&Value::Unsigned(5),|_|Ok(true)),Err(Error::Corrupt(_))));
    }
    #[test]
    fn authenticated_posting_page_tampering_blocks_queries_and_compaction(){
        let dir=tempfile::tempdir().unwrap();let p=dir.path().join("posting.atomdb");let out=dir.path().join("no.atomdb");
        let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
        let mut tx=db.transaction().unwrap();
        tx.create_table("t",Schema{columns:vec![Column{name:"n".into(),data_type:Type::Unsigned,nullable:false}]}).unwrap();
        for id in 1..=9{tx.insert("t",Row{id,values:vec![Value::Unsigned(8)]}).unwrap();}
        tx.create_index("ix","t","n").unwrap();tx.commit().unwrap();
        let t=db.table("t").unwrap();let m=db.db.m;
        let root=posting_for(&mut db.db,m,&t.indexes[0],8).unwrap().unwrap().root;drop(db);
        let off=12368+(root as usize-1)*(4096+40)+24+100;
        let mut bytes=std::fs::read(&p).unwrap();bytes[off]^=1;std::fs::write(&p,&bytes).unwrap();
        let mut db=RelDb::open_encrypted(&p,b"fixture",None).unwrap();
        assert!(matches!(db.check(),Err(Error::Corrupt(_))));
        assert!(matches!(db.scan_posting_range("t","n",&Value::Unsigned(8),&Value::Unsigned(8),|_|Ok(true)),Err(Error::Corrupt(_))));
        assert!(crate::compact::encrypted_relational(&mut db,&out,b"new",None).is_err());assert!(!out.exists());
    }
    #[test]
    fn authenticated_secondary_page_corruption_blocks_index_use_and_compaction(){
        let dir=tempfile::tempdir().unwrap();let p=dir.path().join("encrypted-index.atomdb");let out=dir.path().join("no.atomdb");
        let mut db=RelDb::create_encrypted(&p,4096,b"fixture",None).unwrap();
        let mut tx=db.transaction().unwrap();
        tx.create_table("t",Schema{columns:vec![Column{name:"number".into(),data_type:Type::Unsigned,nullable:false}]}).unwrap();
        tx.insert("t",Row{id:1,values:vec![Value::Unsigned(30)]}).unwrap();
        tx.create_unique_index("ix","t","number").unwrap();tx.commit().unwrap();
        let root=db.table("t").unwrap().indexes[0].root;drop(db);
        let off=12368+(root as usize-1)*(4096+40)+24+100;
        let mut bytes=std::fs::read(&p).unwrap();bytes[off]^=1;std::fs::write(&p,&bytes).unwrap();
        let mut db=RelDb::open_encrypted(&p,b"fixture",None).unwrap();
        assert!(matches!(db.check(),Err(Error::Corrupt(_))));
        assert!(matches!(db.lookup_unique("t","number",&Value::Unsigned(30)),Err(Error::Corrupt(_))));
        assert!(crate::compact::encrypted_relational(&mut db,&out,b"new",None).is_err());
        assert!(!out.exists());
    }
}

/// Build a packed logical relational copy without retaining table row collections.
/// IDs, catalog schema and opaque validated row bytes are preserved exactly.
pub(crate) fn build_packed(source: &mut RelDb, destination: &mut RelDb) -> Result<(u64,u64)> {
    let compression=source.db.relational_compression;
    build_packed_with_compression(source,destination,compression)
}
pub(crate) fn build_packed_with_compression(source:&mut RelDb,destination:&mut RelDb,compression:bool)->Result<(u64,u64)>{
    let source_meta = source.db.m;
    if source.db.relational_compression&&!compression{return Err(Error::Invalid("compressed catalog downgrade not supported"));}
    let add_marker=compression&&!source.history_present;
    let marker=if add_marker{Some(Ok((0,CatalogHistory{compression:true,..CatalogHistory::default()}.encode()?)))}else{None};

    if compression&&!destination.db.file.pq_only(){return Err(Error::Invalid("compressed PQ compact destination must remain PQ-only"));}
    let mut ids = Vec::new();
    source.list_tables(|table| { ids.push(table.id); Ok(true) })?;
    let mut tx = destination.db.transaction()?;
    if tx.m.root != 0 || tx.m.count != 0 {
        return Err(Error::Invalid("relational compaction requires empty destination"));
    }
    let catalog = tx.m;
    let mut roots = Vec::with_capacity(ids.len());
    let mut total = 0u64;
    for id in ids {
        let bytes = source.db.get(id)?.ok_or(Error::Corrupt("missing source catalog record"))?;
        let table = cat_decode(id, &bytes, source_meta.root, source_meta.pages)?;
        // One independently packed empty tree; carry only the global page allocator forward.
        tx.m = Meta { pages: tx.m.pages, root: 0, count: 0, ..catalog };
        let count = tx.bulk_load_sorted(source.db.cursor_at(table_meta(source_meta, &table))?.map(|r|{
            let (id,raw)=r?;let row=decode_checked_row(&table,id,&raw)?;
            Ok((id,encode_checked_row(&table,&row.values,compression)?))
        }))?;
        if count != table.rows { return Err(Error::Corrupt("relational compaction row count mismatch")); }
        total = total.checked_add(count).ok_or(Error::Corrupt("relational compaction count overflow"))?;
        let table_root=tx.m.root;
        let mut index_roots=Vec::with_capacity(table.indexes.len());
        for i in &table.indexes {
            tx.m=Meta{pages:tx.m.pages,root:0,count:0,..catalog};
            if i.key_kind!=IndexKeyKind::Numeric{
                let mut builder=crate::PackedBuilder::new();
                let mut next=Some(0);let mut total=0u64;
                while let Some(start)=next{
                    let (items,following)=text_bucket_batch(&mut source.db,source_meta,i,start)?;
                    for (key,bucket) in items{
                        let new=match bucket{
                            inline if inline.count()<=HASH_DELTA_MAX_IDS as u64=>{
                                let ids=text_bounded_ids(&mut source.db,source_meta,inline)?;
                                if let Some(b)=text_inline(&ids)?{b}else{
                                    tx.m=Meta{pages:tx.m.pages,root:0,count:0,..catalog};
                                    let n=tx.bulk_load_sorted(ids.into_iter().map(|id|Ok((id,[0u8;0]))))?;
                                    TextBucket::Tree(Posting{root:tx.m.root,count:n})
                                }
                            },
                            TextBucket::Tree(p)=>{
                                tx.m=Meta{pages:tx.m.pages,root:0,count:0,..catalog};
                                let n=tx.bulk_load_sorted(source.db.cursor_at(posting_meta(source_meta,p))?)?;
                                if n!=p.count{return Err(Error::Corrupt("compacted text posting count mismatch"));}
                                TextBucket::Tree(Posting{root:tx.m.root,count:n})
                            }
                            _=>return Err(Error::Corrupt("hash posting bucket count")),
                        };
                        total=total.checked_add(new.count()).ok_or(Error::Corrupt("compacted text count overflow"))?;
                        builder.push(&mut tx,key,&text_bucket_encode(new))?;
                    }
                    next=following;
                }
                tx.m=Meta{pages:tx.m.pages,root:0,count:0,..catalog};
                let distinct=builder.finish(&mut tx)?;
                if distinct!=i.distinct_values||total!=i.entries{return Err(Error::Corrupt("compacted text index count mismatch"));}
                index_roots.push((tx.m.root,total,distinct));
            }else if i.unique {
                let n=tx.bulk_load_sorted(source.db.cursor_at(index_meta(source_meta,i))?)?;
                if n!=i.entries{return Err(Error::Corrupt("compacted index count mismatch"));}
                index_roots.push((tx.m.root,n,n));
            }else{
                let mut builder=crate::PackedBuilder::new();
                let mut next=Some(0);let mut total_postings=0u64;
                while let Some(start)=next{
                    let(items,following)=posting_batch(&mut source.db,source_meta,i,start,u64::MAX)?;
                    for (key,p) in items{
                        tx.m=Meta{pages:tx.m.pages,root:0,count:0,..catalog};
                        let n=p.count();
                        let new=if n<=INLINE_POSTING_MAX as u64{numeric_inline(&numeric_small_ids(&mut source.db,source_meta,p)?)?}else{
                            let NumericBucket::Tree(tree)=p else{return Err(Error::Corrupt("numeric posting shape"));};
                            let actual=tx.bulk_load_sorted(source.db.cursor_at(posting_meta(source_meta,tree))?)?;
                            if actual!=n{return Err(Error::Corrupt("compacted posting count mismatch"));}
                            NumericBucket::Tree(Posting{root:tx.m.root,count:n})
                        };
                        total_postings=total_postings.checked_add(n).ok_or(Error::Corrupt("compacted posting total overflow"))?;
                        builder.push(&mut tx,key,&numeric_bucket_encode(new))?;
                    }
                    next=following;
                }
                tx.m=Meta{pages:tx.m.pages,root:0,count:0,..catalog};
                let distinct=builder.finish(&mut tx)?;
                if distinct!=i.distinct_values||total_postings!=i.entries{return Err(Error::Corrupt("compacted posting index count mismatch"));}
                index_roots.push((tx.m.root,total_postings,distinct));
            }
        }
        roots.push((id,table_root,count,index_roots));
    }
    // Catalog catalog IDs and schemas come from the same source; only physical roots change.
    tx.m = Meta { pages: tx.m.pages, ..catalog };
    let mut mappings = roots.into_iter();
    let rows = source.db.cursor()?.map(|row| {
        let (id, bytes) = row?;
        if id==0{let mut history=CatalogHistory::decode(&bytes)?;history.compression=compression;return Ok((id,history.encode()?));}
        let (expected_id, root, count,index_roots) = mappings.next().ok_or(Error::Corrupt("missing compacted table root"))?;
        if id != expected_id { return Err(Error::Corrupt("compacted catalog order mismatch")); }
        let mut table = cat_decode(id, &bytes, source_meta.root, source_meta.pages)?;
        if table.rows != count { return Err(Error::Corrupt("compacted catalog count mismatch")); }
        table.root = root;
        if table.indexes.len()!=index_roots.len(){return Err(Error::Corrupt("compacted index descriptor mismatch"));}
        for (i,(r,n,distinct)) in table.indexes.iter_mut().zip(index_roots){
            if i.entries!=n||i.distinct_values!=distinct{return Err(Error::Corrupt("compacted index count mismatch"));}
            i.root=r;
        }
        Ok((id, cat_encode(&table)?))
    });
    let tables = tx.bulk_load_sorted(marker.into_iter().chain(rows))?;
    if tables != source_meta.count.checked_add(u64::from(add_marker)).ok_or(Error::Corrupt("catalog count overflow"))? || mappings.next().is_some() {
        return Err(Error::Corrupt("compacted catalog length mismatch"));
    }
    tx.commit()?;
    destination.history_present=source.history_present||add_marker;
    destination.db.relational_compression=compression;
    let logical=tables.checked_sub(u64::from(destination.history_present)).ok_or(Error::Corrupt("catalog count"))?;
    Ok((logical,total))
}

/// Compare exactly the visible logical catalog and every raw encoded row.
/// The physical roots necessarily differ in a compacted copy.
pub(crate) fn compare_packed(source: &mut RelDb, destination: &mut RelDb) -> Result<()> {
    compare_packed_with_compression(source,destination,false)
}
pub(crate) fn compare_packed_with_compression(source:&mut RelDb,destination:&mut RelDb,allow_upgrade:bool)->Result<()>{
    let source_meta = source.db.m;
    let dest_meta = destination.db.m;
    if allow_upgrade{
        if !destination.db.relational_compression||!destination.db.file.pq_only(){return Err(Error::Corrupt("missing migrated PQ compression capability"));}
        let mut a=read_history(&mut source.db,source_meta)?.unwrap_or_default();
        let b=read_history(&mut destination.db,dest_meta)?.ok_or(Error::Corrupt("missing migrated capability"))?;
        a.compression=true;
        if a!=b||source_meta.count.checked_sub(u64::from(source.history_present))!=dest_meta.count.checked_sub(u64::from(destination.history_present)){return Err(Error::Corrupt("migrated catalog history/count mismatch"));}
    }else if source_meta.count != dest_meta.count || source.db.get_at(source_meta,0)?!=destination.db.get_at(dest_meta,0)? { return Err(Error::Corrupt("compacted catalog history/count mismatch")); }
    let mut ids = Vec::new();
    source.list_tables(|table| { ids.push(table.id); Ok(true) })?;
    let mut dest_ids = Vec::new();
    destination.list_tables(|table| { dest_ids.push(table.id); Ok(true) })?;
    if ids != dest_ids { return Err(Error::Corrupt("compacted table IDs mismatch")); }
    for id in ids {
        let a = source.db.get(id)?.ok_or(Error::Corrupt("missing source catalog record"))?;
        let b = destination.db.get(id)?.ok_or(Error::Corrupt("missing destination catalog record"))?;
        let a = cat_decode(id, &a, source_meta.root, source_meta.pages)?;
        let b = cat_decode(id, &b, dest_meta.root, dest_meta.pages)?;
        if a.id != b.id || a.name != b.name || a.schema != b.schema || a.constraints!=b.constraints || a.foreign_keys!=b.foreign_keys || a.referenced_by!=b.referenced_by || a.retired_names!=b.retired_names || a.auto_high_water!=b.auto_high_water || a.rows != b.rows {
            return Err(Error::Corrupt("compacted table schema or identity mismatch"));
        }
        // Canonical legacy serialization preserves exact bits (including
        // -0.0) while allowing physical packed/legacy row representations.
        let mut ac=source.db.cursor_at(table_meta(source_meta,&a))?;
        let mut bc=destination.db.cursor_at(table_meta(dest_meta,&b))?;
        loop{match(ac.next().transpose()?,bc.next().transpose()?){
            (None,None)=>break,
            (Some((x,rawx)),Some((y,rawy))) if x==y=>{
                let xrow=decode_checked_row(&a,x,&rawx)?;let yrow=decode_checked_row(&b,y,&rawy)?;
                if encode_row(&a.schema,&xrow.values)?!=encode_row(&b.schema,&yrow.values)?{return Err(Error::Corrupt("compacted logical row mismatch"));}
            }
            _=>return Err(Error::Corrupt("compacted row IDs/count mismatch"))
        }}
        if a.indexes.len()!=b.indexes.len(){return Err(Error::Corrupt("compacted index count mismatch"));}
        for (x,y) in a.indexes.iter().zip(&b.indexes){
            if x.name!=y.name||x.column!=y.column||x.columns!=y.columns||x.predicate!=y.predicate||x.included!=y.included||x.entries!=y.entries||x.unique!=y.unique||x.distinct_values!=y.distinct_values||x.key_kind!=y.key_kind{return Err(Error::Corrupt("compacted index descriptor mismatch"));}
            if x.key_kind!=IndexKeyKind::Numeric{
                let mut next=Some(0);
                while let Some(start)=next{
                    let (xs,xnext)=text_bucket_batch(&mut source.db,source_meta,x,start)?;
                    let (ys,ynext)=text_bucket_batch(&mut destination.db,dest_meta,y,start)?;
                    if xs.len()!=ys.len()||xnext!=ynext{return Err(Error::Corrupt("compacted text bucket stream mismatch"));}
                    for ((kx,px),(ky,py)) in xs.into_iter().zip(ys){
                        if kx!=ky{return Err(Error::Corrupt("compacted text bucket key mismatch"));}
                        if px.count()!=py.count(){return Err(Error::Corrupt("compacted hash posting count mismatch"));}
                        if px.count()<=HASH_DELTA_MAX_IDS as u64{
                            if text_bounded_ids(&mut source.db,source_meta,px)?!=text_bounded_ids(&mut destination.db,dest_meta,py)?{return Err(Error::Corrupt("compacted inline hash posting mismatch"));}
                        }else{
                            let (TextBucket::Tree(a),TextBucket::Tree(b))=(px,py)else{return Err(Error::Corrupt("hash posting shape"));};
                            crate::compact::compare_cursors(source.db.cursor_at(posting_meta(source_meta,a))?,destination.db.cursor_at(posting_meta(dest_meta,b))?)?;
                        }
                    }
                    next=xnext;
                }
            }else if x.unique{
                crate::compact::compare_cursors(source.db.cursor_at(index_meta(source_meta,x))?,destination.db.cursor_at(index_meta(dest_meta,y))?)?;
            }else{
                let mut next=Some(0);
                while let Some(start)=next{
                    let(xs,xnext)=posting_batch(&mut source.db,source_meta,x,start,u64::MAX)?;
                    let(ys,ynext)=posting_batch(&mut destination.db,dest_meta,y,start,u64::MAX)?;
                    if xs.len()!=ys.len()||xnext!=ynext{return Err(Error::Corrupt("compacted posting stream length mismatch"));}
                    for ((kx,px),(ky,py)) in xs.into_iter().zip(ys){
                        if kx!=ky||px.count()!=py.count(){return Err(Error::Corrupt("compacted posting descriptor mismatch"));}
                        if px.count()<=INLINE_POSTING_MAX as u64{
                            if numeric_small_ids(&mut source.db,source_meta,px)?!=numeric_small_ids(&mut destination.db,dest_meta,py)?{return Err(Error::Corrupt("compacted inline posting mismatch"));}
                        }else{
                            let (NumericBucket::Tree(a),NumericBucket::Tree(b))=(px,py)else{return Err(Error::Corrupt("numeric posting shape"));};
                            crate::compact::compare_cursors(source.db.cursor_at(posting_meta(source_meta,a))?,destination.db.cursor_at(posting_meta(dest_meta,b))?)?;
                        }
                    }
                    next=xnext;
                }
            }
        }
    }
    Ok(())
}

/// Catalog descriptors are the only source of semantic table and index roots.
pub(crate) fn space_catalog(id:u64,raw:&[u8],m:Meta)->Result<Option<(u64,u64,Vec<(u64,IndexInfo)>)>>{
    if id==0{CatalogHistory::decode(raw)?;return Ok(None);}
    let t=cat_decode(id,raw,m.root,m.pages)?;
    Ok(Some((t.root,t.rows,t.indexes.into_iter().map(|i|(i.root,i)).collect())))
}
/// Only nonunique numeric/hash posting descriptors reference child trees.
pub(crate) fn space_posting(raw:&[u8],m:Meta,i:&IndexInfo)->Result<Option<(u64,u64)>>{
    if i.key_kind==IndexKeyKind::Numeric {
        if i.unique{return Ok(None);}
        return Ok(match numeric_bucket_decode(raw,m,i)?{NumericBucket::Tree(p)=>Some((p.root,p.count)),_=>None});
    }
    Ok(match text_bucket_decode(raw,m,i)?{TextBucket::Tree(p)=>Some((p.root,p.count)),_=>None})
}
pub(crate) fn reuse_semantic_floor(db:&mut Db,m:Meta,page:&crate::Page,role:crate::RelReuseRole)->Result<u64>{
    use crate::RelReuseRole::*;
    let crate::Page::Leaf(entries)=page else{return Ok(0);};
    let mut floor=0u64;
    let future_root=m.pages.checked_add(1).ok_or(Error::Invalid("catalog/index root overflow"))?;
    // Descriptor decoding uses a synthetic upper fence only for allocation.
    // Persisted descriptors are still fully checked against actual roots.
    let parent=IndexInfo{name:String::new(),column:0,columns:vec![],predicate:None,included:vec![],entries:u64::MAX,distinct_values:u64::MAX,unique:false,
        key_kind:if role==NumericPosting{IndexKeyKind::Numeric}else{IndexKeyKind::TextHash},root:future_root};
    for e in entries{
        match role{
            Catalog=>{
                let raw=db.read_value(&e.value,m.pages)?;
                if let Some((root,_,indexes))=space_catalog(e.key,&raw,Meta{root:future_root,..m})?{
                    floor=floor.max(root);
                    for (r,_) in indexes{floor=floor.max(r);}
                }
            }
            NumericPosting|HashPosting=>{
                let raw=db.read_value(&e.value,m.pages)?;
                if let Some((root,_))=space_posting(&raw,m,&parent)?{floor=floor.max(root);}
            }
            _=>{},
        }
    }
    Ok(floor)
}
fn index_meta(m:Meta,i:&UniqueIndex)->Meta{Meta{root:i.root,count:i.distinct_values,..m}}
fn numeric_key(value:&Value,ty:Type)->Result<Option<u64>>{
    match(value,ty){
        (Value::Null,_)=>Ok(None),
        (Value::Integer(x),Type::Integer)=>Ok(Some((*x as u64)^(1u64<<63))),
        (Value::Unsigned(x),Type::Unsigned)=>Ok(Some(*x)),
        (Value::Date(x),Type::Date)=>Ok(Some((i64::from(x.days())as u64)^(1u64<<63))),
        (Value::Time(x),Type::Time)=>Ok(Some(x.micros())),
        (Value::Timestamp(x),Type::Timestamp)=>Ok(Some((x.micros()as u64)^(1u64<<63))),
        _=>Err(Error::Invalid("unique numeric index value type")),
    }
}
fn index_key(value:&Value,ty:Type)->Result<Option<u64>>{
    if ty==Type::Text{
        return match value{Value::Null=>Ok(None),Value::Text(s)=>Ok(Some(text_hash(s))),_=>Err(Error::Invalid("text index value type"))};
    }
    numeric_key(value,ty)
}
fn row_key(t:&TableInfo,i:&IndexInfo,row:Option<&Row>)->Result<Option<u64>>{
    match row{
        None=>Ok(None),
        Some(r) if i.predicate.as_ref().is_some_and(|p|r.values[p.column as usize]!=p.value)=>Ok(None),
        Some(_) if i.key_kind==IndexKeyKind::FullTextHash=>Err(Error::Invalid("multi-token index requires full-text keys")),
        Some(r) if i.key_kind==IndexKeyKind::CompositeHash=>tuple_hash(i.columns.iter().map(|c|&r.values[*c as usize])),
        Some(r)=>index_key(&r.values[i.column as usize],t.schema.columns[i.column as usize].data_type)
    }
}
fn payload_id(bytes:&[u8])->Result<u64>{
    Ok(u64::from_le_bytes(bytes.try_into().map_err(|_|Error::Corrupt("unique index payload size"))?))
}
fn cover_schema(t:&TableInfo,i:&IndexInfo)->Result<Schema>{
    if i.included.is_empty()||i.included.len()>MAX_INCLUDE{return Err(Error::Corrupt("covering descriptor shape"));}
    let cols=i.included.iter().map(|c|t.schema.columns.get(*c as usize).cloned().ok_or(Error::Corrupt("covering column bounds"))).collect::<Result<Vec<_>>>()?;
    Ok(Schema{columns:cols})
}
fn cover_payload(t:&TableInfo,i:&IndexInfo,row:&Row)->Result<Vec<u8>>{
    let schema=cover_schema(t,i)?;
    let estimate=i.included.iter().try_fold(64usize,|sum,c|{
        let v=&row.values[*c as usize];let n=match v{Value::Text(s)=>s.len(),Value::Blob(b)=>b.len(),Value::Json(j)=>j.as_bytes().len(),Value::Uuid(_)=>16,Value::Decimal(_)=>17,_=>8};
        sum.checked_add(n).and_then(|n|n.checked_add(16)).ok_or(Error::Invalid("covering payload overflow"))
    })?;
    if estimate>MAX_COVER_BYTES{return Err(Error::Invalid("covering payload exceeds 64 KiB"));}
    let values=i.included.iter().map(|c|row.values[*c as usize].clone()).collect::<Vec<_>>();
    let encoded=encode_row(&schema,&values)?;
    if encoded.len().checked_add(8).is_none_or(|n|n>MAX_COVER_BYTES){return Err(Error::Invalid("covering payload exceeds 64 KiB"));}
    let mut bytes=row.id.to_le_bytes().to_vec();bytes.extend_from_slice(&encoded);Ok(bytes)
}
fn cover_decode(t:&TableInfo,i:&IndexInfo,b:&[u8])->Result<Row>{
    if b.len()<8||b.len()>MAX_COVER_BYTES{return Err(Error::Corrupt("covering payload length"));}
    let id=payload_id(&b[..8])?;decode_row(&cover_schema(t,i)?,id,&b[8..])
}
/// Bounded batches of numeric keys from an ordered immutable table snapshot.
fn fulltext_keys(i:&IndexInfo,row:Option<&Row>)->Result<BTreeSet<u64>>{
    match row.map(|r|&r.values[i.column as usize]){
        None|Some(Value::Null)=>Ok(BTreeSet::new()),
        Some(Value::Text(s))=>crate::fulltext::keys(s),
        _=>Err(Error::Corrupt("full-text indexed value type")),
    }
}
/// Bounded key/row pairs; a deferred full-text row is retried at its exact ID.
fn row_key_batch(db:&mut Db,m:Meta,t:&TableInfo,i:&UniqueIndex,start:u64)->Result<(Vec<(u64,u64)>,Option<u64>)>{
    let mut keys=Vec::with_capacity(INDEX_BATCH);
    let mut last=None;let mut deferred=None;let mut n=0usize;
    if t.root!=0{
        db.walk(t.root,m.pages,0,start,u64::MAX,&mut |id,b|{
            if i.key_kind==IndexKeyKind::Numeric&&i.predicate.is_none()&&i.included.is_empty()&&t.constraints==TableConstraints::default(){
                if t.auto_high_water.is_some_and(|high|id>high){return Err(Error::Corrupt("stored row exceeds auto ID high-water"));}
                let column=i.column as usize;
                let value=if b.starts_with(packed_row::MAGIC){packed_row::decode_column(&t.schema,b,column)?}
                    else{decode_row_selection(&t.schema,id,b,Some(column))?.values.pop().ok_or(Error::Corrupt("index projected value"))?};
                if let Some(k)=numeric_key(&value,t.schema.columns[column].data_type)?{keys.push((k,id));}
                last=Some(id);n+=1;return Ok(n<INDEX_BATCH&&keys.len()<INDEX_BATCH);
            }
            let r=decode_checked_row(&t,id,b)?;
            if i.key_kind==IndexKeyKind::FullTextHash{
                let hashes=fulltext_keys(i,Some(&r))?;
                if keys.len().checked_add(hashes.len()).is_none_or(|x|x>INDEX_BATCH){
                    if keys.is_empty(){return Err(Error::Corrupt("full-text row exceeds pair batch"));}
                    deferred=Some(id);return Ok(false);
                }
                keys.extend(hashes.into_iter().map(|k|(k,id)));
            }else if let Some(k)=row_key(t,i,Some(&r))?{keys.push((k,id));}
            last=Some(id);n+=1;Ok(n<INDEX_BATCH&&keys.len()<INDEX_BATCH)
        })?;
    }
    let next=deferred.or_else(||if n==INDEX_BATCH||keys.len()==INDEX_BATCH{last.and_then(|x|x.checked_add(1))}else{None});
    Ok((keys,next))
}
fn verify_index(db:&mut Db,m:Meta,t:&TableInfo,i:&UniqueIndex)->Result<()>{
    if i.key_kind!=IndexKeyKind::Numeric{return verify_text_index(db,m,t,i);}
    if !i.unique{return verify_postings(db,m,t,i);}
    let actual=if i.root==0{0}else{db.verify_tree(i.root,0,None,None,&mut |_,v|{
        if i.included.is_empty(){payload_id(v)?;}else{cover_decode(t,i,v)?;}Ok(())
    })?.0};
    if actual!=i.entries{return Err(Error::Corrupt("unique index count mismatch"));}
    let mut count=0u64;let mut lo=Some(0);
    while let Some(start)=lo{
        let (keys,next)=row_key_batch(db,m,t,i,start)?;
        for (k,id) in keys{
            let found=db.get_at(index_meta(m,i),k)?.ok_or(Error::Corrupt("missing unique index entry"))?;
            if i.included.is_empty(){if payload_id(&found)?!=id{return Err(Error::Corrupt("unique index row mismatch"));}}
            else{
                let raw=db.get_at(table_meta(m,t),id)?.ok_or(Error::Corrupt("covering source row missing"))?;
                let row=decode_checked_row(&t,id,&raw)?;
                if cover_payload(t,i,&row)?!=found{return Err(Error::Corrupt("covering payload/table mismatch"));}
            }
            count=count.checked_add(1).ok_or(Error::Corrupt("index count overflow"))?;
        }
        lo=next;
    }
    // Every non-null row points to itself and index cardinality equals that
    // count: no omitted, duplicate or extraneous entries can survive check.
    if count!=actual{return Err(Error::Corrupt("unique index extra entries"));}
    Ok(())
}
fn find_index_owner(db:&mut Db,m:Meta,name:&str)->Result<Option<TableInfo>>{
    let name=ident(name)?;
    let mut found=None;
    if m.root!=0{db.walk(m.root,m.pages,0,1,u64::MAX,&mut|id,b|{
        let t=cat_decode(id,b,m.root,m.pages)?;
        if t.indexes.iter().any(|i|i.name==name){found=Some(t);Ok(false)}else{Ok(true)}
    })?;}
    Ok(found)
}
pub(crate) fn unique_lookup(db:&mut Db,m:Meta,t:&TableInfo,column:&str,value:&Value)->Result<Option<Row>>{
    let col=t.schema.column_index(column)?;
    let i=t.indexes.iter().find(|i|i.predicate.is_none()&&i.included.is_empty()&&i.unique&&i.columns.len()==1&&i.column as usize==col).ok_or(Error::Invalid("column has no unique numeric index"))?;
    if i.key_kind!=IndexKeyKind::Numeric{
        let mut out=None;
        scan_hash_index(db,m,t,i,&[value],|r|{if out.is_some(){return Err(Error::Corrupt("unique hash index duplicate exact value"));}out=Some(r);Ok(true)})?;
        return Ok(out);
    }
    let Some(key)=numeric_key(value,t.schema.columns[col].data_type)? else{return Ok(None);};
    let Some(bytes)=db.get_at(index_meta(m,i),key)? else{return Ok(None);};
    let id=payload_id(&bytes)?;
    let row=db.get_at(table_meta(m,t),id)?.ok_or(Error::Corrupt("unique index points to missing row"))?;
    let row=decode_checked_row(&t,id,&row)?;
    if row_key(t,i,Some(&row))?!=Some(key){return Err(Error::Corrupt("unique index key mismatch"));}
    Ok(Some(row))
}
fn unique_range(db:&mut Db,m:Meta,t:&TableInfo,column:&str,low:u64,high:u64,mut visit:impl FnMut(Row)->Result<bool>)->Result<()>{
    let col=t.schema.column_index(column)?;
    let i=t.indexes.iter().find(|i|i.predicate.is_none()&&i.included.is_empty()&&i.unique&&i.key_kind==IndexKeyKind::Numeric&&i.column as usize==col).ok_or(Error::Invalid("column has no unique numeric index"))?;
    let mut next=Some(low);
    if i.root==0||low>high{return Ok(());}
    while let Some(start)=next{
        let mut items=Vec::with_capacity(INDEX_BATCH);
        db.walk(i.root,m.pages,0,start,high,&mut|key,b|{items.push((key,payload_id(b)?));Ok(items.len()<INDEX_BATCH)})?;
        next=if items.len()==INDEX_BATCH{items.last().and_then(|(k,_)|k.checked_add(1)).filter(|k|*k<=high)}else{None};
        for (key,id) in items{
            let row=db.get_at(table_meta(m,t),id)?.ok_or(Error::Corrupt("unique index points to missing row"))?;
            let row=decode_checked_row(&t,id,&row)?;
            if row_key(t,i,Some(&row))?!=Some(key){return Err(Error::Corrupt("unique index key mismatch"));}
            if !visit(row)?{return Ok(());}
        }
    }
    Ok(())
}
/// Ordered numeric encoding; signed values use sign-bit flip, unsigned unchanged.
pub fn encode_index_bound(value:&Value,ty:Type)->Result<u64>{
    numeric_key(value,ty)?.ok_or(Error::Invalid("NULL index bound"))
}
impl RelDb{
    pub fn lookup_unique(&mut self,table:&str,column:&str,value:&Value)->Result<Option<Row>>{
        let t=self.table(table)?;let m=self.db.m;unique_lookup(&mut self.db,m,&t,column,value)
    }
    /// Inclusive typed numeric range, in indexed-value order (NULL excluded).
    pub fn scan_unique_range(&mut self,table:&str,column:&str,low:&Value,high:&Value,visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        let t=self.table(table)?;let ty=t.schema.columns[t.schema.column_index(column)?].data_type;
        let low=encode_index_bound(low,ty)?;let high=encode_index_bound(high,ty)?;
        let m=self.db.m;unique_range(&mut self.db,m,&t,column,low,high,visit)
    }
}
#[derive(Clone,Copy)]
enum Change{Insert,Update,Delete}
impl RelTx<'_>{
    /// Explicit logical DROP, with RESTRICT and permanent ID/name history.
    pub fn drop_table(&mut self,name:&str)->Result<()>{
        self.ensure()?;
        let result=(||{
            let t=self.find(name)?;let m=self.tx.m;
            if !t.referenced_by.is_empty(){return Err(Error::Invalid("table is referenced by a foreign key"));}
            let history=read_history(self.tx.db,m)?;
            if history.is_some()!=self.pending_history{return Err(Error::Corrupt("catalog history state"));}
            let mut history=history.unwrap_or_default();
            let mut retired=history.names.len();
            let mut seen=history.names.iter().cloned().collect::<BTreeSet<_>>();
            self.tx.db.walk(m.root,m.pages,0,1,u64::MAX,&mut|id,b|{
                let other=cat_decode(id,b,m.root,m.pages)?;
                retired=retired.checked_add(other.retired_names.len()).ok_or(Error::Corrupt("retired name count overflow"))?;
                if retired>MAX_CATALOG_RETIRED||!seen.insert(other.name.clone()){return Err(Error::Corrupt("catalog retired name limit or duplicate"));}
                for alias in &other.retired_names{if !seen.insert(alias.clone()){return Err(Error::Corrupt("duplicate active/retired name"));}}
                if other.foreign_keys.iter().any(|f|f.parent_table==t.id){return Err(Error::Corrupt("missing reverse foreign key"));}
                Ok(true)
            })?;
            if retired>=MAX_CATALOG_RETIRED{return Err(Error::Invalid("catalog retired name limit"));}
            foreign_keys::targets(self.tx.db,m,&t)?;
            let mut names=t.retired_names.clone();names.push(t.name.clone());
            for n in names{
                match history.names.binary_search(&n){Ok(_)=>return Err(Error::Corrupt("active/retired name overlap")),Err(pos)=>history.names.insert(pos,n)}
            }
            history.retired_max_id=history.retired_max_id.max(t.id);
            let encoded=history.encode()?;
            let parents=t.foreign_keys.iter().map(|f|f.parent_table).collect::<BTreeSet<_>>();
            for parent in parents{
                let cat=self.tx.m;
                let b=self.tx.db.get_at(cat,parent)?.ok_or(Error::Corrupt("missing parent catalog"))?;
                let mut p=cat_decode(parent,&b,cat.root,cat.pages)?;
                let pos=p.referenced_by.binary_search(&t.id).map_err(|_|Error::Corrupt("missing reverse foreign key"))?;
                p.referenced_by.remove(pos);
                self.save_table(&p)?;
            }
            self.tx.put(0,&encoded)?;
            if !self.tx.delete(t.id)?{return Err(Error::Corrupt("dropped table absent"));}
            self.tx.flush_staged()?;
            self.pending_history=true;
            Ok(())
        })();
        self.fail(result)
    }
    /// Atomic metadata-only rename, preserving persistent table ID and roots.
    pub fn rename_table(&mut self,old:&str,new:&str)->Result<()>{
        self.ensure()?;
        let result=(||{
            let mut t=self.find(old)?;
            let name=ident(new)?;
            if t.name==name{return Err(Error::Exists);}
            let m=self.tx.m;
            let history=read_history(self.tx.db,m)?;
            if history.is_some()!=self.pending_history{return Err(Error::Corrupt("catalog history state"));}
            let history=history.unwrap_or_default();
            if history.names.binary_search(&name).is_ok(){return Err(Error::Exists);}
            let mut retired=history.names.len();
            self.tx.db.walk(m.root,m.pages,0,1,u64::MAX,&mut|id,b|{
                let other=cat_decode(id,b,m.root,m.pages)?;
                retired=retired.checked_add(other.retired_names.len()).ok_or(Error::Corrupt("retired name count overflow"))?;
                if other.id!=t.id&&(other.name==name||other.retired_names.binary_search(&name).is_ok()){
                    return Err(Error::Exists);
                }
                Ok(true)
            })?;
            if let Ok(pos)=t.retired_names.binary_search(&name){t.retired_names.remove(pos);}
            else if retired>=MAX_CATALOG_RETIRED{return Err(Error::Invalid("catalog retired name limit"));}
            t.retired_names.push(std::mem::replace(&mut t.name,name));
            t.retired_names.sort_unstable();
            valid_retired(&t)?;
            self.save_table(&t)
        })();
        self.fail(result)
    }
    /// Rename a non-primary column without altering its ordinal or type.
    pub fn rename_column(&mut self,table:&str,old:&str,new:&str)->Result<()>{
        self.ensure()?;
        let result=(||{
            let mut t=self.find(table)?;
            let pos=t.schema.column_index(old)?;
            let name=ident(new)?;
            if name==t.schema.columns[pos].name{return Err(Error::Exists);}
            t.schema.columns[pos].name=name;
            t.schema.validate()?;
            t.constraints.validate(&t.schema)?;
            self.save_table(&t)
        })();
        self.fail(result)
    }
    /// Append a typed column and transactionally rewrite only the row tree.
    /// Existing index ordinals, keys, payloads and table identity are unchanged.
    pub fn add_column(&mut self,table:&str,mut column:Column,default:Option<Value>,checks:Vec<(CheckOp,Value)>)->Result<()>{
        self.ensure()?;
        let result=(||{
            let old=self.find(table)?;
            let cat=self.tx.m;
            let mut new=old.clone();
            column.name=ident(&column.name)?;
            if !column.nullable&&default.as_ref().is_none_or(|v|matches!(v,Value::Null)){
                return Err(Error::Invalid("ADD COLUMN NOT NULL requires a nonnull constant DEFAULT"));
            }
            let pos=u16::try_from(new.schema.columns.len()).map_err(|_|Error::Invalid("column count limit"))?;
            new.schema.columns.push(column);
            new.schema.validate()?;
            let mut defaults=old.constraints.defaults().to_vec();
            if let Some(v)=default{defaults.push((pos,v));}
            let mut predicates=old.constraints.checks().to_vec();
            predicates.extend(checks.into_iter().map(|(op,v)|(pos,op,v)));
            new.constraints=TableConstraints::new(&new.schema,defaults,predicates)?;
            let fill=new.constraints.default_value(pos as usize).cloned().unwrap_or(Value::Null);
            // Validate default against its own CHECK even on an empty table.
            let mut singleton=vec![Value::Null;new.schema.columns.len()];
            singleton[pos as usize]=fill.clone();
            new.constraints.enforce(&singleton)?;
            if !old.foreign_keys.is_empty()||!old.referenced_by.is_empty(){foreign_keys::verify(self.tx.db,cat,&old)?;}
            self.tx.m=Meta{root:0,count:0,..cat};
            let mut builder=crate::PackedBuilder::new();
            let compression=self.tx.db.relational_compression;
            let mut next=if old.root==0{None}else{Some(0u64)};
            while let Some(lo)=next{
                let mut rows=Vec::with_capacity(INDEX_BATCH);
                let mut bytes=0usize;let mut last=None;let mut deferred=None;
                self.tx.db.walk(old.root,cat.pages,0,lo,u64::MAX,&mut|id,raw|{
                    let mut row=decode_checked_row(&old,id,raw)?;
                    row.values.push(fill.clone());
                    let encoded=encode_checked_row(&new,&row.values,compression)?;
                    if encoded.len()>crate::MAX_VALUE{return Err(Error::Invalid("row byte limit"));}
                    let cost=encoded.len().checked_add(64).ok_or(Error::Invalid("migration memory overflow"))?;
                    let size=bytes.checked_add(cost).ok_or(Error::Invalid("migration memory overflow"))?;
                    if !rows.is_empty()&&size>4*1024*1024{deferred=Some(id);return Ok(false);}
                    bytes=size;rows.push((id,encoded));last=Some(id);
                    Ok(rows.len()<INDEX_BATCH&&bytes<4*1024*1024)
                })?;
                let limited=rows.len()==INDEX_BATCH||bytes>=4*1024*1024;
                next=deferred.or_else(||if limited{last.and_then(|id|id.checked_add(1))}else{None});
                for(id,encoded)in rows{builder.push(&mut self.tx,id,&encoded)?;}
            }
            let count=builder.finish(&mut self.tx)?;
            if count!=old.rows{return Err(Error::Corrupt("ADD COLUMN source row count mismatch"));}
            self.tx.flush_staged()?;
            new.root=self.tx.m.root;new.rows=count;
            self.tx.m=Meta{pages:self.tx.m.pages,..cat};
            self.save_table(&new)
        })();
        self.fail(result)
    }
    fn save_table(&mut self,t:&TableInfo)->Result<()>{
        self.tx.with_rel_reuse_role(crate::RelReuseRole::Catalog,|tx|{tx.put(t.id,&cat_encode(t)?)?;tx.flush_staged()})
    }
    fn build_unique(&mut self,t:&TableInfo,i:&mut UniqueIndex)->Result<()>{
        let cat=self.tx.m;
        i.root=0;i.entries=0;i.distinct_values=0;
        // Preflight the stable source in bounded key batches. Monotonic input
        // bypasses external sorting, with no speculative page writes.
        let mut monotonic=true;
        let mut prior=None;
        let mut next=Some(0);
        'preflight:while let Some(start)=next{
            let(keys,following)=row_key_batch(self.tx.db,cat,t,i,start)?;
            for(key,_)in keys{
                if prior==Some(key){return Err(Error::Exists);}
                if prior.is_some_and(|k|k>key){monotonic=false;break 'preflight;}
                prior=Some(key);
            }
            next=following;
        }
        self.tx.m=index_meta(cat,i);
        let mut builder=crate::PackedBuilder::new();
        let mut last=None;
        let mut push=|tx:&mut crate::Tx<'_>,key:u64,id:u64|->Result<()>{
            if last==Some(key){return Err(Error::Exists);}
            if last.is_some_and(|k|k>key){return Err(Error::Corrupt("unordered unique index build"));}
            last=Some(key);
            if i.included.is_empty(){
                builder.push(tx,key,&id.to_le_bytes())?;
            }else{
                let raw=tx.db.get_at(table_meta(cat,t),id)?.ok_or(Error::Corrupt("covering build row missing"))?;
                let row=decode_checked_row(t,id,&raw)?;
                builder.push(tx,key,&cover_payload(t,i,&row)?)?;
            }
            Ok(())
        };
        if monotonic{
            let mut next=Some(0);
            while let Some(start)=next{
                let(keys,following)=row_key_batch(self.tx.db,cat,t,i,start)?;
                for(key,id)in keys{push(&mut self.tx,key,id)?;}
                next=following;
            }
        }else{
            let mut sorter=crate::sql::IndexPairSorter::new(self.tx.db.cache_pages.saturating_add(self.tx.db.dirty_budget_pages).saturating_mul(self.tx.m.ps as usize));
            let mut next=Some(0);
            while let Some(start)=next{
                let(keys,following)=row_key_batch(self.tx.db,cat,t,i,start)?;
                for(key,id)in keys{sorter.push(key,id)?;}
                next=following;
            }
            sorter.finish(|key,id|push(&mut self.tx,key,id))?;
        }
        i.entries=builder.finish(&mut self.tx)?;
        self.tx.flush_staged()?;
        i.root=self.tx.m.root;i.distinct_values=i.entries;
        self.tx.m=Meta{pages:self.tx.m.pages,..cat};
        Ok(())
    }
    pub fn create_unique_index(&mut self,name:&str,table:&str,column:&str)->Result<()>{
        self.create_numeric_index(name,table,column,true)
    }
    pub fn create_index(&mut self,name:&str,table:&str,column:&str)->Result<()>{
        self.create_numeric_index(name,table,column,false)
    }
    fn create_numeric_index(&mut self,name:&str,table:&str,column:&str,unique:bool)->Result<()>{
        self.ensure()?;
        let result=(||{
            let name=ident(name)?;
            let mut t=self.find(table)?;
            let col=t.schema.column_index(column)?;
            let key_kind=match t.schema.columns[col].data_type{ty if ty.is_ordered_key()=>IndexKeyKind::Numeric,Type::Text=>IndexKeyKind::TextHash,Type::Uuid|Type::Decimal|Type::Json=>IndexKeyKind::CompositeHash,_=>return Err(Error::Invalid("indexes currently require INTEGER/UNSIGNED/TEXT/UUID/DECIMAL/DATE/TIME/TIMESTAMP/JSON"))};
            if t.indexes.len()>=MAX_COLUMNS||t.indexes.iter().any(|i|i.key_kind!=IndexKeyKind::FullTextHash&&i.predicate.is_none()&&i.included.is_empty()&&i.columns==[col as u16])||find_index_owner(self.tx.db,self.tx.m,&name)?.is_some(){return Err(Error::Exists);}
            let mut i=IndexInfo{name,column:col as u16,columns:vec![col as u16],predicate:None,included:vec![],entries:0,distinct_values:0,unique,key_kind,root:0};
            if key_kind!=IndexKeyKind::Numeric{self.build_text(&t,&mut i)?;}
            else if unique{self.build_unique(&t,&mut i)?;}else{self.build_postings(&t,&mut i)?;}
            t.indexes.push(i);self.save_table(&t)
        })();
        self.fail(result)
    }
    pub fn create_composite_index(&mut self,name:&str,table:&str,columns:&[String],unique:bool)->Result<()>{
        self.ensure()?;
        let result=(||{
            let name=ident(name)?;let mut t=self.find(table)?;
            if !(2..=MAX_COMPOSITE).contains(&columns.len()){return Err(Error::Invalid("composite index needs 2..8 columns"));}
            let parts=columns.iter().map(|c|t.schema.column_index(c).map(|i|i as u16)).collect::<Result<Vec<_>>>()?;
            if parts.iter().copied().collect::<BTreeSet<_>>().len()!=parts.len(){return Err(Error::Invalid("duplicate composite index columns"));}
            if t.indexes.len()>=MAX_COLUMNS||t.indexes.iter().any(|i|i.predicate.is_none()&&i.included.is_empty()&&i.columns==parts)||find_index_owner(self.tx.db,self.tx.m,&name)?.is_some(){return Err(Error::Exists);}
            let mut i=IndexInfo{name,column:parts[0],columns:parts,predicate:None,included:vec![],entries:0,distinct_values:0,unique,key_kind:IndexKeyKind::CompositeHash,root:0};
            self.build_text(&t,&mut i)?;t.indexes.push(i);self.save_table(&t)
        })();
        self.fail(result)
    }
    /// One numeric indexed column with a non-null equality predicate on one table column.
    pub fn create_partial_index(&mut self,name:&str,table:&str,column:&str,filter_column:&str,value:Value,unique:bool)->Result<()>{
        self.ensure()?;
        let result=(||{
            let name=ident(name)?;let mut t=self.find(table)?;
            let col=t.schema.column_index(column)?;
            if !t.schema.columns[col].data_type.is_ordered_key(){return Err(Error::Invalid("partial index currently requires numeric indexed column"));}
            let filter=t.schema.column_index(filter_column)?;let predicate=Some(make_predicate(&t.schema.columns,filter as u16,value)?);
            if t.indexes.len()>=MAX_COLUMNS||t.indexes.iter().any(|i|i.columns==[col as u16]&&i.predicate==predicate)||find_index_owner(self.tx.db,self.tx.m,&name)?.is_some(){return Err(Error::Exists);}
            let mut i=IndexInfo{name,column:col as u16,columns:vec![col as u16],predicate,included:vec![],entries:0,distinct_values:0,unique,key_kind:IndexKeyKind::Numeric,root:0};
            if unique{self.build_unique(&t,&mut i)?;}else{self.build_postings(&t,&mut i)?;}
            t.indexes.push(i);self.save_table(&t)
        })();self.fail(result)
    }
    pub fn create_covering_index(&mut self,name:&str,table:&str,column:&str,included:&[String])->Result<()>{
        self.ensure()?;
        let result=(||{
            let name=ident(name)?;let mut t=self.find(table)?;
            let col=t.schema.column_index(column)?;
            if !t.schema.columns[col].data_type.is_ordered_key(){return Err(Error::Invalid("covering index currently requires numeric UNIQUE key"));}
            if !(1..=MAX_INCLUDE).contains(&included.len()){return Err(Error::Invalid("covering index needs 1..8 included columns"));}
            let mut includes=included.iter().map(|n|t.schema.column_index(n).map(|c|c as u16)).collect::<Result<Vec<_>>>()?;
            includes.sort_unstable();
            if includes.contains(&(col as u16))||includes.windows(2).any(|x|x[0]==x[1]){return Err(Error::Invalid("covering duplicate/key include column"));}
            if t.indexes.len()>=MAX_COLUMNS||t.indexes.iter().any(|i|i.predicate.is_none()&&i.columns==[col as u16]&&i.included==includes)||find_index_owner(self.tx.db,self.tx.m,&name)?.is_some(){return Err(Error::Exists);}
            let mut i=IndexInfo{name,column:col as u16,columns:vec![col as u16],predicate:None,included:includes,entries:0,distinct_values:0,unique:true,key_kind:IndexKeyKind::Numeric,root:0};
            self.build_unique(&t,&mut i)?;t.indexes.push(i);self.save_table(&t)
        })();self.fail(result)
    }
    pub fn create_fulltext_index(&mut self,name:&str,table:&str,column:&str)->Result<()>{
        self.ensure()?;
        let result=(||{
            let name=ident(name)?;let mut t=self.find(table)?;let col=t.schema.column_index(column)?;
            if t.schema.columns[col].data_type!=Type::Text{return Err(Error::Invalid("full-text index requires TEXT"));}
            if t.indexes.len()>=MAX_COLUMNS||t.indexes.iter().any(|i|i.key_kind==IndexKeyKind::FullTextHash&&i.column as usize==col)||find_index_owner(self.tx.db,self.tx.m,&name)?.is_some(){return Err(Error::Exists);}
            let mut i=IndexInfo{name,column:col as u16,columns:vec![col as u16],predicate:None,included:vec![],entries:0,distinct_values:0,unique:false,key_kind:IndexKeyKind::FullTextHash,root:0};
            self.build_text(&t,&mut i)?;t.indexes.push(i);self.save_table(&t)
        })();self.fail(result)
    }
    pub fn drop_index(&mut self,name:&str)->Result<()>{
        self.ensure()?;
        let result=(||{
            self.tx.flush_staged()?;
            let name=ident(name)?;
            let mut t=find_index_owner(self.tx.db,self.tx.m,&name)?.ok_or(Error::NotFound)?;
            t.indexes.retain(|i|i.name!=name);self.save_table(&t)
        })();
        self.fail(result)
    }
    pub fn rebuild_index(&mut self,name:&str)->Result<()>{
        self.ensure()?;
        let result=(||{
            self.tx.flush_staged()?;
            let name=ident(name)?;
            let mut t=find_index_owner(self.tx.db,self.tx.m,&name)?.ok_or(Error::NotFound)?;
            let pos=t.indexes.iter().position(|i|i.name==name).ok_or(Error::NotFound)?;
            let mut i=t.indexes[pos].clone();if i.key_kind!=IndexKeyKind::Numeric{self.build_text(&t,&mut i)?;}
            else if i.unique{self.build_unique(&t,&mut i)?;}else{self.build_postings(&t,&mut i)?;}t.indexes[pos]=i;self.save_table(&t)
        })();
        self.fail(result)
    }
    fn indexed_change(&mut self,name:&str,id:u64,row:Option<Row>,change:Change)->Result<bool>{
        self.ensure()?;
        let result=(||{
            let mut t=self.find(name)?;
            let old=self.read_batch_row(&t,id)?;
            let changed=self.indexed_change_resolved(&mut t,id,row,old,change)?;
            if changed{self.save_table(&t)?;}
            Ok(changed)
        })();
        self.fail(result)
    }
    /// Keep a contiguous same-table mixed index mutation run private until
    /// its catalog descriptor is saved once. No intermediate statement can
    /// expose a root outside this transaction. All row/index checks are
    /// the same ones used by single-kind adjacent mutation runs.
    pub(crate) fn mixed_indexed_run(&mut self,name:&str,mut f:impl FnMut(&mut Self,&mut TableInfo)->Result<bool>)->Result<()>{
        let result=self.with_private_index_run(|rel|{
            let mut t=rel.find(name)?;
            if t.indexes.is_empty(){return Err(Error::Invalid("mixed indexed run requires an index"));}
            // Nonunique numeric membership cannot reject an intermediate
            // row due to uniqueness. No FK dependency may inspect these
            // private postings. All other index shapes use the proven
            // ordered per-row path. Each deferred membership is checked
            // against the original index or its private overlay.
            let defer=t.foreign_keys.is_empty()&&t.referenced_by.is_empty()&&
                t.indexes.iter().all(|i|i.key_kind==IndexKeyKind::Numeric&&!i.unique&&i.included.is_empty());
            if defer{
                rel.mixed_numeric=Some(BTreeMap::new());
                let cat=rel.tx.m;rel.mixed_catalog=Some(cat);rel.tx.m=table_meta(cat,&t);
            }
            let changed=f(rel,&mut t)?;
            if defer{rel.flush_mixed_numeric(&mut t)?;rel.mixed_numeric=None;}
            if changed{rel.save_table(&t)?;}Ok(())
        });
        self.mixed_numeric=None;self.mixed_catalog=None;
        self.fail(result)
    }
    fn flush_mixed_numeric(&mut self,t:&mut TableInfo)->Result<()>{
        // Commit the bounded staged PRIMARY tree only once per overlay
        // segment, not after every row. Its roots remain transaction-private.
        if let Some(cat)=self.mixed_catalog.take(){
            self.tx.flush_staged()?;
            t.root=self.tx.m.root;t.rows=self.tx.m.count;
            self.tx.m=Meta{pages:self.tx.m.pages,..cat};
            self.tx.publish_private_run_retired()?;
        }
        let Some(states)=self.mixed_numeric.as_mut() else{return Ok(());};
        let states=std::mem::take(states);
        let mut groups:BTreeMap<(usize,u64),(Vec<u64>,Vec<u64>)>=BTreeMap::new();
        for ((idx,key,id),(initial,current)) in states{
            if initial!=current{
                let group=groups.entry((idx,key)).or_default();
                if current{group.1.push(id);}else{group.0.push(id);}
            }
        }
        let mut cat=self.tx.m;
        let mut grouped=groups.into_iter().peekable();
        while let Some(((idx,key),(removes,adds)))=grouped.next(){
            let index=t.indexes.get_mut(idx).ok_or(Error::Corrupt("deferred index slot"))?;
            let mut keys=std::iter::once((key,removes,adds)).chain(std::iter::from_fn(||{
                if !grouped.peek().is_some_and(|((next,_),_)|*next==idx){return None;}
                grouped.next().map(|((_,k),(r,a))|(k,r,a))
            }));
            // Build each changed child posting, then stage the outer index
            // tree in one run. Old descriptors remain immutable until the
            // parent changes have materialized; retirements are not promoted
            // while any old descriptor could still reference them.
            let mut buckets=Vec::new();
            let mut removed=0u64;let mut added=0u64;
            for (k,r,a) in &mut keys{
                let (before,after)=build_posting_after(&mut self.tx,&mut cat,index,k,&r,&a)?;
                removed=removed.checked_add(r.len() as u64).ok_or(Error::Corrupt("posting removal count"))?;
                added=added.checked_add(a.len() as u64).ok_or(Error::Corrupt("posting addition count"))?;
                buckets.push((k,before.is_some(),after));
            }
            self.tx.m=index_meta(cat,index);
            self.tx.with_rel_reuse_role(crate::RelReuseRole::NumericPosting,|tx|{
                for(k,existed,after)in buckets{
                    if let Some(bucket)=after{tx.put(k,&numeric_bucket_encode(bucket))?;}
                    else if !existed||!tx.delete(k)?{return Err(Error::Corrupt("deferred posting missing parent"));}
                }
                tx.flush_staged()
            })?;
            index.root=self.tx.m.root;index.distinct_values=self.tx.m.count;
            index.entries=index.entries.checked_sub(removed).and_then(|n|n.checked_add(added)).ok_or(Error::Corrupt("grouped posting count overflow"))?;
            cat.pages=self.tx.m.pages;self.tx.m=cat;
            self.tx.publish_private_run_retired()?;
        }
        Ok(())
    }
    pub(crate) fn mixed_insert(&mut self,t:&mut TableInfo,row:Row)->Result<()>{
        let id=row.id;let old=self.read_batch_row(t,id)?;
        self.indexed_change_resolved(t,id,Some(row),old,Change::Insert)?;Ok(())
    }
    pub(crate) fn mixed_update(&mut self,t:&mut TableInfo,id:u64,transform:impl FnOnce(&Schema,&mut Row)->Result<()>)->Result<()>{
        let old=self.read_batch_row(t,id)?.ok_or(Error::NotFound)?;
        let mut row=old.clone();transform(&t.schema,&mut row)?;
        if row.id!=id{return Err(Error::Invalid("primary ID cannot be updated"));}
        self.indexed_change_resolved(t,id,Some(row),Some(old),Change::Update)?;Ok(())
    }
    pub(crate) fn mixed_delete(&mut self,t:&mut TableInfo,id:u64)->Result<bool>{
        let old=self.read_batch_row(t,id)?;
        if old.is_none(){return Ok(false);}
        if self.mixed_catalog.is_none(){foreign_keys::restrict(self.tx.db,self.tx.m,t.id,id)?;}
        self.indexed_change_resolved(t,id,None,old,Change::Delete)
    }
    fn read_batch_row(&mut self,t:&TableInfo,id:u64)->Result<Option<Row>>{
        let bytes=if self.mixed_catalog.is_some(){self.tx.get(id)?}
            else{self.tx.db.get_at(table_meta(self.tx.m,t),id)?};
        bytes.map(|bytes|decode_checked_row(t,id,&bytes)).transpose()
    }
    fn indexed_change_deferred(&mut self,t:&mut TableInfo,id:u64,row:Option<Row>,old:Option<Row>,change:Change)->Result<bool>{
        match change{
            Change::Insert if old.is_some()=>return Err(Error::Exists),
            Change::Update if old.is_none()=>return Err(Error::NotFound),
            Change::Delete if old.is_none()=>return Ok(false),_=>{}
        }
        if self.mixed_numeric.as_ref().is_some_and(|m|m.len().saturating_add(t.indexes.len().saturating_mul(2))>16_384){
            self.flush_mixed_numeric(t)?;
            let cat=self.tx.m;self.mixed_catalog=Some(cat);self.tx.m=table_meta(cat,t);
        }
        let cat=Meta{pages:self.tx.m.pages,..self.mixed_catalog.ok_or(Error::Corrupt("missing mixed catalog"))?};
        let encoded=row.as_ref().map(|r|encode_checked_row(t,&r.values,self.tx.db.relational_compression)).transpose()?;
        let states=self.mixed_numeric.as_mut().ok_or(Error::Corrupt("missing mixed posting overlay"))?;
        for (idx,i) in t.indexes.iter().enumerate(){
            let a=row_key(t,i,old.as_ref())?;let b=row_key(t,i,row.as_ref())?;
            if let Some(key)=a{
                let state=checked_deferred_member(states,self.tx.db,cat,i,idx,key,id)?;
                if !state.1{return Err(Error::Corrupt("deferred old posting missing"));}
                if b!=a{state.1=false;}
            }
            if let Some(key)=b.filter(|_|a!=b){
                let state=checked_deferred_member(states,self.tx.db,cat,i,idx,key,id)?;
                if state.1{return Err(Error::Corrupt("deferred new posting already exists"));}
                state.1=true;
            }
        }
        self.tx.with_rel_reuse_role(crate::RelReuseRole::Plain,|tx|{
            match change{
                Change::Insert=>{tx.insert(id,encoded.as_deref().unwrap())?;t.observe_insert_id(id);},
                Change::Update=>tx.update(id,encoded.as_deref().unwrap())?,
                Change::Delete=>{if !tx.delete(id)?{return Err(Error::Corrupt("table delete missing"));}},
            }
            Ok(())
        })?;
        t.rows=self.tx.m.count;Ok(true)
    }
    /// Update the resolved descriptor and all its physical tree roots, but do
    /// not publish the catalog descriptor until the enclosing contiguous run
    /// ends. The descriptor is private to the same transaction. Current row
    /// and unique/index lookups always use this updated descriptor.
    fn indexed_change_resolved(&mut self,t:&mut TableInfo,id:u64,row:Option<Row>,old:Option<Row>,change:Change)->Result<bool>{
        if self.mixed_catalog.is_some(){return self.indexed_change_deferred(t,id,row,old,change);}
        let mut cat=self.tx.m;
            match change{
                Change::Insert if old.is_some()=>return Err(Error::Exists),
                Change::Update if old.is_none()=>return Err(Error::NotFound),
                Change::Delete if old.is_none()=>return Ok(false),
                _=>{}
            }
            let encoded=row.as_ref().map(|r|encode_checked_row(t,&r.values,self.tx.db.relational_compression)).transpose()?;
            if let Some(r)=&row{let targets=foreign_keys::targets(self.tx.db,cat,t)?;foreign_keys::enforce(self.tx.db,&targets,&r.values)?;}
            for idx in 0..t.indexes.len(){
                let mut i=t.indexes[idx].clone();
                if i.key_kind==IndexKeyKind::FullTextHash{
                    let a=fulltext_keys(&i,old.as_ref())?;let b=fulltext_keys(&i,row.as_ref())?;
                    for key in &a{check_text_member(self.tx.db,cat,&i,*key,id)?;}
                    for key in a.difference(&b){mutate_text_bucket(&mut self.tx,&mut cat,&mut i,*key,Some(id),&[])?;}
                    for key in b.difference(&a){mutate_text_bucket(&mut self.tx,&mut cat,&mut i,*key,None,&[id])?;}
                    t.indexes[idx]=i;continue;
                }
                let a=row_key(t,&i,old.as_ref())?;
                let b=row_key(t,&i,row.as_ref())?;
                if i.key_kind!=IndexKeyKind::Numeric{
                    if let Some(k)=a{check_text_member(self.tx.db,cat,&i,k,id)?;}
                    if i.unique{
                        if let Some(ref r)=row{
                            let expected=i.columns.iter().map(|c|&r.values[*c as usize]).collect::<Vec<_>>();
                            ensure_hash_unique(self.tx.db,cat,t,&i,&expected,id)?;
                        }
                    }
                    if a!=b{
                        if let Some(k)=a{mutate_text_bucket(&mut self.tx,&mut cat,&mut i,k,Some(id),&[])?;}
                        if let Some(k)=b{mutate_text_bucket(&mut self.tx,&mut cat,&mut i,k,None,&[id])?;}
                        t.indexes[idx]=i;
                    }
                    continue;
                }
                if !i.unique{
                    if let Some(k)=a{check_posting_member(self.tx.db,cat,&i,k,id)?;}
                    if a!=b{
                        if let Some(k)=a{mutate_posting(&mut self.tx,&mut cat,&mut i,k,Some(id),&[])?;}
                        if let Some(k)=b{mutate_posting(&mut self.tx,&mut cat,&mut i,k,None,&[id])?;}
                        t.indexes[idx]=i;
                    }
                    continue;
                }
                if !i.included.is_empty(){
                    let old_payload=if a.is_some(){Some(cover_payload(t,&i,old.as_ref().ok_or(Error::Corrupt("cover old row missing"))?)?)}else{None};
                    let new_payload=if b.is_some(){Some(cover_payload(t,&i,row.as_ref().ok_or(Error::Corrupt("cover new row missing"))?)?)}else{None};
                    if let Some(k)=a{
                        let found=self.tx.db.get_at(index_meta(cat,&i),k)?.ok_or(Error::Corrupt("covering old entry missing"))?;
                        if Some(found.as_slice())!=old_payload.as_deref(){return Err(Error::Corrupt("covering old payload mismatch"));}
                    }
                    if a!=b||old_payload!=new_payload{
                        self.tx.m=index_meta(cat,&i);
                        self.tx.with_rel_reuse_role(crate::RelReuseRole::Plain,|tx|{
                            if a!=b{
                                if let Some(k)=a{if !tx.delete(k)?{return Err(Error::Corrupt("covering delete missing"));}}
                                if let Some(k)=b{tx.insert(k,new_payload.as_deref().unwrap())?;}
                            }else if let Some(k)=b{tx.put(k,new_payload.as_deref().unwrap())?;}
                            tx.flush_staged()
                        })?;i.root=self.tx.m.root;i.entries=self.tx.m.count;i.distinct_values=i.entries;
                        cat.pages=self.tx.m.pages;self.tx.m=cat;t.indexes[idx]=i;
                    }
                    continue;
                }
                if let Some(k)=a{
                    let found=self.tx.db.get_at(index_meta(cat,&i),k)?.ok_or(Error::Corrupt("unique index missing old entry"))?;
                    if payload_id(&found)?!=id{return Err(Error::Corrupt("unique index old entry mismatch"));}
                }
                if a!=b{
                    self.tx.m=index_meta(cat,&i);
                    self.tx.with_rel_reuse_role(crate::RelReuseRole::Plain,|tx|{
                        if let Some(k)=a{if !tx.delete(k)?{return Err(Error::Corrupt("unique index delete missing"));}}
                        if let Some(k)=b{tx.insert(k,&id.to_le_bytes())?;}
                        tx.flush_staged()
                    })?;
                    i.root=self.tx.m.root;i.entries=self.tx.m.count;i.distinct_values=i.entries;
                    cat.pages=self.tx.m.pages;
                    self.tx.m=cat;
                    t.indexes[idx]=i;
                }
            }
            self.tx.m=table_meta(cat,t);
            self.tx.with_rel_reuse_role(crate::RelReuseRole::Plain,|tx|{
                match change{
                    Change::Insert=>{tx.insert(id,encoded.as_deref().unwrap())?;t.observe_insert_id(id);},
                    Change::Update=>tx.update(id,encoded.as_deref().unwrap())?,
                    Change::Delete=>{if !tx.delete(id)?{return Err(Error::Corrupt("table delete missing"));}},
                }
                tx.flush_staged()
            })?;
            t.root=self.tx.m.root;t.rows=self.tx.m.count;
            cat.pages=self.tx.m.pages;self.tx.m=cat;
        self.tx.publish_private_run_retired()?;
        Ok(true)
    }
    pub fn lookup_unique(&mut self,table:&str,column:&str,value:&Value)->Result<Option<Row>>{
        let t=self.find(table)?;unique_lookup(self.tx.db,self.tx.m,&t,column,value)
    }
    pub(crate) fn scan_unique_encoded(&mut self,table:&str,column:&str,lo:u64,hi:u64,visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        let t=self.find(table)?;unique_range(self.tx.db,self.tx.m,&t,column,lo,hi,visit)
    }
}

#[derive(Clone,Copy,Debug)]
struct Posting{root:u64,count:u64}
fn posting_decode(bytes:&[u8],m:Meta,parent:&IndexInfo)->Result<Posting>{
    if bytes.len()!=16{return Err(Error::Corrupt("posting descriptor size"));}
    let root=u64::from_le_bytes(bytes[..8].try_into().unwrap());
    let count=u64::from_le_bytes(bytes[8..].try_into().unwrap());
    if root==0||root>=parent.root||root>m.pages||count==0||count>parent.entries{
        return Err(Error::Corrupt("posting root/count outside index snapshot"));
    }
    Ok(Posting{root,count})
}
fn posting_encode(p:Posting)->[u8;16]{
    let mut b=[0;16];b[..8].copy_from_slice(&p.root.to_le_bytes());b[8..].copy_from_slice(&p.count.to_le_bytes());b
}
fn posting_meta(m:Meta,p:Posting)->Meta{Meta{root:p.root,count:p.count,..m}}
fn posting_for(db:&mut Db,m:Meta,i:&IndexInfo,key:u64)->Result<Option<Posting>>{
    db.get_at(index_meta(m,i),key)?.map(|b|posting_decode(&b,m,i)).transpose()
}
const INLINE_POSTING_MAX:usize=8;
#[derive(Clone,Copy,Debug)]
enum NumericBucket{Single(u64),Small{len:u8,ids:[u64;INLINE_POSTING_MAX]},Tree(Posting)}
impl NumericBucket{fn count(self)->u64{match self{Self::Single(_)=>1,Self::Small{len,..}=>u64::from(len),Self::Tree(p)=>p.count}}}
fn numeric_inline(ids:&[u64])->Result<NumericBucket>{
    if ids.is_empty()||ids.len()>INLINE_POSTING_MAX||ids.windows(2).any(|w|w[0]>=w[1]){return Err(Error::Corrupt("invalid inline posting IDs"));}
    if ids.len()==1{return Ok(NumericBucket::Single(ids[0]));}
    let mut out=[0;INLINE_POSTING_MAX];out[..ids.len()].copy_from_slice(ids);
    Ok(NumericBucket::Small{len:ids.len()as u8,ids:out})
}
fn numeric_bucket_decode(b:&[u8],m:Meta,i:&IndexInfo)->Result<NumericBucket>{
    if b.len()==8{
        if i.entries==0{return Err(Error::Corrupt("singleton in empty numeric index"));}
        Ok(NumericBucket::Single(u64::from_le_bytes(b.try_into().unwrap())))
    }else if b.len()==16{Ok(NumericBucket::Tree(posting_decode(b,m,i)?))}
    else{
        let len=b.first().copied().ok_or(Error::Corrupt("missing posting length"))?as usize;
        if !(2..=INLINE_POSTING_MAX).contains(&len)||b.len()!=1+len*8||len as u64>i.entries{return Err(Error::Corrupt("small numeric posting descriptor"));}
        let ids=b[1..].chunks_exact(8).map(|x|u64::from_le_bytes(x.try_into().unwrap())).collect::<Vec<_>>();
        numeric_inline(&ids)
    }
}
fn numeric_bucket_encode(b:NumericBucket)->Vec<u8>{
    match b{
        NumericBucket::Single(id)=>id.to_le_bytes().to_vec(),
        NumericBucket::Tree(p)=>posting_encode(p).to_vec(),
        NumericBucket::Small{len,ids}=>{let mut out=Vec::with_capacity(1+len as usize*8);out.push(len);for id in &ids[..len as usize]{out.extend_from_slice(&id.to_le_bytes());}out}
    }
}
fn numeric_bucket_for(db:&mut Db,m:Meta,i:&IndexInfo,key:u64)->Result<Option<NumericBucket>>{
    db.get_at(index_meta(m,i),key)?.map(|b|numeric_bucket_decode(&b,m,i)).transpose()
}
fn numeric_small_ids(db:&mut Db,m:Meta,b:NumericBucket)->Result<Vec<u64>>{
    match b{
        NumericBucket::Single(id)=>Ok(vec![id]),
        NumericBucket::Small{len,ids}=>Ok(ids[..len as usize].to_vec()),
        NumericBucket::Tree(p) if p.count<=INLINE_POSTING_MAX as u64=>{
            let mut cursor=db.cursor_at(posting_meta(m,p))?;
            let mut out=Vec::with_capacity(p.count as usize);
            while let Some(item)=cursor.next(){let (id,bytes)=item?;
                if !bytes.is_empty()||out.len()>=p.count as usize{return Err(Error::Corrupt("legacy small posting payload/count"));}
                out.push(id);
            }
            if out.len()!=p.count as usize{return Err(Error::Corrupt("legacy small posting count"));}
            Ok(out)
        }
        _=>Err(Error::Corrupt("not a small numeric posting"))
    }
}
fn check_posting_member(db:&mut Db,m:Meta,i:&IndexInfo,key:u64,id:u64)->Result<()>{
    match numeric_bucket_for(db,m,i,key)?.ok_or(Error::Corrupt("missing posting for indexed value"))?{
        NumericBucket::Single(existing)=>if existing!=id{return Err(Error::Corrupt("singleton posting missing row ID"));},
        NumericBucket::Small{len,ids}=>if ids[..len as usize].binary_search(&id).is_err(){return Err(Error::Corrupt("small posting missing row ID"));},
        NumericBucket::Tree(p)=>{let member=db.get_at(posting_meta(m,p),id)?.ok_or(Error::Corrupt("posting missing row ID"))?;if !member.is_empty(){return Err(Error::Corrupt("posting row payload must be empty"));}}
    }
    Ok(())
}
fn checked_deferred_member<'a>(states:&'a mut BTreeMap<(usize,u64,u64),(bool,bool)>,db:&mut Db,m:Meta,i:&IndexInfo,idx:usize,key:u64,id:u64)->Result<&'a mut (bool,bool)>{
    use std::collections::btree_map::Entry;
    match states.entry((idx,key,id)){
        Entry::Occupied(o)=>Ok(o.into_mut()),
        Entry::Vacant(v)=>{
            let present=match numeric_bucket_for(db,m,i,key)?{
                None=>false,Some(NumericBucket::Single(existing))=>existing==id,
                Some(NumericBucket::Small{len,ids})=>ids[..len as usize].binary_search(&id).is_ok(),
                Some(NumericBucket::Tree(p))=>match db.get_at(posting_meta(m,p),id)?{
                    None=>false,Some(data) if data.is_empty()=>true,
                    Some(_)=>return Err(Error::Corrupt("posting member payload must be empty")),
                },
            };
            Ok(v.insert((present,present)))
        }
    }
}
fn mutate_posting(tx:&mut Tx<'_>,cat:&mut Meta,i:&mut IndexInfo,key:u64,remove:Option<u64>,adds:&[u64])->Result<()>{
    mutate_posting_many(tx,cat,i,key,remove.as_slice(),adds)
}
fn mutate_posting_many(tx:&mut Tx<'_>,cat:&mut Meta,i:&mut IndexInfo,key:u64,removes:&[u64],adds:&[u64])->Result<()>{
    let (before,after)=build_posting_after(tx,cat,i,key,removes,adds)?;
    cat.pages=tx.m.pages;tx.m=index_meta(*cat,i);
    tx.with_rel_reuse_role(crate::RelReuseRole::NumericPosting,|tx|{
        if let Some(bucket)=after{tx.put(key,&numeric_bucket_encode(bucket))?;}
        else if before.is_none()||!tx.delete(key)?{return Err(Error::Corrupt("posting empty value missing"));}
        tx.flush_staged()
    })?;
    i.root=tx.m.root;i.distinct_values=tx.m.count;
    i.entries=i.entries.checked_sub(removes.len() as u64).and_then(|n|n.checked_add(adds.len() as u64)).ok_or(Error::Corrupt("posting entry count overflow"))?;
    cat.pages=tx.m.pages;tx.m=*cat;
    Ok(())
}
/// Materialize only a changed child posting, leaving the original parent
/// descriptor untouched. All caller-owned deltas refer to distinct keys.
fn build_posting_after(tx:&mut Tx<'_>,cat:&mut Meta,i:&IndexInfo,key:u64,removes:&[u64],adds:&[u64])->Result<(Option<NumericBucket>,Option<NumericBucket>)>{
    let before=numeric_bucket_for(tx.db,*cat,i,key)?;
    if before.is_none()&&!removes.is_empty(){return Err(Error::Corrupt("posting remove missing value"));}
    let after=tx.with_rel_reuse_role(crate::RelReuseRole::Plain,|tx|{Ok(match before{
        Some(NumericBucket::Tree(p))=>{
            tx.m=posting_meta(*cat,p);
            for &id in removes{
                let existing=tx.get(id)?.ok_or(Error::Corrupt("posting delete missing ID"))?;
                if !existing.is_empty()||!tx.delete(id)?{return Err(Error::Corrupt("posting delete invalid ID"));}
            }
            for id in adds{tx.insert(*id,&[])?;}
            tx.flush_staged()?;
            if tx.m.count==0{None}else if tx.m.count<=INLINE_POSTING_MAX as u64{
                let p=Posting{root:tx.m.root,count:tx.m.count};Some(numeric_inline(&numeric_small_ids(tx.db,tx.m,NumericBucket::Tree(p))?)?)
            }else{Some(NumericBucket::Tree(Posting{root:tx.m.root,count:tx.m.count}))}
        }
        existing=>{
            let mut ids=if let Some(b)=existing{numeric_small_ids(tx.db,*cat,b)?}else{Vec::new()};
            for &r in removes{let pos=ids.binary_search(&r).map_err(|_|Error::Corrupt("inline delete missing ID"))?;ids.remove(pos);}
            ids.extend_from_slice(adds);ids.sort_unstable();
            if ids.windows(2).any(|w|w[0]==w[1]){return Err(Error::Exists);}
            match ids.len(){
                0=>None,n if n<=INLINE_POSTING_MAX=>Some(numeric_inline(&ids)?),
                _=>{tx.m=Meta{pages:tx.m.pages,root:0,count:0,..*cat};let n=tx.bulk_load_sorted(ids.into_iter().map(|id|Ok((id,[] as [u8;0]))))?;tx.flush_staged()?;Some(NumericBucket::Tree(Posting{root:tx.m.root,count:n}))}
            }
        }
    })})?;
    cat.pages=tx.m.pages;tx.m=*cat;
    Ok((before,after))
}
impl RelTx<'_>{
    // For low-cardinality indexes, stream row-ID-ordered groups directly.
    // Preflight does not write anything and abandons the fast path as soon
    // as more than sixteen distinct keys are seen.
    fn build_postings_low_cardinality(&mut self,t:&TableInfo,i:&mut IndexInfo,source:Meta)->Result<bool>{
        const MAX_GROUP_BUILDERS:usize=16;
        let mut keys=BTreeSet::new();let mut next=Some(0);
        while let Some(start)=next{
            let (batch,following)=row_key_batch(self.tx.db,source,t,i,start)?;
            for (key,_) in batch{keys.insert(key);if keys.len()>MAX_GROUP_BUILDERS{return Ok(false);}}
            next=following;
        }
        let mut groups:BTreeMap<u64,(Vec<u64>,Option<crate::PackedBuilder>)>=keys.into_iter().map(|k|(k,(Vec::with_capacity(INLINE_POSTING_MAX),None))).collect();
        self.tx.m=Meta{pages:self.tx.m.pages,root:0,count:0,..source};
        let mut total=0u64;let mut next=Some(0);
        while let Some(start)=next{
            let (batch,following)=row_key_batch(self.tx.db,source,t,i,start)?;
            for (key,id) in batch{
                let (small,builder)=groups.get_mut(&key).ok_or(Error::Corrupt("low cardinality preflight mismatch"))?;
                if let Some(b)=builder{b.push(&mut self.tx,id,&[])?;}
                else if small.len()<INLINE_POSTING_MAX{
                    if small.last().is_some_and(|x|*x>=id){return Err(Error::Corrupt("unordered low cardinality posting IDs"));}
                    small.push(id);
                }else{
                    let mut b=crate::PackedBuilder::new();
                    for old in small.drain(..){b.push(&mut self.tx,old,&[])?;}
                    b.push(&mut self.tx,id,&[])?;*builder=Some(b);
                }
                total=total.checked_add(1).ok_or(Error::Corrupt("posting total overflow"))?;
            }next=following;
        }
        let mut buckets=Vec::with_capacity(groups.len());let mut verified=0u64;
        for (key,(small,builder)) in groups{
            let bucket=if let Some(b)=builder{
                let count=b.finish(&mut self.tx)?;NumericBucket::Tree(Posting{root:self.tx.m.root,count})
            }else{numeric_inline(&small)?};
            verified=verified.checked_add(bucket.count()).ok_or(Error::Corrupt("posting total overflow"))?;
            buckets.push((key,bucket));
        }
        if total!=verified{return Err(Error::Corrupt("low cardinality posting counts"));}
        self.tx.m=Meta{pages:self.tx.m.pages,root:0,count:0,..source};
        let mut parent=crate::PackedBuilder::new();
        for (key,bucket) in buckets{parent.push(&mut self.tx,key,&numeric_bucket_encode(bucket))?;}
        i.distinct_values=parent.finish(&mut self.tx)?;
        self.tx.flush_staged()?;i.root=self.tx.m.root;i.entries=total;
        self.tx.m=Meta{pages:self.tx.m.pages,..source};Ok(true)
    }
    fn build_postings(&mut self,t:&TableInfo,i:&mut IndexInfo)->Result<()>{
        let source=self.tx.m;
        i.root=0;i.entries=0;i.distinct_values=0;
        if self.build_postings_low_cardinality(t,i,source)?{return Ok(());}
        // Read from a stable table snapshot, spill only fixed-size key/id pairs
        // using the bounded authenticated sorter, and pack each posting tree once.
        let mut sorter=crate::sql::IndexPairSorter::new(self.tx.db.cache_pages.saturating_add(self.tx.db.dirty_budget_pages).saturating_mul(self.tx.m.ps as usize));
        let mut next=Some(0);
        while let Some(start)=next{
            let(keys,following)=row_key_batch(self.tx.db,source,t,i,start)?;
            for(key,id) in keys{sorter.push(key,id)?;}
            next=following;
        }
        let mut parent=crate::PackedBuilder::new();
        let mut child=crate::PackedBuilder::new();
        let mut pending=Vec::with_capacity(INLINE_POSTING_MAX);
        let mut tree_group=false;
        let mut current=None;
        let mut last=None;
        let mut total=0u64;
        self.tx.m=Meta{pages:self.tx.m.pages,root:0,count:0,..source};
        sorter.finish(|key,id|{
            if last.is_some_and(|p|p>=(key,id)){return Err(Error::Corrupt("non-increasing posting build pair"));}
            last=Some((key,id));
            if let Some(k)=current{
                if k!=key{
                    let bucket=if tree_group{
                        let n=std::mem::replace(&mut child,crate::PackedBuilder::new()).finish(&mut self.tx)?;
                        NumericBucket::Tree(Posting{root:self.tx.m.root,count:n})
                    }else{numeric_inline(&pending)?};
                    pending.clear();tree_group=false;
                    parent.push(&mut self.tx,k,&numeric_bucket_encode(bucket))?;
                    self.tx.m=Meta{pages:self.tx.m.pages,root:0,count:0,..source};
                }
            }
            if tree_group{child.push(&mut self.tx,id,&[])?;}
            else if pending.len()<INLINE_POSTING_MAX{pending.push(id);}
            else{
                for first in pending.drain(..){child.push(&mut self.tx,first,&[])?;}
                child.push(&mut self.tx,id,&[])?;tree_group=true;
            }
            current=Some(key);
            total=total.checked_add(1).ok_or(Error::Corrupt("posting entry count overflow"))?;
            Ok(())
        })?;
        if let Some(k)=current{
            let bucket=if tree_group{let n=child.finish(&mut self.tx)?;NumericBucket::Tree(Posting{root:self.tx.m.root,count:n})}else{numeric_inline(&pending)?};
            parent.push(&mut self.tx,k,&numeric_bucket_encode(bucket))?;
        }
        self.tx.m=Meta{pages:self.tx.m.pages,root:0,count:0,..source};
        i.distinct_values=parent.finish(&mut self.tx)?;
        self.tx.flush_staged()?;
        i.root=self.tx.m.root;i.entries=total;
        self.tx.m=Meta{pages:self.tx.m.pages,..source};
        Ok(())
    }
}
fn covering_projection(db:&mut Db,m:Meta,t:&TableInfo,index:&str,key_value:&Value,names:&[String])->Result<Option<Vec<Value>>>{
    let name=ident(index)?;
    let i=t.indexes.iter().find(|i|i.name==name&&!i.included.is_empty()).ok_or(Error::Invalid("covering index not found"))?;
    if names.is_empty()||names.len()>MAX_COLUMNS+1{return Err(Error::Invalid("covering projection count"));}
    // None = implicit primary ID, Some(usize::MAX) = index search key, other = INCLUDE position.
    let positions=names.iter().map(|name|{
        if name=="id"{return Ok(None);}
        let col=t.schema.column_index(name)? as u16;
        if col==i.column{return Ok(Some(usize::MAX));}
        i.included.iter().position(|x|*x==col).map(Some).ok_or(Error::Invalid("projection is not covered"))
    }).collect::<Result<Vec<_>>>()?;
    let Some(key)=numeric_key(key_value,t.schema.columns[i.column as usize].data_type)? else{return Ok(None);};
    let Some(bytes)=db.get_at(index_meta(m,i),key)? else{return Ok(None);};
    // Actual index-only read: no table_meta/get_at on the row tree.
    let row=cover_decode(t,i,&bytes)?;
    let payload=positions.iter().try_fold(64usize,|n,pos|{
        let len=match pos{Some(p)if *p!=usize::MAX=>match &row.values[*p]{Value::Text(s)=>s.len(),Value::Blob(b)=>b.len(),Value::Json(j)=>j.as_bytes().len(),Value::Uuid(_)=>16,Value::Decimal(_)=>17,_=>8},_=>8};
        n.checked_add(len).and_then(|n|n.checked_add(64)).ok_or(Error::Invalid("covering result size overflow"))
    })?;
    if payload>1024*1024{return Err(Error::Invalid("covering projected result exceeds 1 MiB"));}
    Ok(Some(positions.into_iter().map(|p|match p{None=>Value::Unsigned(row.id),Some(usize::MAX)=>key_value.clone(),Some(i)=>row.values[i].clone()}).collect()))
}
impl RelTx<'_>{
    pub fn lookup_covering(&mut self,table:&str,index:&str,key:&Value,names:&[String])->Result<Option<Vec<Value>>>{
        let t=self.find(table)?;covering_projection(self.tx.db,self.tx.m,&t,index,key,names)
    }
}
impl RelDb{
    pub fn lookup_covering(&mut self,table:&str,index:&str,key:&Value,names:&[String])->Result<Option<Vec<Value>>>{
        let t=self.table(table)?;let m=self.db.m;covering_projection(&mut self.db,m,&t,index,key,names)
    }
}
fn scan_partial_numeric(db:&mut Db,m:Meta,t:&TableInfo,index:&str,value:&Value,mut visit:impl FnMut(Row)->Result<bool>)->Result<()>{
    let name=ident(index)?;
    let i=t.indexes.iter().find(|i|i.name==name&&i.predicate.is_some()&&i.key_kind==IndexKeyKind::Numeric).ok_or(Error::Invalid("partial numeric index not found"))?;
    let Some(key)=numeric_key(value,t.schema.columns[i.column as usize].data_type)? else{return Ok(());};
    if i.unique{
        if let Some(b)=db.get_at(index_meta(m,i),key)?{
            let id=payload_id(&b)?;let raw=db.get_at(table_meta(m,t),id)?.ok_or(Error::Corrupt("partial index row missing"))?;
            let row=decode_checked_row(&t,id,&raw)?;
            if row_key(t,i,Some(&row))?!=Some(key){return Err(Error::Corrupt("partial index eligibility/key mismatch"));}
            visit(row)?;
        }
    }else if let Some(p)=numeric_bucket_for(db,m,i,key)?{visit_numeric_bucket(db,m,t,i,key,p,&mut visit)?;}
    Ok(())
}
impl RelTx<'_>{
    pub fn scan_partial_eq(&mut self,table:&str,index:&str,value:&Value,visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        let t=self.find(table)?;scan_partial_numeric(self.tx.db,self.tx.m,&t,index,value,visit)
    }
}
impl RelDb{
    pub fn scan_partial_eq(&mut self,table:&str,index:&str,value:&Value,visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        let t=self.table(table)?;let m=self.db.m;scan_partial_numeric(&mut self.db,m,&t,index,value,visit)
    }
}
fn posting_batch(db:&mut Db,m:Meta,i:&IndexInfo,start:u64,high:u64)->Result<(Vec<(u64,NumericBucket)>,Option<u64>)>{
    let mut items=Vec::with_capacity(INDEX_BATCH);
    if i.root!=0&&start<=high{
        db.walk(i.root,m.pages,0,start,high,&mut|key,b|{
            items.push((key,numeric_bucket_decode(b,m,i)?));Ok(items.len()<INDEX_BATCH)
        })?;
    }
    let next=if items.len()==INDEX_BATCH{items.last().and_then(|(key,_)|key.checked_add(1)).filter(|k|*k<=high)}else{None};
    Ok((items,next))
}
fn verify_postings(db:&mut Db,m:Meta,t:&TableInfo,i:&IndexInfo)->Result<()>{
    let distinct=if i.root==0{0}else{db.verify_tree(i.root,0,None,None,&mut|_,b|{numeric_bucket_decode(b,m,i)?;Ok(())})?.0};
    if distinct!=i.distinct_values{return Err(Error::Corrupt("distinct index count mismatch"));}
    let mut next=Some(0);let mut total=0u64;
    while let Some(lo)=next{
        let(items,following)=posting_batch(db,m,i,lo,u64::MAX)?;
        for (_,p) in items{
            let n=match p{NumericBucket::Single(_)=>1,NumericBucket::Small{len,..}=>u64::from(len),NumericBucket::Tree(p)=>{
                let n=db.verify_tree(p.root,0,None,None,&mut|_,b|if b.is_empty(){Ok(())}else{Err(Error::Corrupt("posting row payload must be empty"))})?.0;
                if n!=p.count{return Err(Error::Corrupt("posting tree count mismatch"));}n
            }};
            total=total.checked_add(n).ok_or(Error::Corrupt("posting total overflow"))?;
        }
        next=following;
    }
    if total!=i.entries{return Err(Error::Corrupt("posting total count mismatch"));}
    let mut count=0u64;let mut lo=Some(0);
    while let Some(start)=lo{
        let(keys,next)=row_key_batch(db,m,t,i,start)?;
        for (key,id) in keys{check_posting_member(db,m,i,key,id)?;count=count.checked_add(1).ok_or(Error::Corrupt("posting count overflow"))?;}
        lo=next;
    }
    if count!=total{return Err(Error::Corrupt("extra posting entries"));}
    Ok(())
}
fn visit_posting(db:&mut Db,m:Meta,t:&TableInfo,i:&IndexInfo,key:u64,p:Posting,visit:&mut impl FnMut(Row)->Result<bool>)->Result<bool>{
    let mut lo=Some(0);
    let mut seen=0u64;
    while let Some(start)=lo{
        let mut ids=Vec::with_capacity(INDEX_BATCH);
        db.walk(p.root,m.pages,0,start,u64::MAX,&mut|id,b|{
            if !b.is_empty(){return Err(Error::Corrupt("posting row payload must be empty"));}
            ids.push(id);Ok(ids.len()<INDEX_BATCH)
        })?;
        lo=if ids.len()==INDEX_BATCH{ids.last().and_then(|k|k.checked_add(1))}else{None};
        for id in ids{
            let bytes=db.get_at(table_meta(m,t),id)?.ok_or(Error::Corrupt("posting points to missing row"))?;
            let row=decode_checked_row(&t,id,&bytes)?;
            let valid=if i.key_kind==IndexKeyKind::FullTextHash{fulltext_keys(i,Some(&row))?.contains(&key)}else{row_key(t,i,Some(&row))?==Some(key)};
            if !valid{return Err(Error::Corrupt("posting row key mismatch"));}
            seen=seen.checked_add(1).ok_or(Error::Corrupt("posting count overflow"))?;
            if seen>p.count{return Err(Error::Corrupt("posting count mismatch"));}
            if !visit(row)?{return Ok(false);}
        }
    }
    if seen!=p.count{return Err(Error::Corrupt("posting count mismatch"));}
    Ok(true)
}
fn visit_numeric_bucket(db:&mut Db,m:Meta,t:&TableInfo,i:&IndexInfo,key:u64,p:NumericBucket,visit:&mut impl FnMut(Row)->Result<bool>)->Result<bool>{
    match p{
        NumericBucket::Tree(p)=>visit_posting(db,m,t,i,key,p,visit),
        inline=>{
            for id in numeric_small_ids(db,m,inline)?{
                let b=db.get_at(table_meta(m,t),id)?.ok_or(Error::Corrupt("inline posting points to missing row"))?;
                let r=decode_checked_row(t,id,&b)?;
                let valid=if i.key_kind==IndexKeyKind::FullTextHash{fulltext_keys(i,Some(&r))?.contains(&key)}else{row_key(t,i,Some(&r))?==Some(key)};
                if !valid{return Err(Error::Corrupt("inline posting row key mismatch"));}
                if !visit(r)?{return Ok(false);}
            }
            Ok(true)
        }
    }
}
pub(crate) fn scan_postings(db:&mut Db,m:Meta,t:&TableInfo,column:&str,low:u64,high:u64,mut visit:impl FnMut(Row)->Result<bool>)->Result<()>{
    let col=t.schema.column_index(column)?;
    let i=t.indexes.iter().find(|i|i.predicate.is_none()&&i.included.is_empty()&&!i.unique&&i.key_kind==IndexKeyKind::Numeric&&i.column as usize==col).ok_or(Error::Invalid("column has no nonunique numeric index"))?;
    let mut next=Some(low);
    while let Some(start)=next{
        let (items,following)=posting_batch(db,m,i,start,high)?;
        for (key,p) in items{
            if !visit_numeric_bucket(db,m,t,i,key,p,&mut visit)?{return Ok(());}
        }
        next=following;
    }
    Ok(())
}
impl RelDb{
    /// Numeric nonunique equality/range access in value then full u64 row-ID order.
    pub fn scan_posting_range(&mut self,table:&str,column:&str,low:&Value,high:&Value,visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        let t=self.table(table)?;let ty=t.schema.columns[t.schema.column_index(column)?].data_type;
        let lo=encode_index_bound(low,ty)?;let hi=encode_index_bound(high,ty)?;
        let m=self.db.m;scan_postings(&mut self.db,m,&t,column,lo,hi,visit)
    }
}
impl RelTx<'_>{
    pub(crate) fn scan_posting_encoded(&mut self,table:&str,column:&str,lo:u64,hi:u64,visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        let t=self.find(table)?;scan_postings(self.tx.db,self.tx.m,&t,column,lo,hi,visit)
    }
}

/// Scan a complete, nonnullable ordinary numeric posting index in
/// descending value AND descending full row ID order. This enables a
/// bounded top-N query to avoid scanning every large row.
impl RelTx<'_>{
    pub(crate) fn group_numeric_index(&mut self,t:&TableInfo,column:usize,mut visit:impl FnMut(Value,u64)->Result<()>)->Result<bool>{
        self.ensure()?;
        let Some(i)=t.indexes.iter().find(|i|i.column as usize==column&&!i.unique&&i.predicate.is_none()&&i.included.is_empty()&&i.key_kind==IndexKeyKind::Numeric)else{return Ok(false);};
        let ty=t.schema.columns[column].data_type;
        let m=self.tx.m;let mut next=Some(0);let mut total=0u64;let mut distinct=0u64;
        if i.entries>t.rows||i.distinct_values>i.entries{return Err(Error::Corrupt("group index cardinality"));}
        if i.root!=0{
            while let Some(start)=next{
                let (items,following)=posting_batch(self.tx.db,m,i,start,u64::MAX)?;
                for (key,bucket) in items{
                    let count=bucket.count();
                    total=total.checked_add(count).ok_or(Error::Corrupt("group index count overflow"))?;
                    distinct=distinct.checked_add(1).ok_or(Error::Corrupt("group index distinct overflow"))?;
                    if total>i.entries||distinct>i.distinct_values{return Err(Error::Corrupt("group index count mismatch"));}
                    let value=match ty{
                        Type::Integer=>Value::Integer((key^(1u64<<63))as i64),
                        Type::Unsigned=>Value::Unsigned(key),
                        Type::Date=>Value::Date(Date::new(i32::try_from((key^(1u64<<63))as i64).map_err(|_|Error::Corrupt("index date"))?).map_err(|_|Error::Corrupt("index date"))?),
                        Type::Time=>Value::Time(Time::new(key).map_err(|_|Error::Corrupt("index time"))?),
                        Type::Timestamp=>Value::Timestamp(Timestamp::new((key^(1u64<<63))as i64).map_err(|_|Error::Corrupt("index timestamp"))?),
                        _=>return Err(Error::Corrupt("index group type")),
                    };
                    visit(value,count)?;
                }next=following;
            }
        }
        if total!=i.entries||distinct!=i.distinct_values{return Err(Error::Corrupt("group index totals"));}
        let nulls=t.rows-total;
        if nulls!=0{if !t.schema.columns[column].nullable{return Err(Error::Corrupt("missing non-null indexed rows"));}visit(Value::Null,nulls)?;}
        Ok(true)
    }
    pub(crate) fn scan_posting_desc(&mut self,table:&str,index:&str,mut visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        self.ensure()?;
        let t=self.find(table)?;let m=self.tx.m;let db=&mut *self.tx.db;
        let i=t.indexes.iter().find(|i|i.name==index&&!i.unique&&i.predicate.is_none()&&i.included.is_empty()&&i.key_kind==IndexKeyKind::Numeric).ok_or(Error::Invalid("ordered posting index unavailable"))?;
        if t.schema.columns[i.column as usize].nullable||i.entries!=t.rows{return Err(Error::Corrupt("ordered posting index incomplete"));}
        if i.root==0{return if t.rows==0{Ok(())}else{Err(Error::Corrupt("missing ordered index root"))};}
        let mut upper=Some(u64::MAX);let mut all_seen=0u64;
        while let Some(hi)=upper{
            let mut items=Vec::with_capacity(INDEX_BATCH);
            db.walk_reverse(i.root,m.pages,0,0,hi,&mut|key,b|{
                items.push((key,numeric_bucket_decode(b,m,i)?));Ok(items.len()<INDEX_BATCH)
            })?;
            upper=if items.len()==INDEX_BATCH{items.last().and_then(|(key,_)|key.checked_sub(1))}else{None};
            for (key,bucket) in items{
                let p=match bucket{
                    NumericBucket::Tree(p)=>p,
                    inline=>{
                        for id in numeric_small_ids(db,m,inline)?.into_iter().rev(){
                            let raw=db.get_at(table_meta(m,&t),id)?.ok_or(Error::Corrupt("ordered inline posting row missing"))?;
                            let row=decode_checked_row(&t,id,&raw)?;
                            if row_key(&t,i,Some(&row))?!=Some(key){return Err(Error::Corrupt("ordered inline posting key mismatch"));}
                            all_seen=all_seen.checked_add(1).ok_or(Error::Corrupt("index count overflow"))?;
                            if all_seen>i.entries{return Err(Error::Corrupt("ordered inline count mismatch"));}
                            if !visit(row)?{return Ok(());}
                        }
                        continue;
                    }
                };
                let mut id_upper=Some(u64::MAX);let mut seen=0u64;
                while let Some(hi)=id_upper{
                    let mut ids=Vec::with_capacity(INDEX_BATCH);
                    db.walk_reverse(p.root,m.pages,0,0,hi,&mut|id,b|{
                        if !b.is_empty(){return Err(Error::Corrupt("posting row payload must be empty"));}
                        ids.push(id);Ok(ids.len()<INDEX_BATCH)
                    })?;
                    id_upper=if ids.len()==INDEX_BATCH{ids.last().and_then(|k|k.checked_sub(1))}else{None};
                    for id in ids{
                        let raw=db.get_at(table_meta(m,&t),id)?.ok_or(Error::Corrupt("ordered posting row missing"))?;
                        let row=decode_checked_row(&t,id,&raw)?;
                        if row_key(&t,i,Some(&row))?!=Some(key){return Err(Error::Corrupt("ordered posting row key mismatch"));}
                        seen=seen.checked_add(1).ok_or(Error::Corrupt("posting count overflow"))?;
                        all_seen=all_seen.checked_add(1).ok_or(Error::Corrupt("index count overflow"))?;
                        if seen>p.count||all_seen>i.entries{return Err(Error::Corrupt("ordered posting count mismatch"));}
                        if !visit(row)?{return Ok(());}
                    }
                }
                if seen!=p.count{return Err(Error::Corrupt("ordered posting count mismatch"));}
            }
        }
        if all_seen!=i.entries{return Err(Error::Corrupt("ordered index total mismatch"));}
        Ok(())
    }
}
/// Standard RustCrypto BLAKE2b-512 truncated to 64 bits for B+ routing only.
/// Exact text bytes are always checked in the fetched row. Unit tests reduce
/// routing width deliberately so collision-handling paths are exercised;
/// integration/release builds use the full 64-bit routing key.
fn text_hash(s:&str)->u64{
    use blake2::{Blake2b512,Digest};
    let digest=Blake2b512::digest(s.as_bytes());
    let full=u64::from_le_bytes(digest[..8].try_into().unwrap());
    #[cfg(test)] { full & 255 }
    #[cfg(not(test))] { full }
}
// Hash buckets preserve legacy singleton/tree/fixed-small encodings. Medium
// groups use bounded positive delta varints, with a tree fallback for sparse
// IDs or larger counts. This is independent of a specific data distribution.
const HASH_DELTA_MAX_IDS:usize=128;
const HASH_DELTA_MAX_BYTES:usize=256;
#[derive(Clone,Copy,Debug)]
enum TextBucket{
    Single(u64),Small{len:u8,ids:[u64;INLINE_POSTING_MAX]},
    Delta{count:u8,len:u16,bytes:[u8;HASH_DELTA_MAX_BYTES]},Tree(Posting),
}
impl TextBucket{fn count(self)->u64{match self{Self::Single(_)=>1,Self::Small{len,..}=>u64::from(len),Self::Delta{count,..}=>u64::from(count),Self::Tree(p)=>p.count}}}
fn hash_put_var(out:&mut Vec<u8>,mut n:u64){while n>=128{out.push((n as u8&127)|128);n>>=7;}out.push(n as u8);}
fn hash_read_var(b:&mut &[u8])->Result<u64>{
    let mut n=0u64;
    for i in 0..10{
        let x=take(b,1)?[0];
        if i==9&&x>1{return Err(Error::Corrupt("hash posting varint overflow"));}
        n|=u64::from(x&127)<<(i*7);
        if x&128==0{if i>0&&x==0{return Err(Error::Corrupt("noncanonical hash posting varint"));}return Ok(n);}
    }
    Err(Error::Corrupt("unterminated hash posting varint"))
}
fn hash_delta_walk(count:usize,mut b:&[u8],mut visit:impl FnMut(u64))->Result<()>{
    if !(INLINE_POSTING_MAX+1..=HASH_DELTA_MAX_IDS).contains(&count)||b.len()>HASH_DELTA_MAX_BYTES{return Err(Error::Corrupt("hash delta bounds"));}
    let mut id=hash_read_var(&mut b)?;visit(id);
    for _ in 1..count{
        let d=hash_read_var(&mut b)?;
        if d==0{return Err(Error::Corrupt("zero hash posting delta"));}
        id=id.checked_add(d).ok_or(Error::Corrupt("hash posting ID overflow"))?;visit(id);
    }
    if !b.is_empty(){return Err(Error::Corrupt("hash posting trailing bytes"));}
    Ok(())
}
fn hash_delta_ids(count:usize,b:&[u8])->Result<Vec<u64>>{
    let mut ids=Vec::new();hash_delta_walk(count,b,|id|ids.push(id))?;Ok(ids)
}
fn text_inline(ids:&[u64])->Result<Option<TextBucket>>{
    if ids.is_empty()||ids.windows(2).any(|w|w[0]>=w[1]){return Err(Error::Corrupt("invalid inline hash posting IDs"));}
    if ids.len()==1{return Ok(Some(TextBucket::Single(ids[0])));}
    if ids.len()<=INLINE_POSTING_MAX{let mut out=[0;INLINE_POSTING_MAX];out[..ids.len()].copy_from_slice(ids);return Ok(Some(TextBucket::Small{len:ids.len()as u8,ids:out}));}
    if ids.len()>HASH_DELTA_MAX_IDS{return Ok(None);}
    let mut encoded=Vec::with_capacity(HASH_DELTA_MAX_BYTES);
    hash_put_var(&mut encoded,ids[0]);
    for w in ids.windows(2){hash_put_var(&mut encoded,w[1]-w[0]);if encoded.len()>HASH_DELTA_MAX_BYTES{return Ok(None);}}
    let mut bytes=[0;HASH_DELTA_MAX_BYTES];bytes[..encoded.len()].copy_from_slice(&encoded);
    Ok(Some(TextBucket::Delta{count:ids.len()as u8,len:encoded.len()as u16,bytes}))
}
fn text_bounded_ids(db:&mut Db,m:Meta,b:TextBucket)->Result<Vec<u64>>{
    match b{
        TextBucket::Single(id)=>Ok(vec![id]),
        TextBucket::Small{len,ids}=>Ok(ids[..len as usize].to_vec()),
        TextBucket::Delta{count,len,bytes}=>hash_delta_ids(count as usize,&bytes[..len as usize]),
        TextBucket::Tree(p) if p.count<=HASH_DELTA_MAX_IDS as u64=>{
            let mut cursor=db.cursor_at(posting_meta(m,p))?;
            let mut out=Vec::with_capacity(p.count as usize);
            for item in &mut cursor{let (id,b)=item?;if !b.is_empty()||out.len()>=p.count as usize{return Err(Error::Corrupt("legacy hash posting payload/count"));}out.push(id);}
            if out.len()!=p.count as usize||out.windows(2).any(|w|w[0]>=w[1]){return Err(Error::Corrupt("legacy hash posting order/count"));}
            Ok(out)
        }
        _=>Err(Error::Corrupt("not a bounded hash posting")),
    }
}
fn visit_text_bucket(db:&mut Db,m:Meta,t:&TableInfo,i:&IndexInfo,key:u64,bucket:TextBucket,visit:&mut impl FnMut(Row)->Result<bool>)->Result<bool>{
    match bucket{
        TextBucket::Tree(p)=>visit_posting(db,m,t,i,key,p,visit),
        inline=>{
            for id in text_bounded_ids(db,m,inline)?{
                let raw=db.get_at(table_meta(m,t),id)?.ok_or(Error::Corrupt("inline hash posting points to missing row"))?;
                let r=decode_checked_row(t,id,&raw)?;
                let valid=if i.key_kind==IndexKeyKind::FullTextHash{fulltext_keys(i,Some(&r))?.contains(&key)}else{row_key(t,i,Some(&r))?==Some(key)};
                if !valid{return Err(Error::Corrupt("inline hash posting row key mismatch"));}
                if !visit(r)?{return Ok(false);}
            }
            Ok(true)
        }
    }
}
fn text_bucket_encode(b:TextBucket)->Vec<u8>{
    match b{
        TextBucket::Single(id)=>{let mut b=vec![0];b.extend_from_slice(&id.to_le_bytes());b},
        TextBucket::Tree(p)=>{let mut b=vec![1];b.extend_from_slice(&posting_encode(p));b},
        TextBucket::Small{len,ids}=>{let mut b=Vec::with_capacity(2+8*len as usize);b.extend_from_slice(&[2,len]);for id in &ids[..len as usize]{b.extend_from_slice(&id.to_le_bytes());}b},
        TextBucket::Delta{count,len,bytes}=>{let mut b=Vec::with_capacity(2+len as usize);b.extend_from_slice(&[3,count]);b.extend_from_slice(&bytes[..len as usize]);b},
    }
}
fn text_bucket_decode(b:&[u8],m:Meta,index:&IndexInfo)->Result<TextBucket>{
    match b.first(){
        Some(0) if b.len()==9=>Ok(TextBucket::Single(payload_id(&b[1..])?)),
        Some(1) if b.len()==17=>{let p=posting_decode(&b[1..],m,index)?;if p.count<2{return Err(Error::Corrupt("noncanonical text multi bucket"));}Ok(TextBucket::Tree(p))},
        Some(2) if b.len()>=2=>{
            let n=b[1]as usize;
            if !(2..=INLINE_POSTING_MAX).contains(&n)||b.len()!=2+8*n||n as u64>index.entries{return Err(Error::Corrupt("small hash posting descriptor"));}
            let ids=b[2..].chunks_exact(8).map(|x|u64::from_le_bytes(x.try_into().unwrap())).collect::<Vec<_>>();
            text_inline(&ids)?.ok_or(Error::Corrupt("small hash posting shape"))
        },
        Some(3) if b.len()>=2=>{
            let count=b[1]as usize;
            if count as u64>index.entries{return Err(Error::Corrupt("hash delta posting count exceeds index"));}
            hash_delta_walk(count,&b[2..],|_|{})?;
            let mut bytes=[0;HASH_DELTA_MAX_BYTES];bytes[..b.len()-2].copy_from_slice(&b[2..]);
            Ok(TextBucket::Delta{count:count as u8,len:(b.len()-2)as u16,bytes})
        },
        _=>Err(Error::Corrupt("invalid text hash bucket")),
    }
}
fn text_bucket_for(db:&mut Db,m:Meta,i:&IndexInfo,key:u64)->Result<Option<TextBucket>>{
    db.get_at(index_meta(m,i),key)?.map(|b|text_bucket_decode(&b,m,i)).transpose()
}
fn check_text_member(db:&mut Db,m:Meta,i:&IndexInfo,key:u64,id:u64)->Result<()>{
    match text_bucket_for(db,m,i,key)?.ok_or(Error::Corrupt("missing text hash bucket"))?{
        TextBucket::Single(found) if found==id=>Ok(()),
        TextBucket::Single(_)=>Err(Error::Corrupt("wrong singleton text row ID")),
        TextBucket::Small{len,ids}=>if ids[..len as usize].binary_search(&id).is_ok(){Ok(())}else{Err(Error::Corrupt("missing inline hash posting row ID"))},
        TextBucket::Delta{count,len,bytes}=>{let mut found=false;hash_delta_walk(count as usize,&bytes[..len as usize],|x|found|=x==id)?;if found{Ok(())}else{Err(Error::Corrupt("missing delta hash posting row ID"))}},
        TextBucket::Tree(p)=>{
            let b=db.get_at(posting_meta(m,p),id)?.ok_or(Error::Corrupt("missing text posting row ID"))?;
            if b.is_empty(){Ok(())}else{Err(Error::Corrupt("text posting payload not empty"))}
        }
    }
}
/// Scan a single physical hash bucket. Return only exact UTF-8 equality matches,
/// not raw hash hits; streaming membership handles collisions without giant lists.
pub(crate) fn scan_text(db:&mut Db,m:Meta,t:&TableInfo,column:&str,value:&Value,visit:impl FnMut(Row)->Result<bool>)->Result<()>{
    let col=t.schema.column_index(column)?;
    let i=t.indexes.iter().find(|i|i.key_kind==IndexKeyKind::TextHash&&i.column as usize==col).ok_or(Error::Invalid("column has no text equality index"))?;
    scan_text_index(db,m,t,i,value,visit)
}
fn scan_text_index(db:&mut Db,m:Meta,t:&TableInfo,i:&IndexInfo,value:&Value,visit:impl FnMut(Row)->Result<bool>)->Result<()>{
    scan_hash_index(db,m,t,i,&[value],visit)
}
fn typed_component(v:&Value,ty:Type)->bool{
    matches!((v,ty),(Value::Null,_)|(Value::Integer(_),Type::Integer)|(Value::Unsigned(_),Type::Unsigned)|(Value::Real(_),Type::Real)|(Value::Boolean(_),Type::Boolean)|(Value::Text(_),Type::Text)|(Value::Blob(_),Type::Blob)|(Value::Uuid(_),Type::Uuid)|(Value::Decimal(_),Type::Decimal)|(Value::Date(_),Type::Date)|(Value::Time(_),Type::Time)|(Value::Timestamp(_),Type::Timestamp)|(Value::Json(_),Type::Json))
}
fn tuple_hash<'a>(values:impl Iterator<Item=&'a Value>)->Result<Option<u64>>{
    use blake2::{Blake2b512,Digest};
    let mut h=Blake2b512::new();h.update(b"ATOM COMPOSITE TUPLE V1");
    let mut n=0u8;
    for v in values{
        n=n.checked_add(1).ok_or(Error::Invalid("composite tuple size"))?;
        match v{
            Value::Null=>return Ok(None),
            Value::Integer(x)=>{h.update([1]);h.update(x.to_le_bytes());},
            Value::Unsigned(x)=>{h.update([2]);h.update(x.to_le_bytes());},
            Value::Real(x) if x.is_finite()=>{h.update([3]);h.update((if *x==0.{0.}else{*x}).to_le_bytes());},
            Value::Real(_)=>return Err(Error::Invalid("nonfinite composite key")),
            Value::Boolean(x)=>h.update([4,u8::from(*x)]),
            Value::Text(x)=>{h.update([5]);h.update((x.len()as u64).to_le_bytes());h.update(x.as_bytes());},
            Value::Blob(x)=>{h.update([6]);h.update((x.len()as u64).to_le_bytes());h.update(x);},
            Value::Uuid(x)=>{h.update([7]);h.update(x);},
            Value::Decimal(x)=>{h.update([8]);h.update(x.as_bytes());},
            Value::Date(x)=>{h.update([9]);h.update(x.as_bytes());},
            Value::Time(x)=>{h.update([10]);h.update(x.as_bytes());},
            Value::Timestamp(x)=>{h.update([11]);h.update(x.as_bytes());},
            Value::Json(x)=>{h.update([12]);h.update((x.as_bytes().len()as u64).to_le_bytes());h.update(x.as_bytes());},
        }
    }
    h.update([n]);let digest=h.finalize();let full=u64::from_le_bytes(digest[..8].try_into().unwrap());
    #[cfg(test)]{Ok(Some(full&255))}
    #[cfg(not(test))]{Ok(Some(full))}
}
fn scan_hash_index(db:&mut Db,m:Meta,t:&TableInfo,i:&IndexInfo,expected:&[&Value],mut visit:impl FnMut(Row)->Result<bool>)->Result<()>{
    if expected.len()!=i.columns.len()||!i.columns.iter().zip(expected).all(|(c,v)|typed_component(v,t.schema.columns[*c as usize].data_type)){
        return Err(Error::Invalid("hash index tuple type/arity mismatch"));
    }
    let key=match i.key_kind{
        IndexKeyKind::TextHash=>match expected[0]{Value::Null=>None,Value::Text(s)=>Some(text_hash(s)),_=>return Err(Error::Invalid("text hash type"))},
        IndexKeyKind::CompositeHash=>tuple_hash(expected.iter().copied())?,
        _=>return Err(Error::Invalid("not a hash index")),
    };
    let Some(key)=key else{return Ok(());};
    let Some(bucket)=text_bucket_for(db,m,i,key)? else{return Ok(());};
    let matches=|r:&Row|i.columns.iter().zip(expected).all(|(c,v)|&r.values[*c as usize]==*v);
    visit_text_bucket(db,m,t,i,key,bucket,&mut|r|if matches(&r){visit(r)}else{Ok(true)})?;
    Ok(())
}
fn ensure_hash_unique(db:&mut Db,m:Meta,t:&TableInfo,i:&IndexInfo,expected:&[&Value],id:u64)->Result<()>{
    let mut duplicate=false;
    scan_hash_index(db,m,t,i,expected,|r|{if r.id!=id{duplicate=true;Ok(false)}else{Ok(true)}})?;
    if duplicate{Err(Error::Exists)}else{Ok(())}
}
fn scan_fulltext(db:&mut Db,m:Meta,t:&TableInfo,column:&str,query:&str,mut visit:impl FnMut(Row)->Result<bool>)->Result<()>{
    let col=t.schema.column_index(column)?;let expected=crate::fulltext::query(query)?;
    let i=t.indexes.iter().find(|i|i.key_kind==IndexKeyKind::FullTextHash&&i.column as usize==col).ok_or(Error::Invalid("column has no full-text index"))?;
    let key=crate::fulltext::hash(&expected);
    let Some(bucket)=text_bucket_for(db,m,i,key)? else{return Ok(());};
    let exact=|r:&Row|match &r.values[col]{Value::Text(s)=>crate::fulltext::contains(s,&expected),_=>Err(Error::Corrupt("full-text row type"))};
    visit_text_bucket(db,m,t,i,key,bucket,&mut|r|if exact(&r)?{visit(r)}else{Ok(true)})?;
    Ok(())
}
impl RelTx<'_>{
    pub fn scan_fulltext_match(&mut self,table:&str,column:&str,query:&str,visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        let t=self.find(table)?;scan_fulltext(self.tx.db,self.tx.m,&t,column,query,visit)
    }
}
impl RelDb{
    pub fn scan_fulltext_match(&mut self,table:&str,column:&str,query:&str,visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        let t=self.table(table)?;let m=self.db.m;scan_fulltext(&mut self.db,m,&t,column,query,visit)
    }
}
fn scan_composite(db:&mut Db,m:Meta,t:&TableInfo,index:&str,values:&[Value],visit:impl FnMut(Row)->Result<bool>)->Result<()>{
    let name=ident(index)?;
    let i=t.indexes.iter().find(|i|i.key_kind==IndexKeyKind::CompositeHash&&i.name==name).ok_or(Error::Invalid("composite index not found"))?;
    if values.len()!=i.columns.len()||values.len()>MAX_COMPOSITE{return Err(Error::Invalid("composite index tuple arity mismatch"));}
    let bytes=values.iter().try_fold(0usize,|n,v|n.checked_add(match v{Value::Text(s)=>s.len(),Value::Blob(b)=>b.len(),Value::Json(j)=>j.as_bytes().len(),Value::Uuid(_)=>16,Value::Decimal(_)=>17,_=>8}).ok_or(Error::Invalid("composite key bytes overflow")))?;
    if bytes>MAX_VALUE{return Err(Error::Invalid("composite key byte limit"));}
    let expected=values.iter().collect::<Vec<_>>();scan_hash_index(db,m,t,i,&expected,visit)
}
/// Mutate collision-safe hash buckets. Use bounded inline sorted IDs until
/// the bucket exceeds the cap; preserve exact tuple checks in the caller.
fn mutate_text_bucket(tx:&mut Tx<'_>,cat:&mut Meta,i:&mut IndexInfo,key:u64,remove:Option<u64>,adds:&[u64])->Result<()>{
    let before=text_bucket_for(tx.db,*cat,i,key)?;
    if before.is_none()&&(remove.is_some()||adds.is_empty()){return Err(Error::Corrupt("missing hash bucket for mutation"));}
    let after=tx.with_rel_reuse_role(crate::RelReuseRole::Plain,|tx|{Ok(match before{
        Some(TextBucket::Tree(p))=>{
            tx.m=posting_meta(*cat,p);
            if let Some(id)=remove{
                let old=tx.get(id)?.ok_or(Error::Corrupt("hash posting missing removed ID"))?;
                if !old.is_empty()||!tx.delete(id)?{return Err(Error::Corrupt("hash posting delete invalid"));}
            }
            for id in adds{tx.insert(*id,&[])?;}
            tx.flush_staged()?;
            if tx.m.count==0{
                if tx.m.root!=0{tx.db.walk(tx.m.root,tx.m.pages,0,0,u64::MAX,&mut|_,_|Err(Error::Corrupt("hash posting count mismatch")))?;}
                None
            }
            else if tx.m.count<=HASH_DELTA_MAX_IDS as u64{
                let p=Posting{root:tx.m.root,count:tx.m.count};
                Some(text_inline(&text_bounded_ids(tx.db,tx.m,TextBucket::Tree(p))?)?.unwrap_or(TextBucket::Tree(p)))
            }else{Some(TextBucket::Tree(Posting{root:tx.m.root,count:tx.m.count}))}
        }
        existing=>{
            let mut ids=if let Some(b)=existing{text_bounded_ids(tx.db,*cat,b)?}else{Vec::new()};
            if let Some(id)=remove{let pos=ids.binary_search(&id).map_err(|_|Error::Corrupt("inline hash delete missing ID"))?;ids.remove(pos);}
            ids.extend_from_slice(adds);ids.sort_unstable();
            if ids.windows(2).any(|w|w[0]==w[1]){return Err(Error::Corrupt("duplicate hash posting row ID"));}
            if ids.is_empty(){None}
            else if let Some(b)=text_inline(&ids)?{Some(b)}
            else{tx.m=Meta{pages:tx.m.pages,root:0,count:0,..*cat};let count=tx.bulk_load_sorted(ids.into_iter().map(|id|Ok((id,[0u8;0]))))?;tx.flush_staged()?;Some(TextBucket::Tree(Posting{root:tx.m.root,count}))}
        }
    })})?;
    cat.pages=tx.m.pages;tx.m=index_meta(*cat,i);
    tx.with_rel_reuse_role(crate::RelReuseRole::HashPosting,|tx|{
        match after{Some(b)=>tx.put(key,&text_bucket_encode(b))?,None=>{if !tx.delete(key)?{return Err(Error::Corrupt("missing text bucket delete"));}}}
        tx.flush_staged()
    })?;
    i.root=tx.m.root;i.distinct_values=tx.m.count;
    i.entries=i.entries.checked_sub(u64::from(remove.is_some())).and_then(|n|n.checked_add(adds.len() as u64)).ok_or(Error::Corrupt("text index entry count overflow"))?;
    cat.pages=tx.m.pages;tx.m=*cat;Ok(())
}
impl RelTx<'_>{
    fn add_sorted_hash_group(&mut self,source:Meta,cat:&mut Meta,t:&TableInfo,i:&mut IndexInfo,key:u64,ids:&[u64],first_for_hash:bool)->Result<()>{
        if ids.is_empty()||ids.len()>INDEX_BATCH||ids.windows(2).any(|x|x[0]>=x[1]){
            return Err(Error::Corrupt("invalid sorted hash index group"));
        }
        // Globally sorted singleton paths keep the append frontier in bounded COW
        // staging. A repeated key can continue in another bounded row-ID chunk.
        if first_for_hash&&(ids.len()==1||!i.unique){
            if let Some(b)=text_inline(ids)?{
                self.tx.insert(key,&text_bucket_encode(b))?;
                i.entries=i.entries.checked_add(ids.len()as u64).ok_or(Error::Corrupt("hash index count overflow"))?;
                return Ok(());
            }
        }
        self.tx.flush_staged()?;i.root=self.tx.m.root;i.distinct_values=self.tx.m.count;cat.pages=self.tx.m.pages;self.tx.m=*cat;
        if i.unique{
            // Exact tuple validation for duplicates/collisions; never assume hash
            // equality establishes uniqueness, including a key spanning chunks.
            for id in ids{
                let b=self.tx.db.get_at(table_meta(source,t),*id)?.ok_or(Error::Corrupt("missing hash build row"))?;
                let r=decode_checked_row(&t,*id,&b)?;
                let expected=i.columns.iter().map(|c|&r.values[*c as usize]).collect::<Vec<_>>();
                ensure_hash_unique(self.tx.db,*cat,t,i,&expected,*id)?;
                mutate_text_bucket(&mut self.tx,cat,i,key,None,&[*id])?;
            }
        }else{mutate_text_bucket(&mut self.tx,cat,i,key,None,ids)?;}
        self.tx.m=index_meta(*cat,i);Ok(())
    }
    fn build_text(&mut self,t:&TableInfo,i:&mut IndexInfo)->Result<()>{
        let source=self.tx.m;let mut cat=source;
        i.root=0;i.entries=0;i.distinct_values=0;
        // Collect fixed-size pairs from a stable table snapshot, not row values.
        // Spill, if required, uses the same authenticated private external sorter.
        // No index pages are appended until all source rows have been read.
        let mut sorter=crate::sql::IndexPairSorter::new(self.tx.db.cache_pages.saturating_add(self.tx.db.dirty_budget_pages).saturating_mul(self.tx.m.ps as usize));let mut next=Some(0);
        while let Some(start)=next{
            let(keys,following)=row_key_batch(self.tx.db,source,t,i,start)?;
            for (key,id) in keys{sorter.push(key,id)?;}
            next=following;
        }
        self.tx.m=index_meta(cat,i);
        let mut current=None;let mut ids=Vec::with_capacity(INDEX_BATCH);
        let mut last:Option<(u64,u64)>=None;let mut flushed_key=None;
        sorter.finish(|key,id|{
            if last.is_some_and(|p|p>=(key,id)){return Err(Error::Corrupt("non-increasing hash build pair"));}
            last=Some((key,id));
            if current.is_some_and(|k|k!=key)||ids.len()==INDEX_BATCH{
                let k=current.unwrap();self.add_sorted_hash_group(source,&mut cat,t,i,k,&ids,flushed_key!=Some(k))?;flushed_key=Some(k);ids.clear();
            }
            current=Some(key);ids.push(id);Ok(())
        })?;
        if let Some(key)=current{self.add_sorted_hash_group(source,&mut cat,t,i,key,&ids,flushed_key!=Some(key))?;}
        self.tx.flush_staged()?;i.root=self.tx.m.root;i.distinct_values=self.tx.m.count;
        self.tx.m=Meta{pages:self.tx.m.pages,..cat};Ok(())
    }
    pub fn scan_composite_eq(&mut self,table:&str,index:&str,values:&[Value],visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        let t=self.find(table)?;scan_composite(self.tx.db,self.tx.m,&t,index,values,visit)
    }
    pub(crate) fn scan_text_eq(&mut self,table:&str,column:&str,value:&Value,visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        let t=self.find(table)?;scan_text(self.tx.db,self.tx.m,&t,column,value,visit)
    }
}
impl RelDb{
    pub fn scan_composite_eq(&mut self,table:&str,index:&str,values:&[Value],visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        let t=self.table(table)?;let m=self.db.m;scan_composite(&mut self.db,m,&t,index,values,visit)
    }
    /// Exact UTF-8 byte equality, no Unicode normalization or text ordering.
    pub fn scan_text_eq(&mut self,table:&str,column:&str,value:&Value,visit:impl FnMut(Row)->Result<bool>)->Result<()>{
        let t=self.table(table)?;let m=self.db.m;scan_text(&mut self.db,m,&t,column,value,visit)
    }
}
fn text_bucket_batch(db:&mut Db,m:Meta,i:&IndexInfo,start:u64)->Result<(Vec<(u64,TextBucket)>,Option<u64>)>{
    let mut list=Vec::with_capacity(INDEX_BATCH);
    if i.root!=0{db.walk(i.root,m.pages,0,start,u64::MAX,&mut|key,b|{
        list.push((key,text_bucket_decode(b,m,i)?));Ok(list.len()<INDEX_BATCH)
    })?;}
    let next=if list.len()==INDEX_BATCH{list.last().and_then(|(k,_)|k.checked_add(1))}else{None};
    Ok((list,next))
}
fn verify_text_index(db:&mut Db,m:Meta,t:&TableInfo,i:&IndexInfo)->Result<()>{
    let distinct=if i.root==0{0}else{db.verify_tree(i.root,0,None,None,&mut |_,b|{text_bucket_decode(b,m,i)?;Ok(())})?.0};
    if distinct!=i.distinct_values{return Err(Error::Corrupt("text bucket count mismatch"));}
    let mut total=0u64;let mut next=Some(0);
    while let Some(start)=next{
        let (items,following)=text_bucket_batch(db,m,i,start)?;
        for (_,bucket) in items{
            if let TextBucket::Tree(p)=bucket{
                let n=db.verify_tree(p.root,0,None,None,&mut|_,b|if b.is_empty(){Ok(())}else{Err(Error::Corrupt("text posting payload not empty"))})?.0;
                if n!=p.count{return Err(Error::Corrupt("text posting count mismatch"));}
            }
            total=total.checked_add(bucket.count()).ok_or(Error::Corrupt("text index total count overflow"))?;
        }
        next=following;
    }
    if total!=i.entries{return Err(Error::Corrupt("text index entry count mismatch"));}
    let mut count=0u64;let mut next=Some(0);
    while let Some(start)=next{
        let (keys,following)=row_key_batch(db,m,t,i,start)?;
        for (key,id) in keys{
            check_text_member(db,m,i,key,id)?;
            if i.unique{
                // Singleton is already proven; rare collisions require exact comparison
                // against other members. Bounded streaming, no whole bucket strings.
                if text_bucket_for(db,m,i,key)?.is_some_and(|b|b.count()>1){
                    let b=db.get_at(table_meta(m,t),id)?.ok_or(Error::Corrupt("missing text integrity row"))?;
                    let r=decode_checked_row(&t,id,&b)?;
                    let expected=i.columns.iter().map(|c|&r.values[*c as usize]).collect::<Vec<_>>();
                    match ensure_hash_unique(db,m,t,i,&expected,id){Err(Error::Exists)=>return Err(Error::Corrupt("duplicate exact text in unique index")),x=>x?,}
                }
            }
            count=count.checked_add(1).ok_or(Error::Corrupt("text index count overflow"))?;
        }
        next=following;
    }
    if count!=total{return Err(Error::Corrupt("text index extra entries"));}
    Ok(())
}

#[cfg(test)]
mod seeded_relational_fuzz{
    use super::*;
    use crate::fuzz_regression::{Rng,mutate};
    #[test]
    fn seeded_composite_catalog_descriptor_mutations(){
        let schema=Schema{columns:vec![Column{name:"a".into(),data_type:Type::Text,nullable:true},Column{name:"b".into(),data_type:Type::Unsigned,nullable:false},Column{name:"c".into(),data_type:Type::Boolean,nullable:false}]};
        let table=TableInfo{id:1,name:"t".into(),schema,rows:4,root:20,constraints:TableConstraints::default(),foreign_keys:vec![],referenced_by:vec![],retired_names:vec![],auto_high_water:None,indexes:vec![
            IndexInfo{name:"single".into(),column:1,columns:vec![1],predicate:None,included:vec![],unique:false,key_kind:IndexKeyKind::Numeric,root:21,entries:4,distinct_values:3},
            IndexInfo{name:"composite".into(),column:0,columns:vec![0,1,2],predicate:None,included:vec![],unique:true,key_kind:IndexKeyKind::CompositeHash,root:22,entries:4,distinct_values:4},
        ]};
        let catalog=cat_encode(&table).unwrap();assert_eq!(&catalog[..8],COMPOSITE_CAT_MAGIC);assert_eq!(cat_decode(1,&catalog,50,100).unwrap(),table);
        let mut rng=Rng(0xcca4d0067fdac931);let mut valid=0;
        for _ in 0..100_000{
            let b=mutate(&mut rng,catalog.clone(),true);
            if let Ok(t)=cat_decode(1,&b,50,100){
                valid+=1;assert_eq!(cat_decode(1,&cat_encode(&t).unwrap(),50,100).unwrap(),t);
            }
        }
        assert!(valid>0&&valid<100_000);
    }
    #[test]
    fn seeded_catalog_row_and_index_bucket_mutation_fuzz(){
        let schema=Schema{columns:vec![
            Column{name:"n".into(),data_type:Type::Integer,nullable:false},
            Column{name:"u".into(),data_type:Type::Unsigned,nullable:true},
            Column{name:"word".into(),data_type:Type::Text,nullable:true},
            Column{name:"raw".into(),data_type:Type::Blob,nullable:true},
            Column{name:"active".into(),data_type:Type::Boolean,nullable:false},
            Column{name:"real_value".into(),data_type:Type::Real,nullable:true},
        ]};
        let values=vec![Value::Integer(-9),Value::Unsigned(u64::MAX),Value::Text("မြန်မာ😀".into()),Value::Blob(vec![0,255,1]),Value::Boolean(true),Value::Real(3.25)];
        let row=encode_row(&schema,&values).unwrap();
        let table=TableInfo{id:1,name:"words".into(),schema:schema.clone(),rows:4,root:20,constraints:TableConstraints::default(),foreign_keys:vec![],referenced_by:vec![],retired_names:vec![],auto_high_water:None,indexes:vec![
            IndexInfo{name:"ix_u".into(),column:1,columns:vec![1],predicate:None,included:vec![],unique:true,key_kind:IndexKeyKind::Numeric,root:21,entries:4,distinct_values:4},
            IndexInfo{name:"ix_word".into(),column:2,columns:vec![2],predicate:None,included:vec![],unique:false,key_kind:IndexKeyKind::TextHash,root:22,entries:4,distinct_values:2},
        ]};
        let catalog=cat_encode(&table).unwrap();
        let mut rng=Rng(0x9981ba4f260cde73);
        let mut valid_rows=0usize;let mut valid_cats=0usize;
        for i in 0..100_000{
            let b=if i%23==0{let mut b=vec![0;rng.range(512)];rng.fill(&mut b);b}else{mutate(&mut rng,row.clone(),true)};
            if let Ok(r)=decode_row(&schema,1,&b){
                valid_rows+=1;assert_eq!(encode_row(&schema,&r.values).unwrap(),b);
            }
            let b=if i%29==0{let mut b=vec![0;rng.range(512)];rng.fill(&mut b);b}else{mutate(&mut rng,catalog.clone(),true)};
            if let Ok(t)=cat_decode(1,&b,50,100){
                valid_cats+=1;
                assert_eq!(cat_decode(1,&cat_encode(&t).unwrap(),50,100).unwrap(),t);
            }
        }
        let meta=Meta{version:crate::REL_VERSION,ps:4096,generation:3,root:50,pages:100,count:1};
        let mut index=table.indexes[1].clone();index.entries=128;let index=&index;
        let base_posting=posting_encode(Posting{root:18,count:2}).to_vec();
        let one=text_bucket_encode(TextBucket::Single(u64::MAX));
        let many=text_bucket_encode(TextBucket::Tree(Posting{root:18,count:2}));
        let small=text_bucket_encode(text_inline(&[1,u64::MAX]).unwrap().unwrap());
        let delta=text_bucket_encode(text_inline(&(0..16).map(|x|x*100).collect::<Vec<u64>>()).unwrap().unwrap());
        let mut posting_ok=0;let mut bucket_ok=0;
        for i in 0..100_000{
            let b=mutate(&mut rng,base_posting.clone(),true);
            if let Ok(p)=posting_decode(&b,meta,index){posting_ok+=1;assert_eq!(posting_encode(p).as_slice(),b.as_slice());}
            let b=mutate(&mut rng,match i%4{0=>one.clone(),1=>many.clone(),2=>small.clone(),_=>delta.clone()},true);
            if let Ok(p)=text_bucket_decode(&b,meta,index){bucket_ok+=1;assert_eq!(text_bucket_encode(p),b);}
        }
        assert!(valid_rows>0&&valid_rows<100000&&valid_cats>0&&valid_cats<100000);
        assert!(posting_ok>0&&posting_ok<100000&&bucket_ok>0&&bucket_ok<100000);
        println!("relational fuzz seed=9981ba4f260cde73 row_cases=100000 valid={valid_rows} catalog_cases=100000 valid={valid_cats} posting_cases=100000 valid={posting_ok} text_bucket_cases=100000 valid={bucket_ok}");
    }
}
