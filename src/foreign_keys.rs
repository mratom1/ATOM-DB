//! Immediate unsigned references to immutable primary IDs.
use super::*;
pub(super) const FK_MAGIC:&[u8;8]=b"ATCAT011";
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct ForeignKey {pub column:u16,pub parent_table:u64}
pub(super) fn validate(t:&TableInfo)->Result<()>{
 if t.foreign_keys.len()>MAX_COLUMNS{return Err(Error::Invalid("foreign key count"));}
 if t.referenced_by.len() as u64>MAX_TABLES||t.referenced_by.iter().any(|id|*id==0||*id==t.id)||t.referenced_by.windows(2).any(|pair|pair[0]>=pair[1]){return Err(Error::Invalid("invalid reverse foreign key descriptor"));}
 let mut last=None;
 for f in &t.foreign_keys{
  if last.is_some_and(|x|x>=f.column)||f.parent_table==0||f.parent_table==t.id||t.schema.columns.get(f.column as usize).map(|c|c.data_type)!=Some(Type::Unsigned){return Err(Error::Invalid("invalid foreign key descriptor"));}
  last=Some(f.column);
 }Ok(())
}
fn parent(db:&mut Db,m:Meta,id:u64)->Result<TableInfo>{
 let b=db.get_at(m,id)?.ok_or(Error::Corrupt("missing referenced table"))?;
 cat_decode(id,&b,m.root,m.pages)
}
pub(super) fn targets(db:&mut Db,m:Meta,t:&TableInfo)->Result<Vec<(u16,Meta)>>{
 t.foreign_keys.iter().map(|f|{let p=parent(db,m,f.parent_table)?;if p.referenced_by.binary_search(&t.id).is_err(){return Err(Error::Corrupt("missing reverse foreign key"));}Ok((f.column,table_meta(m,&p)))}).collect()
}
pub(super) fn enforce(db:&mut Db,targets:&[(u16,Meta)],values:&[Value])->Result<()>{
 for (col,m) in targets{match values.get(*col as usize){
  Some(Value::Null)=>{},
  Some(Value::Unsigned(id)) if db.contains_at(*m,*id)?=>{},
  _=>return Err(Error::Invalid("foreign key constraint violation")),
 }}Ok(())
}
/// For a fixed set of immutable parent snapshots during one bulk/check
/// operation only. No cache survives a transaction or parent mutation.
pub(super) struct ReferenceMemo {
 known:BTreeSet<(u16,u64)>,
}
impl ReferenceMemo {
 pub(super) fn new()->Self{Self{known:BTreeSet::new()}}
 pub(super) fn enforce(&mut self,db:&mut Db,targets:&[(u16,Meta)],values:&[Value])->Result<()>{
  for (col,m) in targets{match values.get(*col as usize){
   Some(Value::Null)=>{},
   Some(Value::Unsigned(id))=>{
    let key=(*col,*id);
    if self.known.contains(&key){continue;}
    if !db.contains_at(*m,*id)?{return Err(Error::Invalid("foreign key constraint violation"));}
    if self.known.len()<4096{self.known.insert(key);}
   },
   _=>return Err(Error::Invalid("foreign key constraint violation")),
  }}Ok(())
 }
}
pub(super) fn children(db:&mut Db,m:Meta,id:u64)->Result<Vec<u64>>{
 let p=parent(db,m,id)?;
 for child_id in &p.referenced_by{
  let c=parent(db,m,*child_id)?;
  if !c.foreign_keys.iter().any(|f|f.parent_table==id){return Err(Error::Corrupt("missing forward foreign key"));}
 }
 Ok(p.referenced_by)
}
pub(super) fn restrict(db:&mut Db,m:Meta,parent_id:u64,id:u64)->Result<()>{
 for child_id in children(db,m,parent_id)?{
  let child=parent(db,m,child_id)?;
  if child.root==0{continue;}
  for f in child.foreign_keys.iter().filter(|f|f.parent_table==parent_id){
   let col=f.column as usize;
   let mut found=false;
   let usable=child.indexes.iter().find(|i|i.column as usize==col&&i.key_kind==IndexKeyKind::Numeric&&i.predicate.is_none()&&i.included.is_empty()&&i.columns.len()==1);
   if let Some(i)=usable{
    if i.unique{found=unique_lookup(db,m,&child,&child.schema.columns[col].name,&Value::Unsigned(id))?.is_some();}
    else{scan_postings(db,m,&child,&child.schema.columns[col].name,id,id,|_|{found=true;Ok(false)})?;}
   }else{
    db.walk(child.root,m.pages,0,0,u64::MAX,&mut|key,b|{
     let r=decode_checked_row(&child,key,b)?;
     if r.values[col]==Value::Unsigned(id){found=true;return Ok(false);}Ok(true)
    })?;
   }
   if found{return Err(Error::Invalid("foreign key constraint violation"));}
  }
 }Ok(())
}
pub(super) fn verify(db:&mut Db,m:Meta,t:&TableInfo)->Result<()>{
 children(db,m,t.id)?;
 let targets=targets(db,m,t)?;if targets.is_empty()||t.root==0{return Ok(());}
 let mut memo=ReferenceMemo::new();
 let mut next=Some(0);
 while let Some(lo)=next{
  let mut ids=Vec::with_capacity(INDEX_BATCH);
  db.walk(t.root,m.pages,0,lo,u64::MAX,&mut|id,_|{ids.push(id);Ok(ids.len()<INDEX_BATCH)})?;
  next=if ids.len()==INDEX_BATCH{ids.last().and_then(|id|id.checked_add(1))}else{None};
  for id in ids{
   let b=db.get_at(table_meta(m,t),id)?.ok_or(Error::Corrupt("missing child row"))?;
   let r=decode_checked_row(t,id,&b)?;
   memo.enforce(db,&targets,&r.values).map_err(|_|Error::Corrupt("foreign key integrity violation"))?;
  }
 }Ok(())
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn reverse_dependency_corruption_is_detected(){
  let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("reverse.atomdb"),4096).unwrap();
  let schema=Schema{columns:vec![Column{name:"pid".into(),data_type:Type::Unsigned,nullable:false}]};
  let mut tx=db.transaction().unwrap();
  let parent=tx.create_table("parent",schema.clone()).unwrap();
  let child=tx.create_table_with_foreign_keys("child",schema.clone(),TableConstraints::default(),vec![(0,"parent".into())]).unwrap();
  tx.commit().unwrap();
  let mut p=db.table("parent").unwrap();assert_eq!(p.referenced_by,vec![child]);
  let m=db.db.m;let encoded=cat_encode(&p).unwrap();assert!(encoded.starts_with(FK_MAGIC));assert_eq!(cat_decode(parent,&encoded,m.root,m.pages).unwrap(),p);
  let mut duplicate=p.clone();duplicate.referenced_by.push(child);assert!(cat_encode(&duplicate).is_err());
  let mut selfref=p.clone();selfref.referenced_by=vec![parent];assert!(cat_encode(&selfref).is_err());
  p.referenced_by.clear();
  let mut tx=db.db.transaction().unwrap();tx.put(parent,&cat_encode(&p).unwrap()).unwrap();tx.commit().unwrap();
  assert!(matches!(db.check(),Err(Error::Corrupt(_))));
 }
 #[test]
 fn malformed_fk_metadata_and_orphan_row_integrity(){
  let d=tempfile::tempdir().unwrap();let mut db=RelDb::create(d.path().join("f.atomdb"),4096).unwrap();
  let p=Schema{columns:vec![Column{name:"x".into(),data_type:Type::Text,nullable:false}]};
  let c=Schema{columns:vec![Column{name:"pid".into(),data_type:Type::Unsigned,nullable:false}]};
  let mut tx=db.transaction().unwrap();tx.create_table("p",p).unwrap();tx.create_table_with_foreign_keys("c",c.clone(),TableConstraints::default(),vec![(0,"p".into())]).unwrap();tx.insert("p",Row{id:1,values:vec![Value::Text("ok".into())]}).unwrap();tx.insert("c",Row{id:1,values:vec![Value::Unsigned(1)]}).unwrap();tx.commit().unwrap();
  let mut table=db.table("c").unwrap();let m=db.db.m;let b=cat_encode(&table).unwrap();assert_eq!(cat_decode(table.id,&b,m.root,m.pages).unwrap(),table);
  for i in 0..b.len(){assert!(cat_decode(table.id,&b[..i],m.root,m.pages).is_err());}
  let mut selfref=table.clone();selfref.foreign_keys[0].parent_table=selfref.id;assert!(cat_encode(&selfref).is_err());
  let mut tx=db.db.transaction().unwrap();let cat=tx.m;tx.m=table_meta(cat,&table);tx.update(1,&encode_row(&c,&[Value::Unsigned(99)]).unwrap()).unwrap();tx.flush_staged().unwrap();table.root=tx.m.root;tx.m=Meta{pages:tx.m.pages,..cat};tx.put(table.id,&cat_encode(&table).unwrap()).unwrap();tx.commit().unwrap();
  assert!(matches!(db.check(),Err(Error::Corrupt(_))));
 }
}
