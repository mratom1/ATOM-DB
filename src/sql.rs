//! Independent bounded tokenizer/parser and subset evaluator. No external SQL engine.
//! Explicitly unsupported statements fail; a script is atomic unless wrapped in ROLLBACK.
use crate::{
    Error, Result,
    relational::{CheckOp,TableConstraints,Column, JsonPath, RelDb, RelTx, Row, Schema, Type, Value},
};
#[path="sql_analytics.rs"]
mod analytics;
use analytics::{Aggregate,Analytics,Projection,Having};
#[path="sql_join.rs"]
mod join;
use join::{Join,Qualified};
#[path="sql_complex_join.rs"]
mod complex_join;
#[path="sql_sort.rs"]
mod sorting;
use sorting::SortQuery;
pub(crate) use sorting::IndexPairSorter;
const MAX_SQL: usize = 1024 * 1024;
const MAX_TOKENS: usize = 100000;
#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Word(String),
    Num(String),
    Text(String),
    Sym(char),
    Param,
    Bound(Value),
}
fn tokenize(s: &str) -> Result<Vec<Tok>> {
    if s.len() > MAX_SQL {
        return Err(Error::Invalid("SQL input exceeds 1 MiB"));
    }
    let mut ch = s.chars().peekable();
    let mut out = Vec::new();
    while let Some(c) = ch.next() {
        if c.is_whitespace() {
            continue;
        }
        let t = if c == '\'' {
            let mut s = String::new();
            loop {
                match ch.next() {
                    Some('\'') if ch.peek() == Some(&'\'') => {
                        ch.next();
                        s.push('\'')
                    }
                    Some('\'') => break,
                    Some(c) => s.push(c),
                    None => return Err(Error::Invalid("unterminated SQL string")),
                }
            }
            Tok::Text(s)
        } else if c.is_ascii_alphabetic() || c == '_' {
            let mut w = String::from(c);
            while ch
                .peek()
                .is_some_and(|x| x.is_ascii_alphanumeric() || *x == '_')
            {
                w.push(ch.next().unwrap());
            }
            Tok::Word(w.to_ascii_lowercase())
        } else if c.is_ascii_digit() || c == '-' && ch.peek().is_some_and(char::is_ascii_digit) {
            let mut n = String::from(c);
            while ch
                .peek()
                .is_some_and(|x| x.is_ascii_digit() || matches!(x, '.' | 'e' | 'E' | '+' | '-'))
            {
                n.push(ch.next().unwrap());
            }
            Tok::Num(n)
        } else if c == '?' {
            Tok::Param
        } else if matches!(c, '(' | ')' | ',' | ';' | '=' | '*' | '<' | '>' | '.') {
            Tok::Sym(c)
        } else {
            return Err(Error::Invalid("unsupported SQL token"));
        };
        out.push(t);
        if out.len() > MAX_TOKENS {
            return Err(Error::Invalid("SQL token limit"));
        }
    }
    Ok(out)
}
#[derive(Clone, Debug)]
enum Literal {
    Null,
    Num(String),
    Text(String),
    Bool(bool),
    Blob(Vec<u8>),
    Bound(Value),
    Default,
}
impl Literal {
    fn id(&self) -> Result<u64> {
        match self {
            Self::Num(n) => n
                .parse()
                .map_err(|_| Error::Invalid("ID must be unsigned 64-bit integer")),
            Self::Bound(Value::Unsigned(n)) => Ok(*n),
            Self::Bound(Value::Integer(n)) => u64::try_from(*n)
                .map_err(|_| Error::Invalid("ID must be unsigned 64-bit integer")),
            _ => Err(Error::Invalid("ID must be numeric")),
        }
    }
    fn typed(&self, ty: Type) -> Result<Value> {
        match (self, ty) {
            (Self::Null, _) => Ok(Value::Null),
            (Self::Num(n), Type::Integer) => n
                .parse()
                .map(Value::Integer)
                .map_err(|_| Error::Invalid("integer literal")),
            (Self::Num(n), Type::Unsigned) => n
                .parse()
                .map(Value::Unsigned)
                .map_err(|_| Error::Invalid("unsigned literal")),
            (Self::Num(n), Type::Real) => {
                let v = n
                    .parse::<f64>()
                    .map_err(|_| Error::Invalid("real literal"))?;
                if !v.is_finite() {
                    return Err(Error::Invalid("nonfinite real"));
                }
                Ok(Value::Real(v))
            }
            (Self::Text(s), Type::Text) => Ok(Value::Text(s.clone())),
            (Self::Text(s), Type::Uuid) => Ok(Value::Uuid(crate::relational::parse_uuid(s)?)),
            (Self::Num(s)|Self::Text(s), Type::Decimal) => Ok(Value::Decimal(crate::relational::Decimal::parse(s)?)),
            (Self::Text(s),Type::Date)=>Ok(Value::Date(crate::relational::Date::parse(s)?)),
            (Self::Text(s),Type::Time)=>Ok(Value::Time(crate::relational::Time::parse(s)?)),
            (Self::Text(s),Type::Timestamp)=>Ok(Value::Timestamp(crate::relational::Timestamp::parse(s)?)),
            (Self::Text(s),Type::Json)=>Ok(Value::Json(crate::relational::Json::parse(s)?)),
            (Self::Bool(b), Type::Boolean) => Ok(Value::Boolean(*b)),
            (Self::Blob(b), Type::Blob) => Ok(Value::Blob(b.clone())),
            (Self::Bound(Value::Null), _) => Ok(Value::Null),
            (Self::Bound(Value::Integer(v)), Type::Integer) => Ok(Value::Integer(*v)),
            (Self::Bound(Value::Unsigned(v)), Type::Unsigned) => Ok(Value::Unsigned(*v)),
            (Self::Bound(Value::Real(v)), Type::Real) if v.is_finite() => Ok(Value::Real(*v)),
            (Self::Bound(Value::Boolean(v)), Type::Boolean) => Ok(Value::Boolean(*v)),
            (Self::Bound(Value::Text(v)), Type::Text) => Ok(Value::Text(v.clone())),
            (Self::Bound(Value::Blob(v)), Type::Blob) => Ok(Value::Blob(v.clone())),
            (Self::Bound(Value::Uuid(v)), Type::Uuid) => Ok(Value::Uuid(*v)),
            (Self::Bound(Value::Decimal(v)), Type::Decimal)=>Ok(Value::Decimal(*v)),
            (Self::Bound(Value::Date(v)),Type::Date)=>Ok(Value::Date(*v)),
            (Self::Bound(Value::Time(v)),Type::Time)=>Ok(Value::Time(*v)),
            (Self::Bound(Value::Timestamp(v)),Type::Timestamp)=>Ok(Value::Timestamp(*v)),
            (Self::Bound(Value::Json(v)),Type::Json)=>Ok(Value::Json(v.clone())),
            _ => Err(Error::Invalid("SQL literal type mismatch")),
        }
    }
}
#[derive(Clone,Debug,PartialEq,Eq)]
struct JsonExpr{column:String,path:JsonPath,scalar:bool}
impl JsonExpr{
    fn index(&self,schema:&Schema)->Result<usize>{
        let i=schema.column_index(&self.column)?;
        if schema.columns[i].data_type!=Type::Json{return Err(Error::Invalid("JSON path function requires JSON column"));}
        Ok(i)
    }
    fn label(&self)->String{format!("{}({},{})",if self.scalar{"json_value"}else{"json_extract"},self.column,self.path.as_str())}
    fn result(&self,value:&Value)->Result<Value>{
        match value{
            Value::Null=>Ok(Value::Null),
            Value::Json(j) if self.scalar=>Ok(j.scalar_text(&self.path)?.map_or(Value::Null,|v|Value::Text(v.into_owned()))),
            Value::Json(j)=>Ok(j.extract_json(&self.path)?.map_or(Value::Null,Value::Json)),
            _=>Err(Error::Corrupt("JSON path row type")),
        }
    }
    fn matches(&self,value:&Value,test:&JsonPredicate)->Result<bool>{
        if matches!(value,Value::Null){return Ok(matches!(test,JsonPredicate::IsNull));}
        let Value::Json(j)=value else{return Err(Error::Corrupt("JSON path row type"));};
        match test{
            JsonPredicate::Eq(Value::Null)=>Ok(false),
            JsonPredicate::Eq(Value::Text(expected)) if self.scalar=>Ok(j.scalar_text(&self.path)?.is_some_and(|v|v.as_ref()==expected)),
            JsonPredicate::Eq(Value::Json(expected)) if !self.scalar=>Ok(j.extract(&self.path)?.is_some_and(|v|v==expected.as_str())),
            JsonPredicate::IsNull if self.scalar=>Ok(j.scalar_text(&self.path)?.is_none()),
            JsonPredicate::IsNull=>Ok(j.extract(&self.path)?.is_none()),
            _=>Err(Error::Invalid("JSON path predicate type")),
        }
    }
}
#[derive(Clone,Debug)]
enum JsonPredicate{Eq(Value),IsNull}
#[derive(Clone,Debug,PartialEq,Eq)]
enum SimpleProjection{Column(String),Json(JsonExpr)}
#[derive(Clone,Debug)]
enum OutputField{Id,Column(usize),Json(usize,JsonExpr)}
fn resolve_projection(schema:&Schema,projection:&[SimpleProjection])->Result<(Vec<String>,Vec<OutputField>)>{
    let mut names=Vec::new();let mut fields=Vec::new();
    if projection==[SimpleProjection::Column("*".into())]{
        names.push("id".into());fields.push(OutputField::Id);
        for (i,col) in schema.columns.iter().enumerate(){names.push(col.name.clone());fields.push(OutputField::Column(i));}
    }else{for expr in projection{
        match expr{
            SimpleProjection::Column(c) if c=="id"=>{names.push(c.clone());fields.push(OutputField::Id);},
            SimpleProjection::Column(c)=>{names.push(c.clone());fields.push(OutputField::Column(schema.column_index(c)?));},
            SimpleProjection::Json(j)=>{names.push(j.label());fields.push(OutputField::Json(j.index(schema)?,j.clone()));},
        }
    }}
    Ok((names,fields))
}
fn json_projection(projection:&[SimpleProjection])->bool{projection.iter().any(|p|matches!(p,SimpleProjection::Json(_)))}
fn json_filter(filter:Option<&Filter>)->bool{
    match filter{Some(Filter::Json(..))=>true,Some(Filter::And(fs))=>fs.iter().any(|f|json_filter(Some(f))),_=>false}
}
fn projected_bytes(v:&Value)->usize{
    match v{Value::Text(s)=>s.len(),Value::Blob(b)=>b.len(),Value::Json(j)=>j.as_bytes().len(),_=>32}
}
#[derive(Clone, Debug)]
enum Filter {
    Eq(String, Literal),
    Range(String,Literal,Comparison),
    Prefix(String, String),
    IsNull(String),
    Match(String,String),
    Json(JsonExpr,JsonPredicate),
    And(Vec<Filter>),
}
#[derive(Clone,Copy,Debug)]
enum Comparison{Lt,Le,Gt,Ge}
#[derive(Debug)]
enum Stmt {
    Begin,
    Commit,
    Rollback,
    Savepoint(String),
    RollbackTo(String),
    ReleaseSavepoint(String),
    Create(String, Schema, TableConstraints,Vec<(u16,String)>,bool),
    CreateUnique(String,String,String),
    CreateIndex(String,String,String),
    CreateComposite(String,String,Vec<String>,bool),
    CreatePartial(String,String,String,String,Literal,bool),
    CreateCovering(String,String,String,Vec<String>),
    CreateFullText(String,String,String),
    RenameTable(String,String),
    RenameColumn(String,String,String),
    AddColumn(String,Column,Option<Value>,Vec<(CheckOp,Value)>),
    DropIndex(String),
    DropTable(String),
    RebuildIndex(String),
    Explain(Box<Stmt>),
    ExplainAnalyze(Box<Stmt>),
    ShowTables(Option<u64>,u64),
    Describe(String),
    ShowIndexes(String),
    ShowChecks(String),
    ShowForeignKeys(String),
    ShowStatus,
    Insert(String, Option<Vec<String>>, Vec<Vec<Literal>>),
    Select {
        table: String,
        projection: Vec<SimpleProjection>,
        count: bool,
        filter: Option<Filter>,
        limit: Option<u64>,
        offset: u64,
        order_by_id:bool,
    },
    Analytics(Analytics),
    Join(Join),
    ComplexJoin(complex_join::ComplexJoin),
    Sort(SortQuery),
    Update(String, Vec<(String, Literal)>, u64),
    Delete(String, u64),
}
struct Parser {
    tokens: Vec<Tok>,
    i: usize,
}
impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.i)
    }
    fn pop(&mut self) -> Result<Tok> {
        let t = self
            .tokens
            .get(self.i)
            .cloned()
            .ok_or(Error::Invalid("unexpected end of SQL"))?;
        self.i += 1;
        Ok(t)
    }
    fn kw(&mut self, k: &str) -> bool {
        if matches!(self.peek(),Some(Tok::Word(w))if w==k) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn need(&mut self, k: &str) -> Result<()> {
        if self.kw(k) {
            Ok(())
        } else {
            Err(Error::Invalid("unexpected SQL keyword"))
        }
    }
    fn sym(&mut self, c: char) -> bool {
        if self.peek() == Some(&Tok::Sym(c)) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, c: char) -> Result<()> {
        if self.sym(c) {
            Ok(())
        } else {
            Err(Error::Invalid("missing SQL punctuation"))
        }
    }
    fn ident(&mut self) -> Result<String> {
        match self.pop()? {
            Tok::Word(w) => Ok(w),
            _ => Err(Error::Invalid("expected identifier")),
        }
    }
    fn literal(&mut self) -> Result<Literal> {
        match self.pop()? {
            Tok::Num(n) => Ok(Literal::Num(n)),
            Tok::Text(s) => Ok(Literal::Text(s)),
            Tok::Bound(v) => Ok(Literal::Bound(v)),
            Tok::Param => Err(Error::Invalid("unbound SQL parameter; use PreparedStatement")),
            Tok::Word(w) if w == "null" => Ok(Literal::Null),
            Tok::Word(w) if w == "true" || w == "false" => Ok(Literal::Bool(w == "true")),
            Tok::Word(w) if w == "x" => {
                let Tok::Text(s) = self.pop()? else {
                    return Err(Error::Invalid("expected hex blob"));
                };
                if s.len() % 2 != 0 || !s.is_ascii() || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(Error::Invalid("invalid hex blob"));
                }
                let mut b = Vec::new();
                for i in (0..s.len()).step_by(2) {
                    b.push(
                        u8::from_str_radix(&s[i..i + 2], 16)
                            .map_err(|_| Error::Invalid("invalid hex blob"))?,
                    )
                }
                Ok(Literal::Blob(b))
            }
            _ => Err(Error::Invalid("expected SQL literal")),
        }
    }
    fn json_expr(&mut self,scalar:bool)->Result<JsonExpr>{
        let column=self.ident()?;self.expect(',')?;
        let path=match self.literal()?{Literal::Text(s)|Literal::Bound(Value::Text(s))=>JsonPath::parse(&s)?,_=>return Err(Error::Invalid("JSON path needs a text literal or bound text"))};
        self.expect(')')?;Ok(JsonExpr{column,path,scalar})
    }
    fn filter_atom(&mut self)->Result<Filter>{
        let col=self.ident()?;
        if (col=="json_value"||col=="json_extract")&&self.sym('('){
            let expr=self.json_expr(col=="json_value")?;
            if self.sym('='){
                let expected=self.literal()?.typed(if expr.scalar{Type::Text}else{Type::Json})?;
                return Ok(Filter::Json(expr,JsonPredicate::Eq(expected)));
            }
            if self.kw("is"){self.need("null")?;return Ok(Filter::Json(expr,JsonPredicate::IsNull));}
            return Err(Error::Invalid("JSON path WHERE supports = or IS NULL"));
        }
        self.filter_at(col)
    }
    fn filter(&mut self) -> Result<Filter> {
        let first=self.filter_atom()?;
        if !self.kw("and"){return Ok(first);}
        let mut filters=vec![first];
        loop{
            if filters.len()>=16{return Err(Error::Invalid("WHERE AND predicate limit"));}
            filters.push(self.filter_atom()?);
            if !self.kw("and"){break;}
        }
        Ok(Filter::And(filters))
    }
    fn filter_at(&mut self,col:String)->Result<Filter>{
        if self.sym('=') {
            Ok(Filter::Eq(col, self.literal()?))
        } else if self.sym('<'){
            let op=if self.sym('='){Comparison::Le}else{Comparison::Lt};
            Ok(Filter::Range(col,self.literal()?,op))
        } else if self.sym('>'){
            let op=if self.sym('='){Comparison::Ge}else{Comparison::Gt};
            Ok(Filter::Range(col,self.literal()?,op))
        } else if self.kw("match") {
            let s=match self.literal()?{Literal::Text(s)|Literal::Bound(Value::Text(s))=>s,_=>return Err(Error::Invalid("MATCH requires text token"))};
            Ok(Filter::Match(col,crate::fulltext::query(&s)?))
        } else if self.kw("like") {
            let s = match self.literal()? {
                Literal::Text(s) | Literal::Bound(Value::Text(s)) => s,
                _ => return Err(Error::Invalid("LIKE needs string")),
            };
            let p = s
                .strip_suffix('%')
                .ok_or(Error::Invalid("only prefix LIKE 'text%' supported"))?;
            if p.contains('%') || p.contains('_') {
                return Err(Error::Invalid("only prefix LIKE supported"));
            }
            Ok(Filter::Prefix(col, p.to_owned()))
        } else if self.kw("is") {
            self.need("null")?;
            Ok(Filter::IsNull(col))
        } else {
            Err(Error::Invalid("unsupported WHERE operator"))
        }
    }
    fn id_where(&mut self) -> Result<u64> {
        self.need("where")?;
        match self.filter()? {
            Filter::Eq(c, l) if c == "id" => l.id(),
            _ => Err(Error::Invalid("UPDATE/DELETE require WHERE id = integer")),
        }
    }
    fn analytics_projection(&mut self)->Result<Projection>{
        let name=self.ident()?;
        if self.sym('.') {return Ok(Projection::Column(format!("{name}.{}",self.ident()?)));}
        if !self.sym('('){return Ok(Projection::Column(name));}
        if name=="json_value"||name=="json_extract"{return Ok(Projection::Json(self.json_expr(name=="json_value")?));}
        let function=match name.as_str(){"count"=>Aggregate::Count,"sum"=>Aggregate::Sum,"avg"=>Aggregate::Avg,"min"=>Aggregate::Min,"max"=>Aggregate::Max,_=>return Err(Error::Invalid("unsupported aggregate function"))};
        let column=if self.sym('*'){if function!=Aggregate::Count{return Err(Error::Invalid("only COUNT accepts *"));}None}else{Some(self.ident()?)};
        self.expect(')')?;Ok(Projection::Aggregate(function,column))
    }
    fn qualified(&mut self)->Result<Qualified>{
        let table=self.ident()?;self.expect('.')?;Ok(Qualified{table,column:self.ident()?})
    }
    fn join_statement(&mut self,left:String,projections:Vec<Projection>)->Result<Stmt>{
        let right=self.ident()?;self.need("on")?;let a=self.qualified()?;self.expect('=')?;let b=self.qualified()?;
        let (left_key,right_key)=if a.table==left&&b.table==right{(a.column,b.column)}
            else if a.table==right&&b.table==left{(b.column,a.column)}
            else{return Err(Error::Invalid("JOIN ON must reference both tables"));};
        if right_key!="id"{return Err(Error::Invalid("JOIN right side must be primary id"));}
        let filter=if self.kw("where"){let q=self.qualified()?;Some((q.table,self.filter_at(q.column)?))}else{None};
        if self.kw("order"){
            self.need("by")?;let q=self.qualified()?;
            if q.table!=left||q.column!="id"||self.kw("desc"){return Err(Error::Invalid("JOIN ORDER BY only left.id ASC"));}
            self.kw("asc");
        }
        let (limit,offset)=self.pagination()?;
        let names=projections.into_iter().map(|p|match p{Projection::Column(c)=>Ok(c),_=>Err(Error::Invalid("JOIN aggregate projection not supported"))}).collect::<Result<Vec<_>>>()?;
        Ok(Stmt::Join(Join{left,right,left_key,names,filter,limit,offset}))
    }
    fn optional_join_alias(&mut self,table:&str)->Result<String>{
        if self.kw("as"){return self.ident();}
        if matches!(self.peek(),Some(Tok::Word(w)) if !["where","group","having","order","limit","offset","join","inner","left","right","full","cross","on","union","intersect","except"].contains(&w.as_str())){
            return self.ident();
        }
        Ok(table.into())
    }
    fn complex_join_statement(&mut self,first:String,alias:String,projections:Vec<Projection>)->Result<Stmt>{
        use complex_join::{ComplexJoin,TableRef,Step};
        let mut tables=vec![TableRef{table:first,alias}];let mut steps=Vec::new();
        loop{
            if tables.len()>=4{return Err(Error::Invalid("JOIN table limit"));}
            let table=self.ident()?;let alias=self.optional_join_alias(&table)?;
            if tables.iter().any(|t|t.alias==alias){return Err(Error::Invalid("duplicate JOIN alias"));}
            self.need("on")?;let a=self.qualified()?;self.expect('=')?;let b=self.qualified()?;
            let (left,right)=if b.table==alias&&tables.iter().any(|t|t.alias==a.table){(a,b)}
            else if a.table==alias&&tables.iter().any(|t|t.alias==b.table){(b,a)}
            else{return Err(Error::Invalid("JOIN ON must refer to new and prior table"));};
            tables.push(TableRef{table,alias});steps.push(Step{left,right});
            if self.kw("inner"){self.need("join")?;}else if !self.kw("join"){break;}
        }
        let filter=if self.kw("where"){let q=self.qualified()?;Some((q.table,self.filter_at(q.column)?))}else{None};
        let mut order=Vec::new();
        if self.kw("order"){self.need("by")?;loop{
            if order.len()>=8{return Err(Error::Invalid("JOIN ORDER BY key limit"));}
            let q=self.qualified()?;let desc=self.kw("desc");if !desc{self.kw("asc");}
            order.push((format!("{}.{}",q.table,q.column),desc));
            if !self.sym(','){break;}
        }}
        let (limit,offset)=self.pagination()?;
        let names=projections.into_iter().map(|p|match p{Projection::Column(c)=>Ok(c),_=>Err(Error::Invalid("JOIN aggregate projection not supported"))}).collect::<Result<Vec<_>>>()?;
        Ok(Stmt::ComplexJoin(ComplexJoin{tables,steps,names,filter,order,limit,offset}))
    }
    fn pagination(&mut self)->Result<(Option<u64>,u64)>{
        let limit=if self.kw("limit"){Some(self.literal()?.id()?)}else{None};
        let offset=if self.kw("offset"){self.literal()?.id()?}else{0};
        Ok((limit,offset))
    }
    fn statement(&mut self) -> Result<Stmt> {
        if self.kw("begin") {
            self.kw("transaction");
            return Ok(Stmt::Begin);
        }
        if self.kw("commit") {
            return Ok(Stmt::Commit);
        }
        if self.kw("rollback") {
            if self.kw("to"){self.kw("savepoint");return Ok(Stmt::RollbackTo(self.ident()?));}
            return Ok(Stmt::Rollback);
        }
        if self.kw("savepoint"){return Ok(Stmt::Savepoint(self.ident()?));}
        if self.kw("release"){self.kw("savepoint");return Ok(Stmt::ReleaseSavepoint(self.ident()?));}
        if self.kw("show"){
            if self.kw("tables"){let(l,o)=self.pagination()?;return Ok(Stmt::ShowTables(l,o));}
            if self.kw("indexes"){self.need("from")?;return Ok(Stmt::ShowIndexes(self.ident()?));}
            if self.kw("checks"){self.need("from")?;return Ok(Stmt::ShowChecks(self.ident()?));}
            if self.kw("foreign"){self.need("keys")?;self.need("from")?;return Ok(Stmt::ShowForeignKeys(self.ident()?));}
            if self.kw("status"){return Ok(Stmt::ShowStatus);}
            return Err(Error::Invalid("unsupported SHOW descriptor"));
        }
        if self.kw("describe"){return Ok(Stmt::Describe(self.ident()?));}
        if self.kw("explain"){
            let analyze=self.kw("analyze");
            if !matches!(self.peek(),Some(Tok::Word(w)) if w=="select"){return Err(Error::Invalid("EXPLAIN requires SELECT"));}
            let query=Box::new(self.statement()?);return Ok(if analyze{Stmt::ExplainAnalyze(query)}else{Stmt::Explain(query)});
        }
        if self.kw("alter"){
            self.need("table")?;let table=self.ident()?;
            if self.kw("add"){
                self.kw("column");let name=self.ident()?;
                let ty=match self.ident()?.as_str(){
                    "int"|"integer"=>Type::Integer,"unsigned"=>Type::Unsigned,"real"=>Type::Real,
                    "bool"|"boolean"=>Type::Boolean,"text"=>Type::Text,"blob"=>Type::Blob,"uuid"=>Type::Uuid,"decimal"=>Type::Decimal,"date"=>Type::Date,"time"=>Type::Time,"timestamp"=>Type::Timestamp,"json"=>Type::Json,
                    _=>return Err(Error::Invalid("unsupported column type")),
                };
                let mut nullable=true;let mut seen_null=false;let mut default=None;let mut checks=Vec::new();
                loop{
                    if self.kw("not"){if seen_null{return Err(Error::Invalid("duplicate nullability"));}self.need("null")?;nullable=false;seen_null=true;}
                    else if self.kw("null"){if seen_null{return Err(Error::Invalid("duplicate nullability"));}seen_null=true;}
                    else if self.kw("default"){if default.is_some(){return Err(Error::Invalid("duplicate DEFAULT"));}default=Some(self.literal()?.typed(ty)?);}
                    else if self.kw("check"){
                        if checks.len()>=256{return Err(Error::Invalid("CHECK count limit"));}
                        self.expect('(')?;let checked=self.ident()?;if checked!=name{return Err(Error::Invalid("CHECK must reference its own column"));}
                        let op=if self.sym('='){CheckOp::Eq}else if self.sym('<'){if self.sym('='){CheckOp::Le}else{CheckOp::Lt}}else if self.sym('>'){if self.sym('='){CheckOp::Ge}else{CheckOp::Gt}}else{return Err(Error::Invalid("unsupported CHECK comparison"));};
                        let value=self.literal()?.typed(ty)?;self.expect(')')?;checks.push((op,value));
                    }else{break;}
                }
                return Ok(Stmt::AddColumn(table,Column{name,data_type:ty,nullable},default,checks));
            }
            self.need("rename")?;
            if self.kw("column"){
                let old=self.ident()?;self.need("to")?;
                return Ok(Stmt::RenameColumn(table,old,self.ident()?));
            }
            self.need("to")?;return Ok(Stmt::RenameTable(table,self.ident()?));
        }
        if self.kw("drop"){
            if self.kw("table"){let name=self.ident()?;self.kw("restrict");return Ok(Stmt::DropTable(name));}
            self.need("index")?;return Ok(Stmt::DropIndex(self.ident()?));
        }
        if self.kw("reindex"){return Ok(Stmt::RebuildIndex(self.ident()?));}
        if self.kw("create") {
            if self.kw("fulltext"){
                self.need("index")?;let name=self.ident()?;self.need("on")?;let table=self.ident()?;
                self.expect('(')?;let col=self.ident()?;self.expect(')')?;
                return Ok(Stmt::CreateFullText(name,table,col));
            }
            if self.kw("unique"){
                self.need("index")?;
                let name=self.ident()?;self.need("on")?;let table=self.ident()?;
                self.expect('(')?;let mut cols=vec![self.ident()?];while self.sym(','){if cols.len()>=8{return Err(Error::Invalid("composite column limit"));}cols.push(self.ident()?);}self.expect(')')?;
                if self.kw("include"){
                    if cols.len()!=1{return Err(Error::Invalid("covering index currently supports one indexed key"));}
                    self.expect('(')?;let mut included=vec![self.ident()?];
                    while self.sym(','){if included.len()>=8{return Err(Error::Invalid("covering included column limit"));}included.push(self.ident()?);}
                    self.expect(')')?;return Ok(Stmt::CreateCovering(name,table,cols.pop().unwrap(),included));
                }
                if self.kw("where"){
                    if cols.len()!=1{return Err(Error::Invalid("partial index currently supports one index column"));}
                    let predicate_column=self.ident()?;self.expect('=')?;let value=self.literal()?;
                    return Ok(Stmt::CreatePartial(name,table,cols.pop().unwrap(),predicate_column,value,true));
                }
                return if cols.len()==1{Ok(Stmt::CreateUnique(name,table,cols.pop().unwrap()))}else{Ok(Stmt::CreateComposite(name,table,cols,true))};
            }
            if self.kw("index"){
                let name=self.ident()?;self.need("on")?;let table=self.ident()?;
                self.expect('(')?;let mut cols=vec![self.ident()?];while self.sym(','){if cols.len()>=8{return Err(Error::Invalid("composite column limit"));}cols.push(self.ident()?);}self.expect(')')?;
                if self.kw("where"){
                    if cols.len()!=1{return Err(Error::Invalid("partial index currently supports one index column"));}
                    let predicate_column=self.ident()?;self.expect('=')?;let value=self.literal()?;
                    return Ok(Stmt::CreatePartial(name,table,cols.pop().unwrap(),predicate_column,value,false));
                }
                return if cols.len()==1{Ok(Stmt::CreateIndex(name,table,cols.pop().unwrap()))}else{Ok(Stmt::CreateComposite(name,table,cols,false))};
            }
            self.need("table")?;
            let name = self.ident()?;
            self.expect('(')?;
            self.need("id")?;
            if !self.kw("integer") && !self.kw("unsigned") {
                return Err(Error::Invalid(
                    "id INTEGER/UNSIGNED PRIMARY KEY required first",
                ));
            }
            self.need("primary")?;
            self.need("key")?;
            let auto_increment=self.kw("autoincrement")||self.kw("auto_increment");
            self.expect(',')?;
            let mut columns = Vec::new();
            let mut defaults=Vec::new();let mut checks=Vec::new();let mut refs=Vec::new();
            loop {
                let name = self.ident()?;
                let ty = match self.ident()?.as_str() {
                    "int" | "integer" => Type::Integer,
                    "unsigned" => Type::Unsigned,
                    "real" => Type::Real,
                    "bool" | "boolean" => Type::Boolean,
                    "text" => Type::Text,
                    "blob" => Type::Blob,
                    "uuid" => Type::Uuid,
                    "decimal" => Type::Decimal,
                    "date" => Type::Date,
                    "time" => Type::Time,
                    "timestamp" => Type::Timestamp,
                    "json" => Type::Json,
                    _ => return Err(Error::Invalid("unsupported column type")),
                };
                if columns.len()>=256{return Err(Error::Invalid("column count limit"));}
                let index=columns.len()as u16;
                let mut nullable=true;let mut seen_null=false;let mut seen_default=false;
                loop{
                    if self.kw("not"){
                        if seen_null{return Err(Error::Invalid("duplicate nullability"));}
                        self.need("null")?;nullable=false;seen_null=true;
                    }else if self.kw("null"){
                        if seen_null{return Err(Error::Invalid("duplicate nullability"));}
                        seen_null=true;
                    }else if self.kw("default"){
                        if seen_default{return Err(Error::Invalid("duplicate DEFAULT"));}
                        defaults.push((index,self.literal()?.typed(ty)?));seen_default=true;
                    }else if self.kw("references"){
                        let parent=self.ident()?;self.expect('(')?;self.need("id")?;self.expect(')')?;
                        let mut del=false;let mut upd=false;
                        while self.kw("on"){if self.kw("delete"){if del{return Err(Error::Invalid("duplicate ON DELETE"));}del=true;}else if self.kw("update"){if upd{return Err(Error::Invalid("duplicate ON UPDATE"));}upd=true;}else{return Err(Error::Invalid("invalid foreign key action"));}self.need("restrict")?;}
                        refs.push((index,parent));if refs.len()>256{return Err(Error::Invalid("foreign key count"));}
                    }else if self.kw("check"){
                        if checks.len()>=256{return Err(Error::Invalid("CHECK count limit"));}
                        self.expect('(')?;let checked=self.ident()?;
                        if checked!=name{return Err(Error::Invalid("CHECK must reference its own column"));}
                        let op=if self.sym('='){CheckOp::Eq}
                            else if self.sym('<'){if self.sym('='){CheckOp::Le}else{CheckOp::Lt}}
                            else if self.sym('>'){if self.sym('='){CheckOp::Ge}else{CheckOp::Gt}}
                            else{return Err(Error::Invalid("unsupported CHECK comparison"));};
                        let value=self.literal()?.typed(ty)?;self.expect(')')?;checks.push((index,op,value));
                    }else{break;}
                }
                columns.push(Column {
                    name,
                    data_type: ty,
                    nullable,
                });
                if self.sym(')') {
                    break;
                }
                self.expect(',')?;
            }
            let schema=Schema{columns};let constraints=TableConstraints::new(&schema,defaults,checks)?;
            return Ok(Stmt::Create(name,schema,constraints,refs,auto_increment));
        }
        if self.kw("insert") {
            self.need("into")?;
            let table = self.ident()?;
            let names=if self.sym('('){
                let mut names=vec![self.ident()?];while self.sym(','){if names.len()>=257{return Err(Error::Invalid("INSERT column limit"));}names.push(self.ident()?);}self.expect(')')?;Some(names)
            }else{None};
            self.need("values")?;
            let mut rows = Vec::new();
            loop {
                self.expect('(')?;
                let mut row = Vec::new();
                loop {
                    row.push(if self.kw("default"){Literal::Default}else{self.literal()?});
                    if self.sym(')') {
                        break;
                    }
                    self.expect(',')?;
                }
                rows.push(row);
                if !self.sym(',') {
                    break;
                }
            }
            return Ok(Stmt::Insert(table,names,rows));
        }
        if self.kw("select") {
            let distinct=self.kw("distinct");
            let mut projections = Vec::new();
            if self.sym('*') {projections.push(Projection::Column("*".into()));}
            else{loop{projections.push(self.analytics_projection()?);if projections.len()>257{return Err(Error::Invalid("projection limit"));}if !self.sym(','){break;}}}
            self.need("from")?;
            let table=self.ident()?;
            let alias=self.optional_join_alias(&table)?;
            let joined=if self.kw("inner"){self.need("join")?;true}else{self.kw("join")};
            if joined{
                if distinct{return Err(Error::Invalid("DISTINCT JOIN not supported"));}
                let complex=alias!=table||!matches!(self.tokens.get(self.i+1),Some(Tok::Word(w)) if w=="on")||self.tokens[self.i..].iter().take_while(|t|**t!=Tok::Sym(';')).any(|t|matches!(t,Tok::Word(w) if w=="join"));
                if complex{return self.complex_join_statement(table,alias,projections);}
                return self.join_statement(table,projections);
            }
            if alias!=table{return Err(Error::Invalid("single-table alias not supported"));}
            let filter=if self.kw("where"){Some(self.filter()?)}else{None};
            let group=if self.kw("group"){self.need("by")?;Some(self.ident()?)}else{None};
            let having=if self.kw("having"){
                let expression=self.analytics_projection()?;
                let cmp=if self.sym('='){None}else if self.sym('<'){Some(if self.sym('='){Comparison::Le}else{Comparison::Lt})}
                else if self.sym('>'){Some(if self.sym('='){Comparison::Ge}else{Comparison::Gt})}
                else{return Err(Error::Invalid("HAVING requires comparison"));};
                Some(Having{expression,cmp,value:self.literal()?})
            }else{None};
            let mut order=Vec::new();
            if self.kw("order"){
                self.need("by")?;
                loop{
                    if order.len()>=8{return Err(Error::Invalid("ORDER BY key limit"));}
                    let col=self.ident()?;let descending=self.kw("desc");if !descending{self.kw("asc");}
                    order.push((col,descending));
                    if !self.sym(','){break;}
                }
            }
            let (limit,offset)=self.pagination()?;
            let count=projections==[Projection::Aggregate(Aggregate::Count,None)];
            let analytical=group.is_some()||having.is_some()||!count&&projections.iter().any(|p|matches!(p,Projection::Aggregate(..)));
            if analytical{
                if distinct{return Err(Error::Invalid("DISTINCT aggregate not supported"));}
                if order.len()>1{return Err(Error::Invalid("multiple aggregate ORDER BY keys not supported"));}
                return Ok(Stmt::Analytics(Analytics{table,projections,filter,group,having,order:order.into_iter().next(),limit,offset}));
            }
            let needs_sort=distinct||order.len()>1||order.first().is_some_and(|(col,desc)|col!="id"||*desc);
            if needs_sort{
                if count{return Err(Error::Invalid("DISTINCT/ORDER BY aggregate not supported"));}
                let projection=projections.into_iter().map(|p|match p{Projection::Column(c)=>Ok(c),_=>Err(Error::Invalid("unsupported sort projection"))}).collect::<Result<Vec<_>>>()?;
                return Ok(Stmt::Sort(SortQuery{table,projection,filter,distinct,order,limit,offset}));
            }
            let order_by_id=!order.is_empty();
            let projection=if count{vec![]}else{projections.into_iter().map(|p|match p{Projection::Column(c)=>Ok(SimpleProjection::Column(c)),Projection::Json(j)=>Ok(SimpleProjection::Json(j)),_=>Err(Error::Invalid("unsupported projection"))}).collect::<Result<Vec<_>>>()?};
            return Ok(Stmt::Select{table,projection,count,filter,limit,offset,order_by_id});
        }
        if self.kw("update") {
            let table = self.ident()?;
            self.need("set")?;
            let mut assign = Vec::new();
            loop {
                let n = self.ident()?;
                self.expect('=')?;
                assign.push((n, self.literal()?));
                if !self.sym(',') {
                    break;
                }
            }
            let id = self.id_where()?;
            return Ok(Stmt::Update(table, assign, id));
        }
        if self.kw("delete") {
            self.need("from")?;
            let table = self.ident()?;
            let id = self.id_where()?;
            return Ok(Stmt::Delete(table, id));
        }
        Err(Error::Invalid("unsupported SQL statement"))
    }
}
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Columns(Vec<String>),
    Row(Vec<Value>),
    Affected(u64),
    Transaction(&'static str),
}
fn predicate(schema: &Schema, row: &Row, filter: &Option<Filter>) -> Result<bool> {
    predicate_ref(schema,row,filter.as_ref())
}
fn predicate_ref(schema:&Schema,row:&Row,filter:Option<&Filter>)->Result<bool>{
    match filter {
        None => Ok(true),
        Some(Filter::And(filters))=>{
            for f in filters{if !predicate_ref(schema,row,Some(f))?{return Ok(false);}}Ok(true)
        },
        Some(Filter::Eq(c, l)) if c == "id" => Ok(row.id == l.id()?),
        Some(Filter::Eq(c, l)) => {
            let i = schema.column_index(c)?;
            let v = l.typed(schema.columns[i].data_type)?;
            Ok(!matches!(v, Value::Null)
                && !matches!(row.values[i], Value::Null)
                && row.values[i] == v)
        }
        Some(Filter::Range(c,l,op))=>{
            let (a,b)=if c=="id"{(row.id,l.id()?)}else{
                let i=schema.column_index(c)?;let ty=schema.columns[i].data_type;
                let v=l.typed(ty)?;
                if matches!(row.values[i],Value::Null)||matches!(v,Value::Null){return Ok(false);}
                if let (Value::Decimal(a),Value::Decimal(b))=(&row.values[i],&v){
                    let ord=a.cmp(b);return Ok(match op{Comparison::Lt=>ord.is_lt(),Comparison::Le=>!ord.is_gt(),Comparison::Gt=>ord.is_gt(),Comparison::Ge=>!ord.is_lt()});
                }
                (crate::relational::encode_index_bound(&row.values[i],ty)?,crate::relational::encode_index_bound(&v,ty)?)
            };
            Ok(match op{Comparison::Lt=>a<b,Comparison::Le=>a<=b,Comparison::Gt=>a>b,Comparison::Ge=>a>=b})
        }
        Some(Filter::Json(expr,test))=>{let i=expr.index(schema)?;expr.matches(&row.values[i],test)},
        Some(Filter::Match(c,q))=>{
            let i=schema.column_index(c)?;
            if schema.columns[i].data_type!=Type::Text{return Err(Error::Invalid("MATCH requires TEXT column"));}
            match &row.values[i]{Value::Text(s)=>crate::fulltext::contains(s,q),Value::Null=>Ok(false),_=>Err(Error::Corrupt("MATCH row type"))}
        },
        Some(Filter::Prefix(c, p)) => {
            let i = schema.column_index(c)?;
            if schema.columns[i].data_type != Type::Text {
                return Err(Error::Invalid("LIKE requires TEXT"));
            }
            Ok(matches!(&row.values[i],Value::Text(s)if s.starts_with(p)))
        }
        Some(Filter::IsNull(c)) if c == "id" => Ok(false),
        Some(Filter::IsNull(c)) => {
            let i = schema.column_index(c)?;
            Ok(matches!(row.values[i], Value::Null))
        }
    }
}
fn validate_filter(schema: &Schema, f: &Option<Filter>) -> Result<()> {
    validate_filter_ref(schema,f.as_ref())
}
fn validate_filter_ref(schema:&Schema,f:Option<&Filter>)->Result<()>{
    match f {
        None => Ok(()),
        Some(Filter::And(filters))=>{for f in filters{validate_filter_ref(schema,Some(f))?;}Ok(())},
        Some(Filter::Eq(c, l)) if c == "id" => {
            l.id()?;
            Ok(())
        }
        Some(Filter::Eq(c, l)) => {
            let i = schema.column_index(c)?;
            l.typed(schema.columns[i].data_type)?;
            Ok(())
        }
        Some(Filter::Range(c,l,_))=>{
            if c=="id"{l.id()?;}else{
                let i=schema.column_index(c)?;let ty=schema.columns[i].data_type;
                if !ty.is_ordered_key()&&ty!=Type::Decimal{return Err(Error::Invalid("range requires ordered numeric, decimal or temporal type"));}
                l.typed(ty)?;
            }
            Ok(())
        }
        Some(Filter::Json(expr,_))=>{expr.index(schema)?;Ok(())},
        Some(Filter::Match(c,q))=>{
            let i=schema.column_index(c)?;
            if schema.columns[i].data_type!=Type::Text{return Err(Error::Invalid("MATCH requires TEXT column"));}
            crate::fulltext::query(q)?;Ok(())
        },
        Some(Filter::Prefix(c, _)) => {
            let i = schema.column_index(c)?;
            if schema.columns[i].data_type != Type::Text {
                return Err(Error::Invalid("LIKE requires TEXT"));
            }
            Ok(())
        }
        Some(Filter::IsNull(c)) if c == "id" => Ok(()),
        Some(Filter::IsNull(c)) => {
            schema.column_index(c)?;
            Ok(())
        }
    }
}
#[derive(Debug)]
enum Plan{Scan,MetadataCount,Primary(u64),PrimaryRange(Option<(u64,u64)>),UniqueEq(String,String,Value),UniqueRange(String,String,Option<(u64,u64)>),PostingEq(String,String,Option<u64>),PostingRange(String,String,Option<(u64,u64)>),TextEq(String,String,Value),CompositeEq(String,Vec<Value>),PartialEq(String,Value,bool),FullTextEq(String,String,String)}
fn choose_covering(t:&crate::relational::TableInfo,filter:&Option<Filter>,names:&[String])->Result<Option<(String,Value)>>{
    let Some(Filter::Eq(col,literal))=filter else{return Ok(None);};
    if col=="id"{return Ok(None);}
    let pos=t.schema.column_index(col)? as u16;
    let mut best:Option<&crate::relational::IndexInfo>=None;
    for i in t.indexes.iter().filter(|i|!i.included.is_empty()&&i.column==pos){
        let mut covered=true;
        for name in names{
            if name=="id"{continue;}
            let c=t.schema.column_index(name)? as u16;
            if c!=i.column&&!i.included.contains(&c){covered=false;break;}
        }
        if covered&&best.is_none_or(|old|i.included.len()<old.included.len()){best=Some(i);}
    }
    best.map(|i|Ok((i.name.clone(),literal.typed(t.schema.columns[pos as usize].data_type)?))).transpose()
}
fn choose_partial(t:&crate::relational::TableInfo,filters:&[Filter])->Result<Option<Plan>>{
    for i in t.indexes.iter().filter(|i|i.predicate.is_some()){
        let p=i.predicate.as_ref().unwrap();let predicate_col=&t.schema.columns[p.column as usize];
        let proven=filters.iter().filter_map(|f|match f{Filter::Eq(c,l)if c==&predicate_col.name=>Some(l),_=>None})
            .map(|l|l.typed(predicate_col.data_type)).collect::<Result<Vec<_>>>()?.iter().any(|v|v==p.value());
        if !proven{continue;}
        let indexed=&t.schema.columns[i.column as usize];
        if let Some(Filter::Eq(_,literal))=filters.iter().find(|f|matches!(f,Filter::Eq(c,_)if c==&indexed.name)){
            return Ok(Some(Plan::PartialEq(i.name.clone(),literal.typed(indexed.data_type)?,i.unique)));
        }
    }
    Ok(None)
}
fn primary_bound(k:u64,op:&Comparison)->Option<(u64,u64)>{
    match op{
        Comparison::Lt=>k.checked_sub(1).map(|hi|(0,hi)),Comparison::Le=>Some((0,k)),
        Comparison::Gt=>k.checked_add(1).map(|lo|(lo,u64::MAX)),Comparison::Ge=>Some((k,u64::MAX)),
    }
}
fn choose_plan(t:&crate::relational::TableInfo,filter:&Option<Filter>,count:bool,order_by_id:bool)->Result<Plan>{
    if count&&filter.is_none(){return Ok(Plan::MetadataCount);}
    if let Some(f@Filter::Eq(_, _))=filter{
        if let Some(p)=choose_partial(t,std::slice::from_ref(f))?{return Ok(p);}
    }
    match filter{
        Some(Filter::And(filters))=>{
            validate_filter(&t.schema,filter)?;
            if let Some(Filter::Eq(_,v))=filters.iter().find(|f|matches!(f,Filter::Eq(c,_)if c=="id")){return Ok(Plan::Primary(v.id()?));}
            // A composite hash route is usable only for equality of every ordered component.
            // Prefer the longest matching descriptor. Residual predicates are always evaluated.
            let mut best:Option<(usize,String,Vec<Value>)>=None;
            for i in t.indexes.iter().filter(|i|i.key_kind==crate::relational::IndexKeyKind::CompositeHash){
                let mut values=Vec::with_capacity(i.columns.len());let mut complete=true;
                for col in &i.columns{
                    let column=&t.schema.columns[*col as usize];
                    if let Some(Filter::Eq(_,literal))=filters.iter().find(|f|matches!(f,Filter::Eq(c,_) if c==&column.name)){
                        values.push(literal.typed(column.data_type)?);
                    }else{complete=false;break;}
                }
                if complete&&best.as_ref().is_none_or(|(n,_,_)|*n<i.columns.len()){best=Some((i.columns.len(),i.name.clone(),values));}
            }
            if let Some((_,name,values))=best{return Ok(Plan::CompositeEq(name,values));}
            if let Some(p)=choose_partial(t,filters)?{return Ok(p);}
            let mut primary_bounds=Some((0u64,u64::MAX));let mut primary_found=false;
            for f in filters{
                if let Filter::Range(c,v,op)=f{
                    if c=="id"{primary_found=true;primary_bounds=primary_bounds.zip(primary_bound(v.id()?,op)).and_then(|((a,b),(c,d))|{let lo=a.max(c);let hi=b.min(d);(lo<=hi).then_some((lo,hi))});}
                }
            }
            if primary_found{return Ok(Plan::PrimaryRange(primary_bounds));}
            // Intersect multiple predicates on the same ordered index instead
            // of traversing an unnecessarily wide range; residuals still apply.
            if !order_by_id||count{
                for i in t.indexes.iter().filter(|i|i.key_kind==crate::relational::IndexKeyKind::Numeric&&i.predicate.is_none()&&i.included.is_empty()&&i.columns.len()==1){
                    let col=&t.schema.columns[i.column as usize];let mut bounds=Some((0u64,u64::MAX));let mut found=0usize;
                    for f in filters{
                        let Filter::Range(c,l,op)=f else{continue;};
                        if c!=&col.name{continue;}found+=1;
                        let value=l.typed(col.data_type)?;
                        let span=if matches!(value,Value::Null){None}else{
                            let k=crate::relational::encode_index_bound(&value,col.data_type)?;
                            match op{Comparison::Lt=>k.checked_sub(1).map(|hi|(0,hi)),Comparison::Le=>Some((0,k)),Comparison::Gt=>k.checked_add(1).map(|lo|(lo,u64::MAX)),Comparison::Ge=>Some((k,u64::MAX))}
                        };
                        bounds=bounds.zip(span).and_then(|((a,b),(c,d))|{let lo=a.max(c);let hi=b.min(d);(lo<=hi).then_some((lo,hi))});
                    }
                    if found>=2{return Ok(if i.unique{Plan::UniqueRange(i.name.clone(),col.name.clone(),bounds)}else{Plan::PostingRange(i.name.clone(),col.name.clone(),bounds)});}
                }
            }
            // Fall back to one safe existing indexed predicate, retaining all residual tests.
            for f in filters{let plan=choose_plan(t,&Some(f.clone()),false,order_by_id)?;if !matches!(plan,Plan::Scan){return Ok(plan);}}
            Ok(Plan::Scan)
        },
        Some(Filter::Match(c,q))=>{
            let idx=t.schema.column_index(c)?;
            if t.schema.columns[idx].data_type!=Type::Text{return Err(Error::Invalid("MATCH requires TEXT column"));}
            crate::fulltext::query(q)?;
            if let Some(i)=t.indexes.iter().find(|i|i.key_kind==crate::relational::IndexKeyKind::FullTextHash&&i.column as usize==idx){Ok(Plan::FullTextEq(i.name.clone(),c.clone(),q.clone()))}else{Ok(Plan::Scan)}
        },
        Some(Filter::Eq(c,l)) if c=="id"=>Ok(Plan::Primary(l.id()?)),
        Some(Filter::Range(c,l,op)) if c=="id"=>Ok(Plan::PrimaryRange(primary_bound(l.id()?,op))),
        Some(Filter::Eq(c,l))=>{
            let idx=t.schema.column_index(c)?;
            if let Some(i)=t.indexes.iter().find(|i|i.key_kind!=crate::relational::IndexKeyKind::FullTextHash&&i.predicate.is_none()&&i.included.is_empty()&&i.columns.len()==1&&i.column as usize==idx){
                let ty=t.schema.columns[idx].data_type;let v=l.typed(ty)?;
                if i.key_kind==crate::relational::IndexKeyKind::TextHash{Ok(Plan::TextEq(i.name.clone(),c.clone(),v))}
                else if i.key_kind==crate::relational::IndexKeyKind::CompositeHash{Ok(Plan::CompositeEq(i.name.clone(),vec![v]))}
                else if i.unique{Ok(Plan::UniqueEq(i.name.clone(),c.clone(),v))}
                else{let key=if matches!(v,Value::Null){None}else{Some(crate::relational::encode_index_bound(&v,ty)?)};Ok(Plan::PostingEq(i.name.clone(),c.clone(),key))}
            }else{Ok(Plan::Scan)}
        }
        Some(Filter::Range(c,l,op)) if c!="id"&&(!order_by_id||count)=>{
            let idx=t.schema.column_index(c)?;
            if let Some(i)=t.indexes.iter().find(|i|i.key_kind==crate::relational::IndexKeyKind::Numeric&&i.predicate.is_none()&&i.included.is_empty()&&i.columns.len()==1&&i.column as usize==idx){
                let v=l.typed(t.schema.columns[idx].data_type)?;
                let range=if matches!(v,Value::Null){None}else{
                    let k=crate::relational::encode_index_bound(&v,t.schema.columns[idx].data_type)?;
                    match op{Comparison::Lt=>k.checked_sub(1).map(|upper|(0,upper)),Comparison::Le=>Some((0,k)),Comparison::Gt=>k.checked_add(1).map(|lower|(lower,u64::MAX)),Comparison::Ge=>Some((k,u64::MAX))}
                };
                if i.unique{Ok(Plan::UniqueRange(i.name.clone(),c.clone(),range))}
                else{Ok(Plan::PostingRange(i.name.clone(),c.clone(),range))}
            }else{Ok(Plan::Scan)}
        }
        _=>Ok(Plan::Scan),
    }
}
fn plan_label(p:&Plan)->String{
    match p{Plan::Scan=>"TABLE SCAN".into(),Plan::MetadataCount=>"CATALOG ROW COUNT".into(),Plan::Primary(_)=>"PRIMARY B+ TREE LOOKUP".into(),Plan::PrimaryRange(_)=>"PRIMARY B+ TREE RANGE".into(),Plan::UniqueEq(n,_,_)=>format!("UNIQUE B+ TREE LOOKUP {n}"),Plan::UniqueRange(n,_,_)=>format!("UNIQUE B+ TREE RANGE {n}"),Plan::PostingEq(n,_,_)=>format!("NONUNIQUE B+ POSTING TREE LOOKUP {n}"),Plan::PostingRange(n,_,_)=>format!("NONUNIQUE B+ POSTING TREE RANGE {n}"),Plan::TextEq(n,_,_)=>format!("TEXT HASH B+ EQUALITY LOOKUP {n}"),Plan::CompositeEq(n,values)=>if values.len()==1{match &values[0]{Value::Uuid(_)=>format!("UUID HASH B+ EQUALITY LOOKUP {n}"),Value::Decimal(_)=>format!("DECIMAL HASH B+ EQUALITY LOOKUP {n}"),Value::Json(_)=>format!("JSON EXACT BYTES HASH B+ EQUALITY LOOKUP {n}"),_=>format!("TYPED HASH B+ EQUALITY LOOKUP {n}")}}else{format!("COMPOSITE HASH B+ EQUALITY LOOKUP {n}")},Plan::PartialEq(n,_,unique)=>format!("PARTIAL {} B+ EQUALITY LOOKUP {n}",if *unique{"UNIQUE"}else{"POSTING"}),Plan::FullTextEq(n,_,_)=>format!("FULLTEXT TOKEN HASH B+ POSTING LOOKUP {n}")}
}
fn explain_query(tx:&mut RelTx<'_>,stmt:&Stmt,out:&mut dyn FnMut(Event)->Result<()>)->Result<()>{
    match stmt{
        Stmt::Analytics(a)=>analytics::explain(tx,a,out),
        Stmt::Join(j)=>join::explain(tx,j,out),
        Stmt::ComplexJoin(j)=>complex_join::explain(tx,j,out),
        Stmt::Sort(q)=>sorting::explain(tx,q,out),
        Stmt::Select{table,projection,filter,count,order_by_id,..}=>{
            let t=tx.table(table)?;validate_filter(&t.schema,filter)?;
            let (names,_)=if *count{(Vec::new(),Vec::new())}else{resolve_projection(&t.schema,projection)?};
            let covering=if *count||json_projection(projection){None}else{choose_covering(&t,filter,&names)?};
            let label=if let Some((index,_))=covering{format!("COVERING UNIQUE B+ INDEX-ONLY EQUALITY LOOKUP {index}")}else{plan_label(&choose_plan(&t,filter,*count,*order_by_id)?)};
            out(Event::Columns(vec!["plan".into()]))?;out(Event::Row(vec![Value::Text(label)]))
        }
        _=>Err(Error::Invalid("EXPLAIN requires SELECT")),
    }
}
/// Cooperative per-query work and deadline control. Counts SQL operator
/// work units (examined input rows, logical join probes, sort merge rows,
/// and DML rows), not bytes/pages or CPU cycles. Cancellation never reverses
/// an already acknowledged durable commit.
#[derive(Debug,Default)]
pub struct QueryControl{
    deadline:Option<std::time::Instant>,
    max_work:Option<u64>,
    cancelled:Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    work:u64,
}
impl QueryControl{
    pub fn new(timeout:Option<std::time::Duration>,max_work:Option<u64>,cancelled:Option<std::sync::Arc<std::sync::atomic::AtomicBool>>)->Result<Self>{
        let deadline=match timeout{Some(t)=>Some(std::time::Instant::now().checked_add(t).ok_or(Error::Invalid("query deadline overflow"))?),None=>None};
        Ok(Self{deadline,max_work,cancelled,work:0})
    }
    pub fn work(&self)->u64{self.work}
    pub fn check(&self)->Result<()>{
        if self.cancelled.as_ref().is_some_and(|v|v.load(std::sync::atomic::Ordering::Acquire)){return Err(Error::Invalid("query cancelled"));}
        if self.deadline.is_some_and(|d|std::time::Instant::now()>=d){return Err(Error::Invalid("query deadline exceeded"));}
        Ok(())
    }
    pub(super) fn charge(&mut self)->Result<()>{
        self.check()?;
        let next=self.work.checked_add(1).ok_or(Error::Invalid("query work budget exceeded"))?;
        if self.max_work.is_some_and(|max|next>max){return Err(Error::Invalid("query work budget exceeded"));}
        self.work=next;Ok(())
    }
}
fn sql_type_name(ty:Type)->&'static str{
    match ty{Type::Integer=>"INTEGER",Type::Unsigned=>"UNSIGNED",Type::Real=>"REAL",Type::Boolean=>"BOOLEAN",Type::Text=>"TEXT",Type::Blob=>"BLOB",Type::Uuid=>"UUID",Type::Decimal=>"DECIMAL",Type::Date=>"DATE",Type::Time=>"TIME",Type::Timestamp=>"TIMESTAMP",Type::Json=>"JSON"}
}
fn metadata_columns(out:&mut dyn FnMut(Event)->Result<()>,names:&[&str])->Result<()>{
    out(Event::Columns(names.iter().map(|n|(*n).into()).collect()))
}
fn index_column_names(t:&crate::relational::TableInfo,cols:&[u16])->Result<String>{
    cols.iter().map(|i|t.schema.columns.get(*i as usize).map(|c|c.name.as_str()).ok_or(Error::Corrupt("catalog column ordinal"))).collect::<Result<Vec<_>>>().map(|v|v.join(","))
}
fn execute(
    tx: &mut RelTx<'_>,
    stmt: Stmt,
    control:&mut QueryControl,
    out: &mut dyn FnMut(Event) -> Result<()>,
) -> Result<()> {
    control.check()?;
    match stmt {
        Stmt::ShowTables(limit,mut skip)=>{
            metadata_columns(out,&["table_id","table_name","rows","auto_increment","high_water"])?;
            if limit==Some(0){return Ok(());}
            let mut emitted=0u64;
            tx.list_tables(|t|{
                control.charge()?;
                if skip>0{skip-=1;return Ok(true);}
                out(Event::Row(vec![Value::Unsigned(t.id),Value::Text(t.name.clone()),Value::Unsigned(t.rows),Value::Boolean(t.auto_high_water.is_some()),t.auto_high_water.map_or(Value::Null,Value::Unsigned)]))?;
                emitted=emitted.checked_add(1).ok_or(Error::Invalid("metadata row count overflow"))?;
                Ok(limit.is_none_or(|l|emitted<l))
            })
        }
        Stmt::Describe(name)=>{
            let t=tx.table(&name)?;
            metadata_columns(out,&["column_name","data_type","nullable","primary_key","has_default","default_value","auto_increment"])?;
            control.charge()?;
            out(Event::Row(vec![Value::Text("id".into()),Value::Text("UNSIGNED".into()),Value::Boolean(false),Value::Boolean(true),Value::Boolean(false),Value::Null,Value::Boolean(t.auto_high_water.is_some())]))?;
            for(i,c)in t.schema.columns.iter().enumerate(){control.charge()?;let default=t.constraints.default_value(i);
                out(Event::Row(vec![Value::Text(c.name.clone()),Value::Text(sql_type_name(c.data_type).into()),Value::Boolean(c.nullable),Value::Boolean(false),Value::Boolean(default.is_some()),default.cloned().unwrap_or(Value::Null),Value::Boolean(false)]))?;
            }Ok(())
        }
        Stmt::ShowIndexes(name)=>{
            let t=tx.table(&name)?;
            metadata_columns(out,&["index_name","key_kind","columns","unique","include","predicate_column","predicate_value","entries","distinct_values"])?;
            for i in &t.indexes{
                control.charge()?;
                let kind=match i.key_kind{crate::relational::IndexKeyKind::Numeric=>"ORDERED B+ TREE",crate::relational::IndexKeyKind::TextHash=>"TEXT HASH B+ TREE",crate::relational::IndexKeyKind::CompositeHash=>"TYPED HASH B+ TREE",crate::relational::IndexKeyKind::FullTextHash=>"FULL TEXT INVERTED INDEX"};
                let (p,v)=if let Some(p)=&i.predicate{(Value::Text(index_column_names(&t,&[p.column])?),p.value().clone())}else{(Value::Null,Value::Null)};
                out(Event::Row(vec![Value::Text(i.name.clone()),Value::Text(kind.into()),Value::Text(index_column_names(&t,&i.columns)?),Value::Boolean(i.unique),Value::Text(index_column_names(&t,&i.included)?),p,v,Value::Unsigned(i.entries),Value::Unsigned(i.distinct_values)]))?;
            }Ok(())
        }
        Stmt::ShowChecks(name)=>{
            let t=tx.table(&name)?;metadata_columns(out,&["column_name","operator","value"])?;
            for(c,op,v)in t.constraints.checks(){control.charge()?;let symbol=match op{CheckOp::Eq=>"=",CheckOp::Lt=>"<",CheckOp::Le=>"<=",CheckOp::Gt=>">",CheckOp::Ge=>">="};out(Event::Row(vec![Value::Text(index_column_names(&t,&[*c])?),Value::Text(symbol.into()),v.clone()]))?;}Ok(())
        }
        Stmt::ShowForeignKeys(name)=>{
            let t=tx.table(&name)?;metadata_columns(out,&["column_name","parent_table_id","parent_column","on_delete","on_update"])?;
            for fk in &t.foreign_keys{control.charge()?;out(Event::Row(vec![Value::Text(index_column_names(&t,&[fk.column])?),Value::Unsigned(fk.parent_table),Value::Text("id".into()),Value::Text("RESTRICT".into()),Value::Text("RESTRICT".into())]))?;}Ok(())
        }
        Stmt::ShowStatus=>{
            let s=tx.committed_stats()?;metadata_columns(out,&["metric","value"])?;
            for (name,v)in [("format_version",Value::Unsigned(s.format_version.into())),("generation",Value::Unsigned(s.generation)),("page_size",Value::Unsigned(s.page_size.into())),("page_count",Value::Unsigned(s.page_count)),("tables",Value::Unsigned(s.record_count)),("physical_file_bytes",Value::Unsigned(s.physical_file_bytes)),("encrypted",Value::Boolean(s.encrypted)),("header_degraded",Value::Boolean(s.header_degraded)),("cache_hits",Value::Unsigned(s.cache_hits)),("cache_misses",Value::Unsigned(s.cache_misses))]{control.charge()?;out(Event::Row(vec![Value::Text(name.into()),v]))?;}Ok(())
        }
        Stmt::CreateFullText(name,table,column)=>{tx.create_fulltext_index(&name,&table,&column)?;out(Event::Affected(0))}
        Stmt::CreateCovering(name,table,column,included)=>{tx.create_covering_index(&name,&table,&column,&included)?;out(Event::Affected(0))}
        Stmt::CreatePartial(name,table,column,predicate,value,unique)=>{
            let t=tx.table(&table)?;let ty=t.schema.columns[t.schema.column_index(&predicate)?].data_type;
            tx.create_partial_index(&name,&table,&column,&predicate,value.typed(ty)?,unique)?;out(Event::Affected(0))
        }
        Stmt::CreateComposite(name,table,cols,unique)=>{tx.create_composite_index(&name,&table,&cols,unique)?;out(Event::Affected(0))}
        Stmt::CreateIndex(name,table,col)=>{tx.create_index(&name,&table,&col)?;out(Event::Affected(0))}
        Stmt::CreateUnique(name,table,col)=>{tx.create_unique_index(&name,&table,&col)?;out(Event::Affected(0))}
        Stmt::RenameTable(old,new)=>{tx.rename_table(&old,&new)?;out(Event::Affected(0))}
        Stmt::RenameColumn(table,old,new)=>{tx.rename_column(&table,&old,&new)?;out(Event::Affected(0))}
        Stmt::AddColumn(table,col,default,checks)=>{tx.add_column(&table,col,default,checks)?;out(Event::Affected(0))}
        Stmt::DropIndex(name)=>{tx.drop_index(&name)?;out(Event::Affected(0))}
        Stmt::DropTable(name)=>{tx.drop_table(&name)?;out(Event::Affected(0))}
        Stmt::RebuildIndex(name)=>{tx.rebuild_index(&name)?;out(Event::Affected(0))}
        Stmt::Analytics(a)=>analytics::execute(tx,a,control,out),
        Stmt::Join(j)=>join::execute(tx,j,control,out),
        Stmt::ComplexJoin(j)=>complex_join::execute(tx,j,control,out),
        Stmt::Sort(q)=>sorting::execute(tx,q,control,out),
        Stmt::Explain(stmt)=>explain_query(tx,&stmt,out),
        Stmt::ExplainAnalyze(stmt)=>{
            // Parser admits SELECT only; recheck here as a defense in depth.
            if !matches!(*stmt,Stmt::Select{..}|Stmt::Analytics(_)|Stmt::Join(_)|Stmt::ComplexJoin(_)|Stmt::Sort(_)){return Err(Error::Invalid("EXPLAIN ANALYZE requires SELECT"));}
            let mut label=None;
            explain_query(tx,&stmt,&mut |event|{
                if let Event::Row(mut values)=event{if values.len()!=1||label.is_some(){return Err(Error::Corrupt("EXPLAIN plan output"));}label=values.pop();}
                Ok(())
            })?;
            let label=label.ok_or(Error::Corrupt("EXPLAIN plan missing"))?;
            let mut rows=0u64;let start=std::time::Instant::now();
            execute(tx,*stmt,control,&mut |event|{
                if matches!(event,Event::Row(_)){rows=rows.checked_add(1).ok_or(Error::Invalid("ANALYZE row count overflow"))?;}
                Ok(())
            })?;
            let elapsed=u64::try_from(start.elapsed().as_micros()).map_err(|_|Error::Invalid("ANALYZE time overflow"))?;
            out(Event::Columns(vec!["plan".into(),"returned_rows".into(),"elapsed_us".into()]))?;
            out(Event::Row(vec![label,Value::Unsigned(rows),Value::Unsigned(elapsed)]))
        }
        Stmt::Create(n,s,constraints,refs,auto_increment)=>{
            tx.create_table_with_options(&n,s,constraints,refs,auto_increment)?;
            out(Event::Affected(0))
        }
        Stmt::Insert(n,names,rows)=>{
            let t=tx.table(&n)?;let positions=insert_positions(&t,names)?;let mut high=t.auto_high_water;
            let iter=rows.into_iter().map(|r|{control.charge()?;materialize_insert_row(&t,&positions,r,&mut high)});
            let n=tx.insert_many(&n,iter)?;out(Event::Affected(n))
        }
        Stmt::Update(n, assign, id) => {
            control.charge()?;
            execute_point_update(tx,&n,assign,id,out)
        }
        Stmt::Delete(n, id) => {
            control.charge()?;
            let removed = tx.delete(&n, id)?;
            out(Event::Affected(u64::from(removed)))
        }
        Stmt::Select {
            table,
            projection,
            count,
            filter,
            limit,
            offset,
            order_by_id,
        } => {
            let t = tx.table(&table)?;
            let plan=choose_plan(&t,&filter,count,order_by_id)?;
            let schema = t.schema.clone();
            validate_filter(&schema, &filter)?;
            let has_json=json_projection(&projection);
            let (names,fields)=if count{(vec!["count".into()],Vec::new())}else{resolve_projection(&schema,&projection)?};
            // The common full-row projection can move the decoded owned values
            // rather than allocating/copying every string, BLOB and JSON twice.
            let full_row = fields.len()==schema.columns.len()+1
                && matches!(fields.first(),Some(OutputField::Id))
                && fields[1..].iter().enumerate().all(|(i,field)|matches!(field,OutputField::Column(j) if *j==i));
            if !count&&!has_json{
                if let Some((index,key))=choose_covering(&t,&filter,&names)?{
                    out(Event::Columns(names.clone()))?;
                    if limit!=Some(0)&&offset==0{
                        control.charge()?;
                        if let Some(values)=tx.lookup_covering(&table,&index,&key,&names)?{out(Event::Row(values))?;}
                    }
                    return Ok(());
                }
            }
            out(Event::Columns(names))?;
            if limit == Some(0)||count&&offset>0 {
                return Ok(());
            }
            let mut n = 0u64;let mut skip=offset;
            let mut visit = |row: Row| -> Result<bool> {
                control.charge()?;
                if predicate(&schema, &row, &filter)? {
                    if !count&&skip>0{skip-=1;return Ok(true);}
                    n = n.checked_add(1).ok_or(Error::Invalid("count overflow"))?;
                    if !count {
                        if has_json{
                            let mut values=Vec::with_capacity(fields.len());let mut bytes=0usize;
                            for field in &fields{
                                control.check()?;
                                let v=match field{OutputField::Id=>Value::Unsigned(row.id),OutputField::Column(i)=>row.values[*i].clone(),OutputField::Json(i,j)=>j.result(&row.values[*i])?};
                                bytes=bytes.checked_add(projected_bytes(&v)).ok_or(Error::Invalid("JSON projection bytes"))?;
                                if bytes>16*1024*1024{return Err(Error::Invalid("JSON projection exceeds 16 MiB"));}
                                values.push(v);
                            }
                            out(Event::Row(values))?;
                        }else if full_row{
                            let mut values=row.values;
                            values.insert(0,Value::Unsigned(row.id));
                            out(Event::Row(values))?;
                        }else{
                            out(Event::Row(fields.iter().map(|field|match field{OutputField::Id=>Value::Unsigned(row.id),OutputField::Column(i)=>row.values[*i].clone(),OutputField::Json(..)=>unreachable!("non-JSON projection")}).collect()))?;
                        }
                    }
                }
                Ok(count || limit.is_none_or(|l| n < l))
            };
            match plan{
                Plan::MetadataCount=>n=t.rows,
                Plan::Primary(id)=>{if let Some(r)=tx.get_resolved(&t,id)?{visit(r)?;}},
                Plan::PrimaryRange(range)=>{if let Some((lo,hi))=range{tx.scan(&table,lo,hi,&mut visit)?;}},
                Plan::UniqueEq(_,column,value)=>{if let Some(r)=tx.lookup_unique(&table,&column,&value)?{visit(r)?;}},
                Plan::UniqueRange(_,column,range)=>{if let Some((lo,hi))=range{tx.scan_unique_encoded(&table,&column,lo,hi,&mut visit)?;}},
                Plan::PostingEq(_,column,key)=>{if let Some(k)=key{tx.scan_posting_encoded(&table,&column,k,k,&mut visit)?;}},
                Plan::PostingRange(_,column,range)=>{if let Some((lo,hi))=range{tx.scan_posting_encoded(&table,&column,lo,hi,&mut visit)?;}},
                Plan::TextEq(_,column,value)=>tx.scan_text_eq(&table,&column,&value,&mut visit)?,
                Plan::CompositeEq(index,values)=>tx.scan_composite_eq(&table,&index,&values,&mut visit)?,
                Plan::PartialEq(index,value,_)=>tx.scan_partial_eq(&table,&index,&value,&mut visit)?,
                Plan::FullTextEq(_,column,query)=>tx.scan_fulltext_match(&table,&column,&query,&mut visit)?,
                Plan::Scan=>tx.scan(&table,0,u64::MAX,&mut visit)?,
            }
            if count {
                out(Event::Row(vec![Value::Unsigned(n)]))?;
            }
            Ok(())
        }
        _ => Err(Error::Invalid(
            "transaction wrapper must surround entire script",
        )),
    }
}
/// Execute bounded input as a single atomic script. Optional BEGIN ... COMMIT/ROLLBACK wrapper.
/// Streamed events are provisional until final transaction event. An error rolls back all writes.
fn execute_point_update(
    tx:&mut RelTx<'_>,table:&str,assign:Vec<(String,Literal)>,id:u64,
    out:&mut dyn FnMut(Event)->Result<()>,
)->Result<()>{
    let t=tx.table(table)?;
    let mut row=tx.get(table,id)?.ok_or(Error::NotFound)?;
    for(c,v)in assign{
        let i=t.schema.column_index(&c)?;
        row.values[i]=v.typed(t.schema.columns[i].data_type)?;
    }
    tx.update(table,row)?;
    out(Event::Affected(1))
}

