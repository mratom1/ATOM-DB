//! Bounded nested-loop INNER JOIN with actual right-side primary B+ lookup.
use super::*;
const MAX_BATCH_ROWS:usize=256;
const MAX_BATCH_BYTES:usize=16*1024*1024;
const MAX_PROJECTION:usize=257;
const MAX_RIGHT_CACHE_ENTRIES:usize=1024;
const MAX_RIGHT_CACHE_BYTES:usize=8*1024*1024;
#[derive(Debug)]
pub(super) struct Qualified{pub table:String,pub column:String}
#[derive(Debug)]
pub(super) struct Join{
    pub left:String,pub right:String,pub left_key:String,pub names:Vec<String>,
    pub filter:Option<(String,Filter)>,pub limit:Option<u64>,pub offset:u64,
}
#[derive(Clone,Copy)]
struct Col{index:Option<usize>,ty:Type}
impl Col{
    fn resolve(s:&Schema,c:&str)->Result<Self>{
        if c=="id"{Ok(Self{index:None,ty:Type::Unsigned})}
        else{let i=s.column_index(c)?;Ok(Self{index:Some(i),ty:s.columns[i].data_type})}
    }
    fn payload(&self,row:&Row)->usize{
        match self.index.map(|i|&row.values[i]){Some(Value::Text(s))=>s.len(),Some(Value::Blob(b))=>b.len(),Some(Value::Json(j))=>j.as_bytes().len(),Some(Value::Uuid(_))=>16,Some(Value::Decimal(_))=>17,_=>0}
    }
    fn value(&self,row:&Row)->Value{self.index.map_or(Value::Unsigned(row.id),|i|row.values[i].clone())}
    fn key(&self,row:&Row)->Result<Option<u64>>{
        match self.index.map(|i|&row.values[i]){
            None=>Ok(Some(row.id)),
            Some(Value::Null)=>Ok(None),
            Some(Value::Unsigned(v))=>Ok(Some(*v)),
            Some(Value::Integer(v))=>Ok(u64::try_from(*v).ok()),
            _=>Err(Error::Corrupt("JOIN key row type")),
        }
    }
}
struct Resolved{key:Col,projections:Vec<(bool,Col)>,names:Vec<String>,left_filter:Option<Filter>,right_filter:Option<Filter>}
fn qualify(s:&str)->Result<(&str,&str)>{s.split_once('.').ok_or(Error::Invalid("JOIN projection must be qualified"))}
fn check(j:&Join,l:&Schema,r:&Schema)->Result<Resolved>{
    if j.left==j.right{return Err(Error::Invalid("JOIN self/alias not supported"));}
    let key=Col::resolve(l,&j.left_key)?;
    if !matches!(key.ty,Type::Integer|Type::Unsigned){return Err(Error::Invalid("JOIN left key must be INTEGER/UNSIGNED"));}
    let names=if j.names==["*"]{
        std::iter::once(format!("{}.id",j.left)).chain(l.columns.iter().map(|c|format!("{}.{}",j.left,c.name)))
            .chain(std::iter::once(format!("{}.id",j.right))).chain(r.columns.iter().map(|c|format!("{}.{}",j.right,c.name))).collect()
    }else{j.names.clone()};
    if names.is_empty()||names.len()>MAX_PROJECTION{return Err(Error::Invalid("JOIN projection limit"));}
    let projections=names.iter().map(|n|{
        let (t,c)=qualify(n)?;
        if t==j.left{Ok((true,Col::resolve(l,c)?))}
        else if t==j.right{Ok((false,Col::resolve(r,c)?))}
        else{Err(Error::Invalid("JOIN projection table unknown"))}
    }).collect::<Result<Vec<_>>>()?;
    let (left_filter,right_filter)=match &j.filter{
        None=>(None,None),
        Some((t,f)) if t==&j.left=>(Some(f.clone()),None),
        Some((t,f)) if t==&j.right=>(None,Some(f.clone())),
        _=>return Err(Error::Invalid("JOIN filter table unknown")),
    };
    validate_filter(l,&left_filter)?;validate_filter(r,&right_filter)?;
    Ok(Resolved{key,projections,names,left_filter,right_filter})
}
fn row_bytes(row:&Row)->Result<usize>{
    let overhead=64usize.checked_add(row.values.len().checked_mul(64).ok_or(Error::Invalid("JOIN row size overflow"))?).ok_or(Error::Invalid("JOIN row size overflow"))?;
    row.values.iter().try_fold(overhead,|n,v|{
        let payload=match v{Value::Text(s)=>s.len(),Value::Blob(b)=>b.len(),Value::Json(j)=>j.as_bytes().len(),Value::Uuid(_)=>16,Value::Decimal(_)=>17,_=>0};
        n.checked_add(payload).ok_or(Error::Invalid("JOIN row size overflow"))
    })
}
pub(super) fn explain(tx:&mut RelTx<'_>,j:&Join,out:&mut dyn FnMut(Event)->Result<()>)->Result<()>{
    let l=tx.table(&j.left)?;let r=tx.table(&j.right)?;check(&j,&l.schema,&r.schema)?;
    out(Event::Columns(vec!["plan".into()]))?;
    out(Event::Row(vec![Value::Text(format!("BOUNDED INNER NESTED LOOP: LEFT B+ RANGE SCAN {} -> RIGHT PRIMARY B+ TREE LOOKUP {} (BOUNDED QUERY CACHE)",j.left,j.right))]))
}
pub(super) fn execute(tx:&mut RelTx<'_>,j:Join,control:&mut QueryControl,out:&mut dyn FnMut(Event)->Result<()>)->Result<()>{
    let l=tx.table(&j.left)?;let r=tx.table(&j.right)?;
    let checked=check(&j,&l.schema,&r.schema)?;
    out(Event::Columns(checked.names.clone()))?;
    if j.limit==Some(0){return Ok(());}
    let mut start=Some(0u64);let mut emitted=0u64;let mut skip=j.offset;
    // Right table is immutable during this single query/transaction.
    // Cache only exact fetched rows/misses, never across statements.
    let mut right_cache:std::collections::BTreeMap<u64,Option<Row>>=std::collections::BTreeMap::new();
    let mut cache_bytes=0usize;
    while let Some(lo)=start{
        let mut next=None;let mut batch=Vec::with_capacity(MAX_BATCH_ROWS);let mut bytes=0usize;
        tx.scan(&j.left,lo,u64::MAX,|row|{
            control.charge()?;
            if !predicate(&l.schema,&row,&checked.left_filter)?||checked.key.key(&row)?.is_none(){return Ok(true);}
            let n=row_bytes(&row)?;
            if n>MAX_BATCH_BYTES{return Err(Error::Invalid("JOIN left row exceeds batch memory limit"));}
            if bytes.checked_add(n).is_none_or(|sum|sum>MAX_BATCH_BYTES){
                // This row has not entered the batch. Resume exactly here.
                next=Some(row.id);return Ok(false);
            }
            bytes+=n;let id=row.id;batch.push(row);
            if batch.len()==MAX_BATCH_ROWS{next=id.checked_add(1);return Ok(false);}
            Ok(true)
        })?;
        for row in batch{
            control.charge()?;
            let key=checked.key.key(&row)?.ok_or(Error::Corrupt("JOIN batch key missing"))?;
            let fetched;
            let right=if right_cache.contains_key(&key){
                right_cache.get(&key).and_then(Option::as_ref)
            }else{
                fetched=tx.get(&j.right,key)?;
                let n=128usize.checked_add(fetched.as_ref().map(row_bytes).transpose()?.unwrap_or(0)).ok_or(Error::Invalid("JOIN cache size overflow"))?;
                if right_cache.len()<MAX_RIGHT_CACHE_ENTRIES&&cache_bytes.checked_add(n).is_some_and(|sum|sum<=MAX_RIGHT_CACHE_BYTES){
                    cache_bytes+=n;right_cache.insert(key,fetched);
                    right_cache.get(&key).and_then(Option::as_ref)
                }else{fetched.as_ref()}
            };
            let Some(right)=right else{continue;};
            if !predicate(&r.schema,right,&checked.right_filter)?{continue;}
            if skip>0{skip-=1;continue;}
            let projected_bytes=checked.projections.iter().try_fold(64usize,|n,(left,c)|{
                n.checked_add(64).and_then(|n|n.checked_add(c.payload(if *left{&row}else{right}))).ok_or(Error::Invalid("JOIN result size overflow"))
            })?;
            if projected_bytes>MAX_BATCH_BYTES{return Err(Error::Invalid("JOIN projected row exceeds memory limit"));}
            let values=checked.projections.iter().map(|(left,c)|c.value(if *left{&row}else{right})).collect::<Vec<_>>();
            out(Event::Row(values))?;
            emitted=emitted.checked_add(1).ok_or(Error::Invalid("JOIN result count overflow"))?;
            if j.limit.is_some_and(|n|emitted>=n){return Ok(());}
        }
        start=next;
    }
    Ok(())
}
