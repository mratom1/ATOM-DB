//! Streaming single-table aggregate expressions; bounded in-memory grouping.
use super::*;
use std::{cmp::Ordering,collections::BTreeMap};
const MAX_FIELDS:usize=32;
const MAX_GROUPS:usize=65_536;
const MAX_STATE_BYTES:usize=32*1024*1024;
const MAX_STATE_VALUE:usize=1024*1024;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(super) enum Aggregate{Count,Sum,Avg,Min,Max}
#[derive(Debug,Clone,PartialEq,Eq)]
pub(super) enum Projection{Column(String),Aggregate(Aggregate,Option<String>),Json(JsonExpr)}
#[derive(Debug)]
pub(super) struct Having{pub expression:Projection,pub cmp:Option<Comparison>,pub value:Literal}
#[derive(Debug)]
pub(super) struct Analytics{
    pub table:String,pub projections:Vec<Projection>,pub filter:Option<Filter>,pub group:Option<String>,
    pub having:Option<Having>,pub order:Option<(String,bool)>,pub limit:Option<u64>,pub offset:u64,
}
#[derive(Clone,Copy)]
struct ColumnRef{index:Option<usize>,ty:Type}
impl ColumnRef{
    fn resolve(schema:&Schema,name:&str)->Result<Self>{
        if name=="id"{Ok(Self{index:None,ty:Type::Unsigned})}
        else{let i=schema.column_index(name)?;Ok(Self{index:Some(i),ty:schema.columns[i].data_type})}
    }
    fn value<'a>(&self,row:&'a Row,id:&'a Value)->&'a Value{self.index.map_or(id,|i|&row.values[i])}
}
#[derive(Clone,Copy)]
struct Spec{fun:Aggregate,col:Option<ColumnRef>,ty:Type}
enum Output{Group,Agg(usize)}
struct Checked{group:Option<ColumnRef>,specs:Vec<Spec>,outputs:Vec<Output>,names:Vec<String>,having:Option<(usize,Option<Comparison>,Value)>,descending:bool}
fn check(a:&Analytics,schema:&Schema)->Result<Checked>{
    if a.projections.is_empty()||a.projections.len()>MAX_FIELDS{return Err(Error::Invalid("aggregate projection limit"));}
    validate_filter(schema,&a.filter)?;
    let group=a.group.as_deref().map(|x|ColumnRef::resolve(schema,x)).transpose()?;
    if let Some((c,_))=&a.order{
        if a.group.as_ref()!=Some(c){return Err(Error::Invalid("aggregate ORDER BY must name GROUP BY column"));}
    }
    let mut specs=Vec::new();let mut outputs=Vec::new();let mut names=Vec::new();
    for p in &a.projections{
        match p{
            Projection::Column(c)=>{
                if a.group.as_ref()!=Some(c){return Err(Error::Invalid("nonaggregate projection must be grouped"));}
                names.push(c.clone());outputs.push(Output::Group);
            }
            Projection::Json(_)=>return Err(Error::Invalid("JSON projection inside aggregate not supported")),
            Projection::Aggregate(fun,c)=>{
                let col=c.as_deref().map(|x|ColumnRef::resolve(schema,x)).transpose()?;
                let ty=match fun{
                    Aggregate::Count=>Type::Unsigned,
                    Aggregate::Sum|Aggregate::Avg=>{
                        let t=col.ok_or(Error::Invalid("aggregate column required"))?.ty;
                        if !matches!(t,Type::Integer|Type::Unsigned|Type::Real|Type::Decimal){return Err(Error::Invalid("SUM/AVG requires numeric column"));}
                        if *fun==Aggregate::Avg&&t!=Type::Decimal{Type::Real}else{t}
                    },
                    _=>col.ok_or(Error::Invalid("aggregate column required"))?.ty,
                };
                let label=match fun{Aggregate::Count=>"count",Aggregate::Sum=>"sum",Aggregate::Avg=>"avg",Aggregate::Min=>"min",Aggregate::Max=>"max"};
                names.push(format!("{label}({})",c.as_deref().unwrap_or("*")));
                outputs.push(Output::Agg(specs.len()));specs.push(Spec{fun:*fun,col,ty});
            }
        }
    }
    if specs.is_empty(){return Err(Error::Invalid("GROUP BY without aggregate not supported"));}
    let having=if let Some(h)=&a.having{
        let pos=a.projections.iter().position(|p|p==&h.expression).ok_or(Error::Invalid("HAVING expression must be projected"))?;
        let ty=match outputs[pos]{Output::Group=>group.unwrap().ty,Output::Agg(i)=>specs[i].ty};
        Some((pos,h.cmp,h.value.typed(ty)?))
    }else{None};
    Ok(Checked{group,specs,outputs,names,having,descending:a.order.as_ref().is_some_and(|x|x.1)})
}
fn tag(v:&Value)->u8{match v{Value::Null=>0,Value::Integer(_)=>1,Value::Unsigned(_)=>2,Value::Real(_)=>3,Value::Boolean(_)=>4,Value::Text(_)=>5,Value::Blob(_)=>6,Value::Uuid(_)=>7,Value::Decimal(_)=>8,Value::Date(_)=>9,Value::Time(_)=>10,Value::Timestamp(_)=>11,Value::Json(_)=>12}}
pub(super) fn cmp(a:&Value,b:&Value)->Ordering{
    match (a,b){
        (Value::Integer(a),Value::Integer(b))=>a.cmp(b),
        (Value::Unsigned(a),Value::Unsigned(b))=>a.cmp(b),
        (Value::Real(a),Value::Real(b))=>if *a==*b{Ordering::Equal}else{a.total_cmp(b)},
        (Value::Boolean(a),Value::Boolean(b))=>a.cmp(b),
        (Value::Text(a),Value::Text(b))=>a.cmp(b),
        (Value::Blob(a),Value::Blob(b))=>a.cmp(b),
        (Value::Uuid(a),Value::Uuid(b))=>a.cmp(b),
        (Value::Decimal(a),Value::Decimal(b))=>a.cmp(b),
        (Value::Date(a),Value::Date(b))=>a.cmp(b),
        (Value::Time(a),Value::Time(b))=>a.cmp(b),
        (Value::Timestamp(a),Value::Timestamp(b))=>a.cmp(b),
        (Value::Json(a),Value::Json(b))=>a.cmp(b),
        _=>tag(a).cmp(&tag(b)),
    }
}
struct Key(Value);
impl PartialEq for Key{fn eq(&self,o:&Self)->bool{cmp(&self.0,&o.0)==Ordering::Equal}}
impl Eq for Key{}
impl PartialOrd for Key{fn partial_cmp(&self,o:&Self)->Option<Ordering>{Some(self.cmp(o))}}
impl Ord for Key{fn cmp(&self,o:&Self)->Ordering{cmp(&self.0,&o.0)}}
fn payload(v:&Value)->usize{match v{Value::Text(s)=>s.len(),Value::Blob(b)=>b.len(),Value::Json(j)=>j.as_bytes().len(),Value::Uuid(_)=>16,Value::Decimal(_)=>17,_=>0}}
fn charge(bytes:&mut usize,n:usize)->Result<()>{
    *bytes=bytes.checked_add(n).ok_or(Error::Invalid("aggregation memory overflow"))?;
    if *bytes>MAX_STATE_BYTES{return Err(Error::Invalid("aggregation memory budget exceeded"));}Ok(())
}
fn bounded_value(v:&Value)->Result<usize>{
    let n=payload(v);if n>MAX_STATE_VALUE{return Err(Error::Invalid("aggregation state value exceeds 1 MiB"));}Ok(n)
}
#[derive(Default)]
struct State{count:u64,signed:i128,unsigned:u128,real:f64,extreme:Option<Value>,decimal:Option<Box<crate::relational::DecimalAccumulator>>}
impl State{
    fn update(&mut self,spec:Spec,row:&Row,id:&Value,bytes:&mut usize)->Result<()>{
        let v=spec.col.map(|c|c.value(row,id));
        if v==Some(&Value::Null){return Ok(());}
        self.count=self.count.checked_add(1).ok_or(Error::Invalid("aggregate count overflow"))?;
        match spec.fun{
            Aggregate::Count=>{},
            Aggregate::Sum|Aggregate::Avg=>match v.unwrap(){
                Value::Integer(x)=>self.signed=self.signed.checked_add(i128::from(*x)).ok_or(Error::Invalid("aggregate integer overflow"))?,
                Value::Unsigned(x)=>self.unsigned=self.unsigned.checked_add(u128::from(*x)).ok_or(Error::Invalid("aggregate unsigned overflow"))?,
                Value::Real(x)=>{self.real+=x;if !self.real.is_finite(){return Err(Error::Invalid("aggregate real overflow"));}},
                Value::Decimal(x)=>{
                    if self.decimal.is_none(){
                        charge(bytes,std::mem::size_of::<crate::relational::DecimalAccumulator>()+32)?;
                        self.decimal=Some(Box::new(crate::relational::DecimalAccumulator::default()));
                    }
                    self.decimal.as_mut().unwrap().push(*x)?;
                },
                _=>return Err(Error::Corrupt("non-numeric aggregate input")),
            },
            Aggregate::Min|Aggregate::Max=>{
                let v=v.unwrap();
                let replace=self.extreme.as_ref().is_none_or(|old|match spec.fun{Aggregate::Min=>cmp(v,old)==Ordering::Less,_=>cmp(v,old)==Ordering::Greater});
                if replace{
                    let n=bounded_value(v)?;let old=self.extreme.as_ref().map_or(0,payload);
                    *bytes=bytes.checked_sub(old).ok_or(Error::Corrupt("aggregate memory accounting"))?;
                    charge(bytes,n)?;self.extreme=Some(v.clone());
                }
            }
        }
        Ok(())
    }
    fn finish(&self,spec:Spec)->Result<Value>{
        if spec.fun==Aggregate::Count{return Ok(Value::Unsigned(self.count));}
        if self.count==0{return Ok(Value::Null);}
        match spec.fun{
            Aggregate::Sum=>match spec.ty{
                Type::Integer=>Ok(Value::Integer(i64::try_from(self.signed).map_err(|_|Error::Invalid("SUM exceeds signed 64-bit result"))?)),
                Type::Unsigned=>Ok(Value::Unsigned(u64::try_from(self.unsigned).map_err(|_|Error::Invalid("SUM exceeds unsigned 64-bit result"))?)),
                Type::Real=>Ok(Value::Real(self.real)),
                Type::Decimal=>Ok(Value::Decimal(self.decimal.as_ref().ok_or(Error::Corrupt("missing decimal SUM"))?.sum()?)),
                _=>Err(Error::Corrupt("invalid SUM type")),
            },
            Aggregate::Avg=>{
                if spec.ty==Type::Decimal{return Ok(Value::Decimal(self.decimal.as_ref().ok_or(Error::Corrupt("missing decimal AVG"))?.avg(self.count)?));}
                let total=match spec.col.unwrap().ty{Type::Integer=>self.signed as f64,Type::Unsigned=>self.unsigned as f64,Type::Real=>self.real,_=>return Err(Error::Corrupt("invalid AVG type"))};
                Ok(Value::Real(total/self.count as f64))
            },
            Aggregate::Min|Aggregate::Max=>self.extreme.clone().ok_or(Error::Corrupt("missing extrema")),
            _=>unreachable!(),
        }
    }
}
fn state_new(n:usize,bytes:&mut usize,key:usize)->Result<Vec<State>>{
    // Conservative per entry BTree and vector allocator overhead, plus exact variable payload.
    charge(bytes,512+n.checked_mul(128usize.max(std::mem::size_of::<State>()+32)).ok_or(Error::Invalid("aggregation memory overflow"))?+key)?;
    Ok((0..n).map(|_|State::default()).collect())
}
fn have(row:&[Value],c:&Checked)->bool{
    if let Some((p,op,v))=&c.having{
        let x=&row[*p];if matches!(x,Value::Null)||matches!(v,Value::Null){return false;}
        let o=cmp(x,v);match op{None=>o==Ordering::Equal,Some(Comparison::Lt)=>o==Ordering::Less,Some(Comparison::Le)=>o!=Ordering::Greater,Some(Comparison::Gt)=>o==Ordering::Greater,Some(Comparison::Ge)=>o!=Ordering::Less}
    }else{true}
}
fn output_row(key:&Value,states:&[State],c:&Checked)->Result<Vec<Value>>{
    c.outputs.iter().map(|p|match p{Output::Group=>Ok(key.clone()),Output::Agg(i)=>states[*i].finish(c.specs[*i])}).collect()
}
fn simple_count_group(c:&Checked,a:&Analytics)->Option<usize>{
    if a.filter.is_some()||!c.specs.iter().all(|s|s.fun==Aggregate::Count&&s.col.is_none()){return None;}
    c.group?.index
}
fn count_group_fast(tx:&mut RelTx<'_>,t:&crate::relational::TableInfo,a:&Analytics,c:&Checked,column:usize,control:&mut QueryControl,out:&mut dyn FnMut(Event)->Result<()>)->Result<()>{
    let mut groups:BTreeMap<Key,u64>=BTreeMap::new();let mut bytes=0usize;
    // Reserve space for the sorter's bounded run buffer; never retain an
    // unbounded number of keys or revisit the source table to spill.
    const GROUP_CHUNK_BYTES:usize=MAX_STATE_BYTES-4*1024*1024;
    let mut spilled:Option<super::sorting::GroupCountSorter>=None;
    let state=c.specs.len().checked_mul(128usize.max(std::mem::size_of::<State>()+32)).ok_or(Error::Invalid("aggregation memory overflow"))?;

    let mut add=|v:Value,n:u64|->Result<()>{
        control.charge()?;
        let key=Key(v);let len=groups.len();
        match groups.entry(key){
            std::collections::btree_map::Entry::Occupied(mut e)=>{
                let total=e.get().checked_add(n).ok_or(Error::Invalid("group count overflow"))?;
                *e.get_mut()=total;
            },
            std::collections::btree_map::Entry::Vacant(e)=>{
                let cost=512+state+bounded_value(&e.key().0)?;
                if len>=MAX_GROUPS||bytes.checked_add(cost).is_none_or(|x|x>GROUP_CHUNK_BYTES){
                    let key=e.into_key();
                    let sorter=spilled.get_or_insert_with(||super::sorting::GroupCountSorter::new(c.descending));
                    for (key,count) in std::mem::take(&mut groups){sorter.push(key.0,count)?;}
                    bytes=0;charge(&mut bytes,cost)?;groups.insert(key,n);
                }else{charge(&mut bytes,cost)?;e.insert(n);}
            }
        }
        Ok(())
    };
    if !tx.group_numeric_index(t,column,&mut add)?{tx.scan_group_value(t,column,|v|{add(v,1)?;Ok(true)})?;}
    let mut skip=a.offset;let mut n=0u64;
    let mut emit=|key:Key,count:u64,control:&mut QueryControl|->Result<bool>{
        control.check()?;
        if a.limit.is_some_and(|limit|n>=limit){return Ok(false);}
        let row=c.outputs.iter().map(|p|match p{Output::Group=>key.0.clone(),Output::Agg(_)=>Value::Unsigned(count)}).collect::<Vec<_>>();
        if have(&row,c){if skip>0{skip-=1;}else{out(Event::Row(row))?;n=n.checked_add(1).ok_or(Error::Invalid("group result count overflow"))?;}}
        Ok(a.limit.is_none_or(|limit|n<limit))
    };
    if let Some(mut sorter)=spilled{
        for (key,count) in groups{sorter.push(key.0,count)?;}
        let mut pending:Option<(Key,u64)>=None;
        sorter.finish(control,|key,count,c|{
            let key=Key(key);
            if let Some((old,n))=&mut pending{
                if *old==key{*n=n.checked_add(count).ok_or(Error::Invalid("group count overflow"))?;return Ok(());}
            }
            if let Some((old,n))=pending.take(){emit(old,n,c)?;}
            pending=Some((key,count));Ok(())
        })?;
        if let Some((key,count))=pending{emit(key,count,control)?;}
    }else if c.descending{for (k,n) in groups.into_iter().rev(){if !emit(k,n,control)?{break;}}}
    else{for (k,n) in groups{if !emit(k,n,control)?{break;}}}
    Ok(())
}
pub(super) fn explain(tx:&mut RelTx<'_>,a:&Analytics,out:&mut dyn FnMut(Event)->Result<()>)->Result<()>{
    let t=tx.table(&a.table)?;let checked=check(&a,&t.schema)?;
    if let Some(column)=simple_count_group(&checked,a){
        let index=t.indexes.iter().find(|i|i.column as usize==column&&!i.unique&&i.predicate.is_none()&&i.included.is_empty()&&i.key_kind==crate::relational::IndexKeyKind::Numeric);
        out(Event::Columns(vec!["plan".into()]))?;
        return out(Event::Row(vec![Value::Text(index.map_or("PROJECTED CHECKED ROW SCAN GROUP COUNT (BOUNDED ENCRYPTED SPILL)".into(),|i|format!("NUMERIC POSTING METADATA GROUP COUNT {} (BOUNDED ENCRYPTED SPILL)",i.name)))]));
    }
    let plan=choose_plan(&t,&a.filter,false,false)?;
    out(Event::Columns(vec!["plan".into()]))?;
    let stage=if a.group.is_some(){"BOUNDED B-TREE GROUP AGGREGATE"}else{"STREAMING AGGREGATE"};
    out(Event::Row(vec![Value::Text(format!("{stage} -> {}",plan_label(&plan)))]))
}
pub(super) fn execute(tx:&mut RelTx<'_>,a:Analytics,control:&mut QueryControl,out:&mut dyn FnMut(Event)->Result<()>)->Result<()>{
    let t=tx.table(&a.table)?;let schema=&t.schema;
    let c=check(&a,schema)?;
    if let Some(column)=simple_count_group(&c,&a){
        out(Event::Columns(c.names.clone()))?;
        if a.limit==Some(0){return Ok(());}
        return count_group_fast(tx,&t,&a,&c,column,control,out);
    }
    let plan=choose_plan(&t,&a.filter,false,false)?;
    let mut groups:BTreeMap<Key,Vec<State>>=BTreeMap::new();let mut bytes=0;
    let mut sole=if c.group.is_none(){state_new(c.specs.len(),&mut bytes,0)?}else{vec![]};
    out(Event::Columns(c.names.clone()))?;
    if a.limit==Some(0)||c.group.is_none()&&a.offset>0{return Ok(());}
    let mut visit=|row:Row|->Result<bool>{
        control.charge()?;
        if !predicate(schema,&row,&a.filter)?{return Ok(true);}
        let id=Value::Unsigned(row.id);
        let states=if let Some(col)=c.group{
            let k=col.value(&row,&id);let n=bounded_value(k)?;
            let key=Key(k.clone());let len=groups.len();
            match groups.entry(key){
                std::collections::btree_map::Entry::Occupied(o)=>o.into_mut(),
                std::collections::btree_map::Entry::Vacant(v)=>{
                    if len>=MAX_GROUPS{return Err(Error::Invalid("aggregation group limit exceeded"));}
                    v.insert(state_new(c.specs.len(),&mut bytes,n)?)
                }
            }
        }else{&mut sole};
        for (state,spec) in states.iter_mut().zip(c.specs.iter().copied()){state.update(spec,&row,&id,&mut bytes)?;}
        Ok(true)
    };
    match plan{
        Plan::Primary(id)=>{if let Some(r)=tx.get(&a.table,id)?{visit(r)?;}},
        Plan::PrimaryRange(range)=>{if let Some((lo,hi))=range{tx.scan(&a.table,lo,hi,&mut visit)?;}},
        Plan::UniqueEq(_,column,value)=>{if let Some(r)=tx.lookup_unique(&a.table,&column,&value)?{visit(r)?;}},
        Plan::UniqueRange(_,column,range)=>{if let Some((lo,hi))=range{tx.scan_unique_encoded(&a.table,&column,lo,hi,&mut visit)?;}},
        Plan::PostingEq(_,column,key)=>{if let Some(k)=key{tx.scan_posting_encoded(&a.table,&column,k,k,&mut visit)?;}},
        Plan::PostingRange(_,column,range)=>{if let Some((lo,hi))=range{tx.scan_posting_encoded(&a.table,&column,lo,hi,&mut visit)?;}},
        Plan::TextEq(_,column,value)=>tx.scan_text_eq(&a.table,&column,&value,&mut visit)?,
        Plan::CompositeEq(index,values)=>tx.scan_composite_eq(&a.table,&index,&values,&mut visit)?,
        Plan::PartialEq(index,value,_)=>tx.scan_partial_eq(&a.table,&index,&value,&mut visit)?,
        Plan::FullTextEq(_,column,query)=>tx.scan_fulltext_match(&a.table,&column,&query,&mut visit)?,
        Plan::Scan=>tx.scan(&a.table,0,u64::MAX,&mut visit)?,
        Plan::MetadataCount=>return Err(Error::Corrupt("unexpected metadata aggregate plan")),
    }
    if c.group.is_none(){
        control.check()?;
        let row=output_row(&Value::Null,&sole,&c)?;if have(&row,&c){out(Event::Row(row))?;}return Ok(());
    }
    let mut emitted=0u64;let mut skip=a.offset;
    let mut emit=|key:Key,states:Vec<State>|->Result<bool>{
        control.check()?;
        let row=output_row(&key.0,&states,&c)?;
        if have(&row,&c){if skip>0{skip-=1;}else{out(Event::Row(row))?;emitted=emitted.checked_add(1).ok_or(Error::Invalid("aggregate output count overflow"))?;}}
        Ok(a.limit.is_none_or(|n|emitted<n))
    };
    if c.descending{for (key,states) in groups.into_iter().rev(){if !emit(key,states)?{break;}}}
    else{for (key,states) in groups{if !emit(key,states)?{break;}}}
    Ok(())
}