/// Batch only adjacent, same-table point replacements with no intervening
/// statement or savepoint. The parser already
/// bounds script memory. The original authorization pass stays unchanged.
fn execute_update_run(
    tx:&mut RelTx<'_>, first:Stmt,
    rest:&mut std::iter::Peekable<std::vec::IntoIter<Stmt>>,
    control:&mut QueryControl,out:&mut dyn FnMut(Event)->Result<()>,
    remote:bool,
)->Result<()>{
    control.check()?;
    let Stmt::Update(table,assign,id)=first else{unreachable!()};
    if matches!(rest.peek(),Some(Stmt::Update(next,_,_)) if next==&table){
        // Preserve per-statement work charging and affected events. Indexed
        // runs keep their catalog descriptor private until the group ends.
        if remote {control.charge()?;}
        control.charge()?;
        let grouped=std::iter::once(Ok((id,assign))).chain(std::iter::from_fn(|| {
            if !matches!(rest.peek(),Some(Stmt::Update(next,_,_)) if next==&table){return None;}
            match rest.next(){Some(Stmt::Update(_,assign,id))=>Some((id,assign)),_=>unreachable!()}
        }).map(|entry|{
            if remote {control.charge()?;} // remote batch's outer statement charge
            control.charge()?;              // original point update charge
            Ok(entry)
        }));
        tx.update_many_mapped(&table,grouped,|schema,row,assign|{
            for (col,value) in assign{
                let i=schema.column_index(&col)?;
                row.values[i]=value.typed(schema.columns[i].data_type)?;
            }
            Ok(())
        },||out(Event::Affected(1)))?;
        control.check()
    }else{
        if remote {control.charge()?;}
        execute(tx,Stmt::Update(table,assign,id),control,out)
    }
}
fn insert_positions(t:&crate::relational::TableInfo,names:Option<Vec<String>>)->Result<Vec<usize>>{
    let schema=&t.schema;
    if let Some(names)=names{
        let mut seen=std::collections::BTreeSet::new();let mut pos=Vec::with_capacity(names.len());
        for name in names{
            let i=if name=="id"{0}else{schema.column_index(&name)?+1};
            if !seen.insert(i){return Err(Error::Invalid("duplicate INSERT column"));}pos.push(i);
        }
        if !seen.contains(&0)&&t.auto_high_water.is_none(){return Err(Error::Invalid("INSERT requires explicit primary ID"));}
        Ok(pos)
    }else{Ok((0..schema.columns.len()+1).collect())}
}
fn materialize_insert_row(t:&crate::relational::TableInfo,positions:&[usize],r:Vec<Literal>,high:&mut Option<u64>)->Result<Row>{
    let schema=&t.schema;
    if r.len()!=positions.len(){return Err(Error::Invalid("INSERT value/column count mismatch"));}
    let mut values=vec![None;schema.columns.len()];let mut id=None;
    for(literal,pos)in r.iter().zip(positions){
        if *pos==0{if !matches!(literal,Literal::Default){id=Some(literal.id()?);}}
        else if !matches!(literal,Literal::Default){values[*pos-1]=Some(literal.typed(schema.columns[*pos-1].data_type)?);}
    }
    let values=t.materialize_values(values)?;
    let id=match id{Some(id)=>id,None=>high.ok_or(Error::Invalid("INSERT requires explicit primary ID"))?.checked_add(1).ok_or(Error::Invalid("auto ID exhausted"))?};
    if let Some(h)=high.as_mut(){*h=(*h).max(id);}Ok(Row{id,values})
}
/// Stream adjacent INSERTs, even with different column lists and row counts,
/// retaining the private ID high-water mark and each statement's affected event.
fn execute_insert_run(
    tx:&mut RelTx<'_>,first:Stmt,
    rest:&mut std::iter::Peekable<std::vec::IntoIter<Stmt>>,
    control:&mut QueryControl,out:&mut dyn FnMut(Event)->Result<()>,remote:bool,
)->Result<()>{
    control.check()?;
    let Stmt::Insert(table,names,rows)=first else{unreachable!()};
    if !matches!(rest.peek(),Some(Stmt::Insert(next,_,_)) if next==&table){
        if remote{control.charge()?;}return execute(tx,Stmt::Insert(table,names,rows),control,out);
    }
    if remote{control.charge()?;}
    let t=tx.table(&table)?;let mut high=t.auto_high_water;
    let mut active=Some((insert_positions(&t,names)?,rows.into_iter()));
    let items=std::iter::from_fn(||loop{
        if let Some((positions,rows))=active.as_mut(){
            if let Some(r)=rows.next(){
                return Some((||{control.charge()?;materialize_insert_row(&t,positions,r,&mut high).map(Some)})());
            }
            active=None;return Some(Ok(None));
        }
        if !matches!(rest.peek(),Some(Stmt::Insert(next,_,_)) if next==&table){return None;}
        let Some(Stmt::Insert(_,names,rows))=rest.next()else{unreachable!()};
        let prepared=(||{control.check()?;if remote{control.charge()?;}
            Ok::<_,Error>((insert_positions(&t,names)?,rows.into_iter()))
        })();
        match prepared{Ok(next)=>active=Some(next),Err(e)=>return Some(Err(e))}
    });
    tx.insert_many_events(&table,items,|count|out(Event::Affected(count)))?;
    control.check()
}
/// Coalesce adjacent point DELETE statements without crossing statement,
/// savepoint, table or query boundaries; preserve original work/affected events.
fn execute_delete_run(
    tx:&mut RelTx<'_>,first:Stmt,
    rest:&mut std::iter::Peekable<std::vec::IntoIter<Stmt>>,
    control:&mut QueryControl,out:&mut dyn FnMut(Event)->Result<()>,remote:bool,
)->Result<()>{
    control.check()?;
    let Stmt::Delete(table,id)=first else{unreachable!()};
    if matches!(rest.peek(),Some(Stmt::Delete(next,_)) if next==&table){
        if remote{control.charge()?;}control.charge()?;
        let grouped=std::iter::once(Ok(id)).chain(std::iter::from_fn(||{
            if !matches!(rest.peek(),Some(Stmt::Delete(next,_)) if next==&table){return None;}
            match rest.next(){Some(Stmt::Delete(_,id))=>Some(id),_=>unreachable!()}
        }).map(|id|{if remote{control.charge()?;}control.charge()?;Ok(id)}));
        tx.delete_many_mapped(&table,grouped,|removed|out(Event::Affected(u64::from(removed))))?;
        control.check()
    }else{
        if remote{control.charge()?;}execute(tx,Stmt::Delete(table,id),control,out)
    }
}
pub fn execute_script(
    db: &mut RelDb,
    sql: &str,
    out: impl FnMut(Event) -> Result<()>,
) -> Result<()> {
    execute_script_controlled(db,sql,&mut QueryControl::default(),out)
}
pub fn execute_script_controlled(
    db:&mut RelDb,sql:&str,control:&mut QueryControl,mut out:impl FnMut(Event)->Result<()>,
)->Result<()>{
    control.check()?;
    let mut p = Parser {
        tokens: tokenize(sql)?,
        i: 0,
    };
    let mut stmts = Vec::new();
    while p.peek().is_some() {
        if p.sym(';') {
            continue;
        }
        stmts.push(p.statement()?);
        if p.peek().is_some() {
            p.expect(';')?;
        }
    }
    if stmts.is_empty() {
        return Err(Error::Invalid("empty SQL script"));
    }
    let begin = matches!(stmts.first(), Some(Stmt::Begin));
    if begin {
        stmts.remove(0);
    }
    let rollback = if begin {
        match stmts.pop() {
            Some(Stmt::Commit) => false,
            Some(Stmt::Rollback) => true,
            _ => return Err(Error::Invalid("BEGIN requires COMMIT or ROLLBACK")),
        }
    } else {
        false
    };
    if stmts
        .iter()
        .any(|s| matches!(s, Stmt::Begin | Stmt::Commit | Stmt::Rollback))
    {
        return Err(Error::Invalid(
            "only one explicit transaction wrapper supported",
        ));
    }
    if !begin&&stmts.iter().any(|s|matches!(s,Stmt::Savepoint(_)|Stmt::RollbackTo(_)|Stmt::ReleaseSavepoint(_))){
        return Err(Error::Invalid("savepoints require BEGIN ... COMMIT/ROLLBACK script"));
    }
    let mut tx = db.transaction()?;
    let mut stmts=stmts.into_iter().peekable();
    while let Some(s)=stmts.next() {
        if let Some(table)=point_mutation_table(&s){
            if stmts.peek().and_then(point_mutation_table)==Some(table)&&!tx.table(table)?.indexes.is_empty(){
                execute_mixed_local_run(&mut tx,s,&mut stmts,control,&mut out,false)?;control.check()?;continue;
            }
        }
        match s{
            Stmt::Savepoint(name)=>tx.savepoint(&name)?,
            Stmt::RollbackTo(name)=>tx.rollback_to_savepoint(&name)?,
            Stmt::ReleaseSavepoint(name)=>tx.release_savepoint(&name)?,
            update@Stmt::Update(..)=>execute_update_run(&mut tx,update,&mut stmts,control,&mut out,false)?,
            delete@Stmt::Delete(..)=>execute_delete_run(&mut tx,delete,&mut stmts,control,&mut out,false)?,
            insert@Stmt::Insert(..)=>execute_insert_run(&mut tx,insert,&mut stmts,control,&mut out,false)?,
            other=>execute(&mut tx,other,control,&mut out)?,
        }
        control.check()?;
    }
    if rollback {
        tx.rollback();
        out(Event::Transaction("rollback"))
    } else {
        tx.commit()?;
        out(Event::Transaction("commit"))
    }
}


