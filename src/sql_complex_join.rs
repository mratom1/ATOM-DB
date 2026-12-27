//! Bounded multi-table inner equijoin with explicit aliases and indexed
//! equality routes. The pre-existing two-table primary join remains intact.
//! No arbitrary boolean ON, outer join or unbounded result materialization.
use super::*;
use crate::relational::TableInfo;
use std::cmp::Ordering;
const MAX_TABLES:usize=4;
const MAX_ROWS:usize=4096;
const MAX_BYTES:usize=16*1024*1024;
#[derive(Debug)]
pub(super) struct TableRef{pub table:String,pub alias:String}
#[derive(Debug)]
pub(super) struct Step{pub left:Qualified,pub right:Qualified}
#[derive(Debug)]
pub(super) struct ComplexJoin{
    pub tables:Vec<TableRef>,pub steps:Vec<Step>,pub names:Vec<String>,
    pub filter:Option<(String,Filter)>,pub order:Vec<(String,bool)>,
    pub limit:Option<u64>,pub offset:u64,
}
#[derive(Clone,Copy)]
struct Col{table:usize,index:Option<usize>,ty:Type}
impl Col{
    fn value(&self,row:&Row)->Value{self.index.map_or(Value::Unsigned(row.id),|i|row.values[i].clone())}
}
struct Resolved{infos:Vec<TableInfo>,steps:Vec<(Col,String,Type)>,projection:Vec<Col>,names:Vec<String>,filter:Option<(usize,Filter)>,order:Vec<(usize,bool)>}
fn table_pos(j:&ComplexJoin,alias:&str)->Result<usize>{
    j.tables.iter().position(|t|t.alias==alias).ok_or(Error::Invalid("JOIN alias unknown"))
}
fn col(j:&ComplexJoin,infos:&[TableInfo],q:&Qualified)->Result<Col>{
    let pos=table_pos(j,&q.table)?;
    let schema=&infos[pos].schema;
    if q.column=="id"{Ok(Col{table:pos,index:None,ty:Type::Unsigned})}
    else{let i=schema.column_index(&q.column)?;Ok(Col{table:pos,index:Some(i),ty:schema.columns[i].data_type})}
}
fn qualified(name:&str)->Result<Qualified>{
    let (a,b)=name.split_once('.').ok_or(Error::Invalid("JOIN projection must be qualified"))?;
    Ok(Qualified{table:a.into(),column:b.into()})
}
fn numeric(t:Type)->bool{matches!(t,Type::Integer|Type::Unsigned)}
fn resolve(tx:&mut RelTx<'_>,j:&ComplexJoin)->Result<Resolved>{
    if !(2..=MAX_TABLES).contains(&j.tables.len())||j.steps.len()+1!=j.tables.len(){return Err(Error::Invalid("JOIN table limit"));}
    let mut aliases=std::collections::BTreeSet::new();
    let mut infos=Vec::new();
    for t in &j.tables{
        if !aliases.insert(&t.alias){return Err(Error::Invalid("duplicate JOIN alias"));}
        infos.push(tx.table(&t.table)?);
    }
    let mut steps=Vec::new();
    for (i,s) in j.steps.iter().enumerate(){
        let l=col(j,&infos,&s.left)?;let r=col(j,&infos,&s.right)?;
        if l.table>i||r.table!=i+1||!(l.ty==r.ty||numeric(l.ty)&&numeric(r.ty)){
            return Err(Error::Invalid("JOIN equality reference/type mismatch"));
        }
        steps.push((l,s.right.column.clone(),r.ty));
    }
    let names=if j.names==["*"]{
        let mut result=Vec::new();
        for (t,info) in j.tables.iter().zip(&infos){
            result.push(format!("{}.id",t.alias));
            result.extend(info.schema.columns.iter().map(|c|format!("{}.{}",t.alias,c.name)));
        }
        result
    }else{j.names.clone()};
    if names.is_empty()||names.len()>257{return Err(Error::Invalid("JOIN projection limit"));}
    let projection=names.iter().map(|n|col(j,&infos,&qualified(n)?)).collect::<Result<Vec<_>>>()?;
    let filter=j.filter.as_ref().map(|(alias,f)|{
        let pos=table_pos(j,alias)?;
        validate_filter(&infos[pos].schema,&Some(f.clone()))?;
        Ok::<_,Error>((pos,f.clone()))
    }).transpose()?;
    let order=j.order.iter().map(|(n,desc)|Ok((names.iter().position(|x|x==n).ok_or(Error::Invalid("JOIN ORDER BY must be projected"))?,*desc))).collect::<Result<Vec<_>>>()?;
    Ok(Resolved{infos,steps,projection,names,filter,order})
}
fn payload(v:&Value)->usize{
    match v{Value::Text(s)=>s.len(),Value::Blob(b)=>b.len(),Value::Json(j)=>j.as_bytes().len(),Value::Decimal(_)=>17,Value::Uuid(_)=>16,_=>0}
}
fn rowsize(row:&Row)->Result<usize>{
    row.values.iter().try_fold(128usize,|n,v|n.checked_add(64).and_then(|x|x.checked_add(payload(v))).ok_or(Error::Invalid("JOIN row bound")))
}
fn coerce(value:Value,target:Type)->Result<Option<Value>>{
    Ok(match (value,target){
        (Value::Null,_)=>None,
        (Value::Unsigned(x),Type::Integer)=>i64::try_from(x).ok().map(Value::Integer),
        (Value::Integer(x),Type::Unsigned)=>u64::try_from(x).ok().map(Value::Unsigned),
        (v,_)=>Some(v),
    })
}
fn combine(a:Option<Filter>,b:Option<Filter>)->Option<Filter>{
    match(a,b){(None,x)|(x,None)=>x,(Some(a),Some(b))=>Some(Filter::And(vec![a,b]))}
}
fn collect(tx:&mut RelTx<'_>,t:&TableInfo,filter:Option<Filter>,control:&mut QueryControl)->Result<Vec<Row>>{
    let plan=choose_plan(t,&filter,false,false)?;
    let mut rows=Vec::new();let mut bytes=0usize;
    let mut visit=|row:Row|->Result<bool>{
        control.charge()?;
        if predicate(&t.schema,&row,&filter)?{
            bytes=bytes.checked_add(rowsize(&row)?).ok_or(Error::Invalid("JOIN input byte overflow"))?;
            if rows.len()>=MAX_ROWS||bytes>MAX_BYTES{return Err(Error::Invalid("JOIN intermediate exceeds bounded batch"));}
            rows.push(row);
        }
        Ok(true)
    };
    let table=&t.name;
    match plan{
        Plan::Primary(id)=>{if let Some(r)=tx.get_resolved(t,id)?{visit(r)?;}},
        Plan::PrimaryRange(range)=>{if let Some((lo,hi))=range{tx.scan(table,lo,hi,&mut visit)?;}},
        Plan::UniqueEq(_,column,value)=>{if let Some(r)=tx.lookup_unique(table,&column,&value)?{visit(r)?;}},
        Plan::UniqueRange(_,column,range)=>{if let Some((lo,hi))=range{tx.scan_unique_encoded(table,&column,lo,hi,&mut visit)?;}},
        Plan::PostingEq(_,column,key)=>{if let Some(k)=key{tx.scan_posting_encoded(table,&column,k,k,&mut visit)?;}},
        Plan::PostingRange(_,column,range)=>{if let Some((lo,hi))=range{tx.scan_posting_encoded(table,&column,lo,hi,&mut visit)?;}},
        Plan::TextEq(_,column,value)=>tx.scan_text_eq(table,&column,&value,&mut visit)?,
        Plan::CompositeEq(index,values)=>tx.scan_composite_eq(table,&index,&values,&mut visit)?,
        Plan::PartialEq(index,value,_)=>tx.scan_partial_eq(table,&index,&value,&mut visit)?,
        Plan::FullTextEq(_,column,term)=>tx.scan_fulltext_match(table,&column,&term,&mut visit)?,
        Plan::Scan=>tx.scan(table,0,u64::MAX,&mut visit)?,
        Plan::MetadataCount=>return Err(Error::Corrupt("JOIN unexpected count plan")),
    }
    Ok(rows)
}
struct Output{rows:Vec<Vec<Value>>,bytes:usize}
fn descend(tx:&mut RelTx<'_>,r:&Resolved,stack:&mut Vec<Row>,out:&mut Output,control:&mut QueryControl)->Result<()>{
    control.check()?;
    if stack.len()==r.infos.len(){
        control.charge()?;
        let size=r.projection.iter().try_fold(64usize,|n,c|{
            let bytes=c.index.map_or(0,|i|payload(&stack[c.table].values[i]));
            n.checked_add(64).and_then(|x|x.checked_add(bytes)).ok_or(Error::Invalid("JOIN output byte overflow"))
        })?;
        out.bytes=out.bytes.checked_add(size).ok_or(Error::Invalid("JOIN output size"))?;
        if out.rows.len()>=MAX_ROWS||out.bytes>MAX_BYTES{return Err(Error::Invalid("JOIN result exceeds bounded memory"));}
        out.rows.push(r.projection.iter().map(|c|c.value(&stack[c.table])).collect());return Ok(());
    }
    let idx=stack.len();let (left,right,ty)=&r.steps[idx-1];
    let Some(v)=coerce(left.value(&stack[left.table]),*ty)? else{return Ok(());};
    let filter=combine(Some(Filter::Eq(right.clone(),Literal::Bound(v))),
        r.filter.as_ref().filter(|(pos,_)|*pos==idx).map(|(_,f)|f.clone()));
    for row in collect(tx,&r.infos[idx],filter,control)?{
        stack.push(row);descend(tx,r,stack,out,control)?;stack.pop();
    }
    Ok(())
}
pub(super) fn explain(tx:&mut RelTx<'_>,j:&ComplexJoin,out:&mut dyn FnMut(Event)->Result<()>)->Result<()>{
    resolve(tx,j)?;
    out(Event::Columns(vec!["plan".into()]))?;
    out(Event::Row(vec![Value::Text("BOUNDED MULTI INNER EQUIJOIN, indexed equality routes when available, bounded ordered result".into())]))
}
pub(super) fn execute(tx:&mut RelTx<'_>,j:ComplexJoin,control:&mut QueryControl,out:&mut dyn FnMut(Event)->Result<()>)->Result<()>{
    let r=resolve(tx,&j)?;
    if j.limit==Some(0){return out(Event::Columns(r.names));}
    let mut result=Output{rows:Vec::new(),bytes:0};
    let firstfilter=r.filter.as_ref().filter(|(pos,_)|*pos==0).map(|(_,f)|f.clone());
    for row in collect(tx,&r.infos[0],firstfilter,control)?{
        descend(tx,&r,&mut vec![row],&mut result,control)?;
    }
    if !r.order.is_empty(){
        result.rows.sort_by(|a,b|{
            for &(i,desc) in &r.order{let mut x=analytics::cmp(&a[i],&b[i]);if desc{x=x.reverse();}if x!=Ordering::Equal{return x;}}
            Ordering::Equal
        });
    }
    out(Event::Columns(r.names))?;
    let mut emitted=0u64;let mut skip=j.offset;
    for values in result.rows{
        control.charge()?;
        if skip>0{skip-=1;continue;}
        if j.limit.is_some_and(|n|emitted>=n){break;}
        out(Event::Row(values))?;emitted+=1;
    }
    Ok(())
}