/// A bounded, reusable, single-statement SQL token stream.
/// Only positional `?` value parameters are supported. The SQL text is tokenized
/// once; syntax, schema and bound types are checked before or during execution.
/// This is not a cached cost-based query plan, and does not bind identifiers.
#[derive(Clone,Debug)]
struct PrimaryTemplate{table:String,projection:Vec<SimpleProjection>,count:bool,limit:Option<u64>,offset:u64,order_by_id:bool}
impl PrimaryTemplate{
    fn try_compile(tokens:&[Tok],parameters:usize)->Option<Self>{
        if parameters!=1{return None;}
        // Parse with a sentinel value only in the sole parameter position.
        // Accept exclusively a syntactically complete simple ID equality SELECT.
        let mut p=Parser{tokens:tokens.iter().map(|t|if *t==Tok::Param{Tok::Bound(Value::Unsigned(0))}else{t.clone()}).collect(),i:0};
        let stmt=p.statement().ok()?;
        if p.peek().is_some(){return None;}
        if let Stmt::Select{table,projection,count,filter:Some(Filter::Eq(column,Literal::Bound(Value::Unsigned(0)))),limit,offset,order_by_id}=stmt{
            if column=="id"{return Some(Self{table,projection,count,limit,offset,order_by_id});}
        }
        None
    }
    fn bind(&self,value:&Value)->Stmt{
        Stmt::Select{table:self.table.clone(),projection:self.projection.clone(),count:self.count,
            filter:Some(Filter::Eq("id".into(),Literal::Bound(value.clone()))),limit:self.limit,offset:self.offset,order_by_id:self.order_by_id}
    }
}
#[derive(Clone, Debug)]
pub struct PreparedStatement {
    tokens: Vec<Tok>,
    parameter_count: usize,
    primary:Option<PrimaryTemplate>,
}

impl PreparedStatement {
    pub fn prepare(sql: &str) -> Result<Self> {
        let mut tokens = tokenize(sql)?;
        while tokens.last() == Some(&Tok::Sym(';')) {
            tokens.pop();
        }
        if tokens.is_empty() || tokens.iter().any(|t| *t == Tok::Sym(';')) {
            return Err(Error::Invalid("prepare requires exactly one SQL statement"));
        }
        let parameter_count = tokens.iter().filter(|t| **t == Tok::Param).count();
        let primary=PrimaryTemplate::try_compile(&tokens,parameter_count);
        Ok(Self { tokens, parameter_count, primary })
    }

    pub fn parameter_count(&self) -> usize {
        self.parameter_count
    }

    fn bound_statement(&self,parameters:&[Value])->Result<Stmt>{
        if parameters.len() != self.parameter_count {
            return Err(Error::Invalid("SQL parameter count mismatch"));
        }
        let mut size = 0usize;
        for v in parameters {
            let bytes = match v {
                Value::Text(s) => s.len(),
                Value::Blob(b) => b.len(),
                Value::Json(j) => j.as_bytes().len(),
                Value::Uuid(_) => 16,
                Value::Decimal(_) => 17,
                Value::Real(n) if !n.is_finite() => {
                    return Err(Error::Invalid("nonfinite real parameter"));
                }
                _ => 8,
            };
            size = size.checked_add(bytes).ok_or(Error::Invalid("SQL parameter size overflow"))?;
            if size > crate::MAX_VALUE {
                return Err(Error::Invalid("SQL parameter bytes exceed 16 MiB"));
            }
        }
        if let Some(primary)=&self.primary{return Ok(primary.bind(&parameters[0]));}
        let mut bindings = parameters.iter();
        let tokens = self.tokens.iter().map(|t| {
            if *t == Tok::Param {
                Ok(Tok::Bound(bindings.next().ok_or(Error::Invalid("unbound SQL parameter"))?.clone()))
            } else {
                Ok(t.clone())
            }
        }).collect::<Result<Vec<_>>>()?;
        let mut p = Parser { tokens, i: 0 };
        let stmt = p.statement()?;
        if p.peek().is_some() || matches!(stmt, Stmt::Begin | Stmt::Commit | Stmt::Rollback | Stmt::Savepoint(_) | Stmt::RollbackTo(_) | Stmt::ReleaseSavepoint(_)) {
            return Err(Error::Invalid("prepare requires one non-transaction statement"));
        }
        Ok(stmt)
    }

    /// Value binding is typed at tokenizer boundary and bounded by native
    /// value budget. Data is never interpreted as SQL source.
    pub fn execute(&self,db:&mut RelDb,parameters:&[Value],out:impl FnMut(Event)->Result<()>)->Result<()>{
        self.execute_controlled(db,parameters,&mut QueryControl::default(),out)
    }
    pub fn execute_controlled(&self,db:&mut RelDb,parameters:&[Value],control:&mut QueryControl,mut out:impl FnMut(Event)->Result<()>)->Result<()>{
        control.check()?;
        let stmt=self.bound_statement(parameters)?;
        let mut tx=db.transaction()?;
        execute(&mut tx,stmt,control,&mut out)?;
        control.check()?;
        tx.commit()?;
        out(Event::Transaction("commit"))
    }

    #[cfg(feature="server")]
    pub(crate) fn validate_remote_read_only(&self,parameters:&[Value])->Result<()>{
        match self.bound_statement(parameters)?{
            Stmt::Select{..}|Stmt::ShowTables(..)|Stmt::Describe(_)|Stmt::ShowIndexes(_)|Stmt::ShowChecks(_)|Stmt::ShowStatus=>Ok(()),
            Stmt::Explain(inner) if matches!(*inner,Stmt::Select{..})=>Ok(()),
            _=>Err(Error::Invalid("remote read-only query required")),
        }
    }
    /// One parsed read-only statement, never a mutating script. Used by
    /// Studio when a plaintext database has no cryptographic owner proof.
    /// This is an API restriction, not OS permissions on plaintext files.
    pub fn execute_read_only(&self,db:&mut RelDb,parameters:&[Value],control:&mut QueryControl,mut out:impl FnMut(Event)->Result<()>)->Result<()>{
        control.check()?;
        let stmt=self.bound_statement(parameters)?;
        if !matches!(&stmt,Stmt::Select{..}|Stmt::Analytics(_)|Stmt::Join(_)|Stmt::ComplexJoin(_)|Stmt::Sort(_)|Stmt::Explain(_)|Stmt::ExplainAnalyze(_)|Stmt::ShowTables(..)|Stmt::Describe(_)|Stmt::ShowIndexes(_)|Stmt::ShowChecks(_)|Stmt::ShowForeignKeys(_)|Stmt::ShowStatus){
            return Err(Error::Invalid("read-only SQL operation required"));
        }
        let mut tx=db.transaction()?;
        execute(&mut tx,stmt,control,&mut out)?;
        control.check()?;
        tx.commit()?;
        out(Event::Transaction("commit"))
    }

    /// Remote surface deliberately permits only one read or DML statement.
    /// Resolve the actual parsed table inside the same transaction, and
    /// authorize its persistent ID before accessing any row or index.
    #[cfg(feature="server")]
    pub(crate) fn execute_authorized(
        &self,db:&mut RelDb,parameters:&[Value],control:&mut QueryControl,
        mut authorize:impl FnMut(&str,u64,bool)->Result<()>,
        mut out:impl FnMut(Event)->Result<()>
    )->Result<()>{
        let stmt=self.bound_statement(parameters)?;
        let mut tx=db.transaction()?;
        match stmt {
            Stmt::ShowTables(limit,mut skip)=>{
                // Catalog pages are formed *after* ACL filtering; never expose
                // unauthorized table names, IDs, counts, offsets or high-water.
                metadata_columns(&mut out,&["table_id","table_name","rows","auto_increment","high_water"])?;
                if limit!=Some(0) {
                    let mut emitted=0u64;
                    tx.list_tables(|t|{
                        control.charge()?;
                        match authorize(&t.name,t.id,false){
                            Ok(())=>{},
                            Err(Error::Invalid("remote table access denied"))=>return Ok(true),
                            Err(e)=>return Err(e),
                        }
                        if skip>0{skip-=1;return Ok(true);}
                        out(Event::Row(vec![Value::Unsigned(t.id),Value::Text(t.name.clone()),Value::Unsigned(t.rows),Value::Boolean(t.auto_high_water.is_some()),t.auto_high_water.map_or(Value::Null,Value::Unsigned)]))?;
                        emitted=emitted.checked_add(1).ok_or(Error::Invalid("metadata row count overflow"))?;
                        Ok(limit.is_none_or(|l|emitted<l))
                    })?;
                }
            }
            Stmt::Describe(ref name)|Stmt::ShowIndexes(ref name)|Stmt::ShowChecks(ref name)=>{
                authorize_table(&mut tx,name,false,&mut authorize)?;
                execute(&mut tx,stmt,control,&mut out)?;
            }
            Stmt::ShowStatus=>{
                // ID 0 is a reserved authorization sentinel. Server accepts
                // it only for an administrator; never returns global metadata to scoped accounts.
                authorize("",0,false)?;
                execute(&mut tx,stmt,control,&mut out)?;
            }
            _=>{
                authorize_remote_statement(&mut tx,&stmt,&mut authorize,false)?;
                execute(&mut tx,stmt,control,&mut out)?;
            }
        }
        control.check()?;
        tx.commit()?;
        // Final outcome cannot retroactively cancel committed mutation.
        let _=out(Event::Transaction("commit"));
        Ok(())
    }

}

/// Resolve all statement dependencies using persistent table IDs before
/// executing any batch statement. DDL and unsupported query shapes remain denied.
fn authorize_remote_statement(tx:&mut RelTx<'_>,stmt:&Stmt,authorize:&mut impl FnMut(&str,u64,bool)->Result<()>,expanded:bool)->Result<()>{
    // New explicit batch command expands read-only operators, never DDL.
    // Join authorization resolves both persistent table IDs before any row
    // access or plan output (including EXPLAIN/EXPLAIN ANALYZE).
    if expanded {
        match stmt {
            Stmt::Explain(inner)|Stmt::ExplainAnalyze(inner) if matches!(inner.as_ref(),Stmt::Select{..}|Stmt::Analytics(_)|Stmt::Join(_)|Stmt::ComplexJoin(_)|Stmt::Sort(_)) =>
                return authorize_remote_statement(tx,inner,authorize,true),
            Stmt::Analytics(a)=>return authorize_table(tx,&a.table,false,authorize).map(|_|()),
            Stmt::Sort(q)=>return authorize_table(tx,&q.table,false,authorize).map(|_|()),
            Stmt::ComplexJoin(j)=>{for t in &j.tables{authorize_table(tx,&t.table,false,authorize)?;}return Ok(());},
            Stmt::Join(j)=>{
                authorize_table(tx,&j.left,false,authorize)?;
                authorize_table(tx,&j.right,false,authorize)?;
                return Ok(());
            },
            _=>{}
        }
    }
        let new_filter=match stmt{
            Stmt::Select{filter,projection,..}=>json_projection(projection)||json_filter(filter.as_ref())||matches!(filter,Some(Filter::And(_)|Filter::Match(..))),
            Stmt::Explain(inner)=>match inner.as_ref(){Stmt::Select{filter,projection,..}=>json_projection(projection)||json_filter(filter.as_ref())||matches!(filter,Some(Filter::And(_)|Filter::Match(..))),_=>false},
            _=>false,
        };
        if new_filter&&!expanded{return Err(Error::Invalid("remote SQL statement denied"));}
        let (table,write)=match stmt{
            Stmt::Select{table,..}=>(table.as_str(),false),
            Stmt::Explain(inner)=>match inner.as_ref(){Stmt::Select{table,..}=>(table.as_str(),false),_=>return Err(Error::Invalid("remote SQL statement denied"))},
            Stmt::Insert(table,_,_)|Stmt::Update(table,_,_)|Stmt::Delete(table,_)=>(table.as_str(),true),
            _=>return Err(Error::Invalid("remote SQL statement denied")),
        };
        let t=authorize_table(tx,table,write,authorize)?;
        if write{tx.authorize_fk_dependencies(&t,matches!(stmt,Stmt::Delete(..)),authorize)?;}
    Ok(())
}

fn authorize_table(tx:&mut RelTx<'_>,table:&str,write:bool,authorize:&mut impl FnMut(&str,u64,bool)->Result<()>)->Result<crate::relational::TableInfo>{
    let t=tx.find(table).map_err(|e|match e{Error::NotFound=>Error::Invalid("remote table access denied"),other=>other})?;
    authorize(&t.name,t.id,write)?;
    Ok(t)
}

/// Explicit bounded remote batch. Parsing, type binding and authorization of
/// every statement precede execution; no lock or transaction spans requests.
pub(crate) fn execute_remote_batch(
    db:&mut RelDb,sql:&str,parameters:&[Value],control:&mut QueryControl,
    mut authorize:impl FnMut(&str,u64,bool)->Result<()>,
    mut out:impl FnMut(Event)->Result<()>,
)->Result<()>{
    control.check()?;
    let stmts=parse_bounded_batch(sql,parameters)?;
    let mut tx=db.transaction()?;
    // Authorization includes FK dependencies, and occurs before any output.
    for stmt in &stmts{
        control.check()?;
        authorize_remote_statement(&mut tx,stmt,&mut authorize,true)?;
    }
    let mut stmts=stmts.into_iter().peekable();
    while let Some(stmt)=stmts.next(){
        if let Some(table)=point_mutation_table(&stmt){
            if stmts.peek().and_then(point_mutation_table)==Some(table)&&!tx.table(table)?.indexes.is_empty(){
                execute_mixed_local_run(&mut tx,stmt,&mut stmts,control,&mut out,true)?;control.check()?;continue;
            }
        }
        match stmt{
            update@Stmt::Update(..)=>execute_update_run(&mut tx,update,&mut stmts,control,&mut out,true)?,
            delete@Stmt::Delete(..)=>execute_delete_run(&mut tx,delete,&mut stmts,control,&mut out,true)?,
            insert@Stmt::Insert(..)=>execute_insert_run(&mut tx,insert,&mut stmts,control,&mut out,true)?,
            other=>{control.charge()?;execute(&mut tx,other,control,&mut out)?;}
        }
    }
    control.check()?;
    tx.commit()?;
    let _=out(Event::Transaction("commit"));
    Ok(())
}

fn parse_bounded_batch(sql:&str,parameters:&[Value])->Result<Vec<Stmt>>{
    parse_batch_with_limit(sql,parameters,256)
}
fn parse_batch_with_limit(sql:&str,parameters:&[Value],statement_limit:usize)->Result<Vec<Stmt>>{
    if parameters.len()>100_000{return Err(Error::Invalid("SQL batch parameter count bound"));}
    let mut bytes=0usize;
    for v in parameters{
        let n=match v{Value::Text(s)=>s.len(),Value::Blob(b)=>b.len(),Value::Json(j)=>j.as_bytes().len(),Value::Uuid(_)=>16,Value::Decimal(_)=>17,_=>8};
        bytes=bytes.checked_add(n).ok_or(Error::Invalid("SQL batch parameter size overflow"))?;
        if bytes>crate::MAX_VALUE{return Err(Error::Invalid("SQL batch parameter bytes exceed 16 MiB"));}
    }
    let tokens=tokenize(sql)?;
    let mut groups=tokens.split(|t|*t==Tok::Sym(';')).filter(|g|!g.is_empty());
    let mut stmts=Vec::new();
    let mut offset=0usize;
    for group in groups.by_ref(){
        if stmts.len()>=statement_limit{return Err(Error::Invalid("SQL batch statement limit"));}
        let parameter_count=group.iter().filter(|t|**t==Tok::Param).count();
        let end=offset.checked_add(parameter_count).ok_or(Error::Invalid("SQL parameter count overflow"))?;
        let bound=parameters.get(offset..end).ok_or(Error::Invalid("SQL parameter count mismatch"))?;
        let statement=PreparedStatement{tokens:group.to_vec(),parameter_count,primary:PrimaryTemplate::try_compile(group,parameter_count)};
        stmts.push(statement.bound_statement(bound)?);
        offset=end;
    }
    if stmts.is_empty()||offset!=parameters.len(){return Err(Error::Invalid("empty batch or SQL parameter count mismatch"));}
    Ok(stmts)
}
fn point_mutation_table(stmt:&Stmt)->Option<&str>{
    match stmt{Stmt::Insert(n,..)|Stmt::Update(n,..)|Stmt::Delete(n,..)=>Some(n),_=>None}
}
/// Adjacent same-table point DML in a local atomic batch is one indexed
/// catalog run, even if verbs alternate. Every statement still executes in
/// original order, charges work and emits its own provisional affected count.
/// SELECT/DDL/table/savepoint changes terminate the run. Remote execution
/// calls this only after its existing all-statement ACL pass and retains
/// the extra remote statement charge.
fn execute_mixed_local_run(
    tx:&mut RelTx<'_>,first:Stmt,rest:&mut std::iter::Peekable<std::vec::IntoIter<Stmt>>,
    control:&mut QueryControl,out:&mut dyn FnMut(Event)->Result<()>,remote:bool,
)->Result<()>{
    let table=point_mutation_table(&first).ok_or(Error::Invalid("mixed mutation statement"))?.to_owned();
    let mut first=Some(first);
    tx.mixed_indexed_run(&table,|rel,t|{
        let mut changed=false;
        loop{
            control.check()?;
            let next=if let Some(stmt)=first.take(){Some(stmt)}else if rest.peek().and_then(point_mutation_table)==Some(table.as_str()){rest.next()}else{None};
            let Some(stmt)=next else{break;};
            if remote{control.charge()?;}
            match stmt{
                Stmt::Insert(_,names,rows)=>{
                    let positions=insert_positions(t,names)?;let mut high=t.auto_high_water;let mut count=0u64;
                    for row in rows{control.charge()?;let row=materialize_insert_row(t,&positions,row,&mut high)?;
                        rel.mixed_insert(t,row)?;count=count.checked_add(1).ok_or(Error::Invalid("count overflow"))?;}
                    changed|=count!=0;out(Event::Affected(count))?;
                }
                Stmt::Update(_,assign,id)=>{
                    control.charge()?;rel.mixed_update(t,id,|schema,row|{
                        for(col,value)in assign{let i=schema.column_index(&col)?;row.values[i]=value.typed(schema.columns[i].data_type)?;}Ok(())
                    })?;
                    changed=true;out(Event::Affected(1))?;
                }
                Stmt::Delete(_,id)=>{
                    control.charge()?;let removed=rel.mixed_delete(t,id)?;changed|=removed;out(Event::Affected(u64::from(removed)))?;
                }
                _=>return Err(Error::Corrupt("nonmutation in mixed indexed run")),
            }
            control.check()?;
        }
        Ok(changed)
    })
}
/// Embedded-only atomic typed batch. The entire batch is syntactically
/// parsed and value-bound before opening a transaction. Explicit BEGIN/
/// COMMIT, savepoints and identifiers as bindings are rejected. The 16 MiB
/// binding and 100k token limits remain in force. Old single statement APIs
/// are unchanged; there is no new remote authorization path.
pub fn execute_local_atomic_batch(db:&mut RelDb,sql:&str,params:&[Value],mut out:impl FnMut(Event)->Result<()>)->Result<()>{
    let stmts=parse_batch_with_limit(sql,params,512)?;
    let mut control=QueryControl::default();
    let mut tx=db.transaction()?;
    let mut stmts=stmts.into_iter().peekable();
    while let Some(stmt)=stmts.next(){
        if let Some(table)=point_mutation_table(&stmt){
            if stmts.peek().and_then(point_mutation_table)==Some(table)&&!tx.table(table)?.indexes.is_empty(){
                execute_mixed_local_run(&mut tx,stmt,&mut stmts,&mut control,&mut out,false)?;control.check()?;continue;
            }
        }
        match stmt{
            update@Stmt::Update(..)=>execute_update_run(&mut tx,update,&mut stmts,&mut control,&mut out,false)?,
            delete@Stmt::Delete(..)=>execute_delete_run(&mut tx,delete,&mut stmts,&mut control,&mut out,false)?,
            insert@Stmt::Insert(..)=>execute_insert_run(&mut tx,insert,&mut stmts,&mut control,&mut out,false)?,
            other=>execute(&mut tx,other,&mut control,&mut out)?,
        }
        control.check()?;
    }
    tx.commit()?;
    // A callback refusal after the durable commit cannot roll it back.
    let _=out(Event::Transaction("commit"));
    Ok(())
}
fn snapshot_read_stmt(stmt:&Stmt)->bool{
    match stmt{
        Stmt::Select{..}|Stmt::Analytics(_)|Stmt::Sort(_)|Stmt::Join(_)|Stmt::ComplexJoin(_)=>true,
        Stmt::Explain(inner)|Stmt::ExplainAnalyze(inner)=>matches!(inner.as_ref(),Stmt::Select{..}|Stmt::Analytics(_)|Stmt::Sort(_)|Stmt::Join(_)|Stmt::ComplexJoin(_)),
        _=>false
    }
}
/// Execute one parsed read-only SQL statement on a retained snapshot
/// transaction, which must never publish a header or append pages.
pub(crate) fn snapshot_query(tx:&mut RelTx<'_>,sql:&str,parameters:&[Value],control:&mut QueryControl,
    mut observed:impl FnMut(&str,u64,bool)->Result<()>,mut out:impl FnMut(Event)->Result<()>
)->Result<()>{
    control.check()?;
    let stmt=PreparedStatement::prepare(sql)?.bound_statement(parameters)?;
    if !snapshot_read_stmt(&stmt){return Err(Error::Invalid("snapshot SQL read requires one supported SELECT or EXPLAIN"));}
    authorize_remote_statement(tx,&stmt,&mut observed,true)?;
    execute(tx,stmt,control,&mut out)?;control.check()
}
/// Parse and resolve dependencies on the exact snapshot before executing a
/// conditional batch on the current generation, including FK participants.
pub(crate) fn snapshot_batch_dependencies(tx:&mut RelTx<'_>,sql:&str,params:&[Value],control:&mut QueryControl,
    mut observe:impl FnMut(&str,u64,bool)->Result<()>
)->Result<()>{
    let statements=parse_bounded_batch(sql,params)?;
    for stmt in &statements{control.check()?;authorize_remote_statement(tx,stmt,&mut observe,true)?;}
    Ok(())
}

/// Convenience wrapper for one-off typed parameter binding.
pub fn execute_prepared(
    db: &mut RelDb,
    sql: &str,
    parameters: &[Value],
    out: impl FnMut(Event) -> Result<()>,
) -> Result<()> {
    // Keep one schema-independent primary-key template per local handle.
    // Values are still freshly bound and table/schema resolution happens
    // against the current transaction on every execution.
    let cached=db.cached_primary_sql.take();
    let (text,stmt)=match cached{
        Some((text,stmt)) if text==sql=>(Some(text),stmt),
        _=>(None,PreparedStatement::prepare(sql)?),
    };
    let result=stmt.execute(db,parameters,out);
    if stmt.primary.is_some(){db.cached_primary_sql=Some((text.unwrap_or_else(||sql.to_owned()),stmt));}
    result
}

#[cfg(test)]
mod seeded_sql_fuzz{
    use super::*;
    use crate::fuzz_regression::{Rng,mutate};
    #[test]
    fn seeded_mutated_sql_tokenizer_parser_no_panic_or_stall(){
        let seeds=[
            "CREATE TABLE words (id UNSIGNED PRIMARY KEY, word TEXT, n INTEGER)",
            "INSERT INTO words VALUES (18446744073709551615,'မြန်မာ',-3)",
            "INSERT INTO words VALUES (?, ?, ?)",
            "UPDATE words SET word='a''b' WHERE id=1",
            "DELETE FROM words WHERE id=1",
            "CREATE UNIQUE INDEX ix_word ON words(word)",
            "CREATE INDEX ix_number ON words(n)",
            "DROP INDEX ix_word; REINDEX ix_number",
            "EXPLAIN SELECT * FROM words WHERE word='မြန်မာ'",
            "SELECT count(*) FROM words WHERE n>=-1",
            "SELECT * FROM words WHERE word LIKE 'prefix%' ORDER BY id LIMIT 100",
            "BEGIN; SELECT * FROM words; ROLLBACK;",
            "CREATE TABLE blobdata (id UNSIGNED PRIMARY KEY, raw BLOB); INSERT INTO blobdata VALUES(1,x'00ff')",
        ];
        let mut rng=Rng(0x7410abd8993cfe12);
        let mut token_ok=0;let mut statement_ok=0;let mut rejected=0;
        for i in 0..100_000{
            let b=if i%19==0{
                let mut b=vec![0;rng.range(512)];rng.fill(&mut b);b
            }else{mutate(&mut rng,seeds[i%seeds.len()].as_bytes().to_vec(),true)};
            let text=String::from_utf8_lossy(&b);
            match tokenize(&text){
                Err(_)=>rejected+=1,
                Ok(tokens)=>{
                    token_ok+=1;
                    let mut p=Parser{tokens,i:0};let mut count=0;
                    while p.peek().is_some(){
                        let before=p.i;
                        if p.sym(';'){continue;}
                        match p.statement(){
                            Err(_)=>{rejected+=1;break;},
                            Ok(_)=>{statement_ok+=1;count+=1;assert!(p.i>before,"parser made no progress");}
                        }
                        if p.peek().is_some()&&!p.sym(';'){rejected+=1;break;}
                        assert!(count<=p.tokens.len());
                    }
                }
            }
            let _=PreparedStatement::prepare(&text);
        }
        assert!(token_ok>0&&statement_ok>0&&rejected>0);
        println!("sql fuzz seed=7410abd8993cfe12 cases=100000 tokenized={token_ok} parsed_statements={statement_ok} rejections={rejected}");
    }
}


#[cfg(test)]
mod seeded_sql_execution_fuzz{
    use super::*;
    use crate::fuzz_regression::{Rng,mutate};
    #[test]
    fn mutated_sql_scripts_never_publish_rollback_wrapped_changes(){
        let dir=tempfile::tempdir().unwrap();
        let mut db=RelDb::create(dir.path().join("fuzz.atomdb"),4096).unwrap();
        execute_script(&mut db,"CREATE TABLE words (id UNSIGNED PRIMARY KEY, word TEXT); INSERT INTO words VALUES(1,'original')",|_|Ok(())).unwrap();
        let mut rng=Rng(0x1432a1fefaa91772);
        let corpus=["INSERT INTO words VALUES (2,'မြန်မာ')","UPDATE words SET word='changed' WHERE id=1","DELETE FROM words WHERE id=1","SELECT * FROM words WHERE word LIKE 'or%'"];
        let mut accepted=0;let mut rejected=0;
        for i in 0..2000{
            let data=mutate(&mut rng,corpus[i%corpus.len()].as_bytes().to_vec(),true);
            let inner=String::from_utf8_lossy(&data);
            let text=format!("BEGIN; {inner}; ROLLBACK;");
            if execute_script(&mut db,&text,|_|Ok(())).is_ok(){accepted+=1;}else{rejected+=1;}
            let row=db.get("words",1).unwrap().unwrap();
            assert_eq!(row.values,vec![Value::Text("original".into())]);
            assert!(db.get("words",2).unwrap().is_none());
            assert_eq!(db.check().unwrap(),(1,1));
        }
        assert!(accepted>0&&rejected>0);
        println!("SQL execution mutation seed=1432a1fefaa91772 cases=2000 accepted_rollback={accepted} rejected={rejected}; zero published changes");
    }
}
