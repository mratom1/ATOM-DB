//! Relational v2 container built on the independent immutable v1 page architecture.
//! Catalog and each table have separate B+ roots, all published by one COW superblock.
use crate::{Db, Error, MAX_VALUE, Meta, REL_VERSION, Result, Tx};
use std::{collections::BTreeSet, path::Path};
const MAX_COLUMNS: usize = 256;
const MAX_NAME: usize = 128;
const MAX_TABLES: u64 = 65536;
const CAT_MAGIC: &[u8; 8] = b"ATCAT002";
const ROW_MAGIC: &[u8; 8] = b"ATROW002";
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Integer,
    Unsigned,
    Real,
    Boolean,
    Text,
    Blob,
}
impl Type {
    fn tag(self) -> u8 {
        match self {
            Self::Integer => 1,
            Self::Unsigned => 2,
            Self::Real => 3,
            Self::Boolean => 4,
            Self::Text => 5,
            Self::Blob => 6,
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
}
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableInfo {
    pub id: u64,
    pub name: String,
    pub schema: Schema,
    pub rows: u64,
    root: u64,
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
fn cat_encode(t: &TableInfo) -> Result<Vec<u8>> {
    t.schema.validate()?;
    let mut b = Vec::new();
    b.extend_from_slice(CAT_MAGIC);
    b.extend_from_slice(&t.root.to_le_bytes());
    b.extend_from_slice(&t.rows.to_le_bytes());
    put_name(&mut b, &t.name)?;
    b.extend_from_slice(&(t.schema.columns.len() as u16).to_le_bytes());
    for c in &t.schema.columns {
        put_name(&mut b, &c.name)?;
        b.push(c.data_type.tag());
        b.push(u8::from(c.nullable));
    }
    Ok(b)
}
fn cat_decode(id: u64, mut b: &[u8], catalog_root: u64, pages: u64) -> Result<TableInfo> {
    if id == 0 || take(&mut b, 8)? != CAT_MAGIC {
        return Err(Error::Corrupt("catalog type"));
    }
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
    if !b.is_empty() {
        return Err(Error::Corrupt("catalog trailing bytes"));
    }
    let schema = Schema { columns };
    schema
        .validate()
        .map_err(|_| Error::Corrupt("schema invalid"))?;
    Ok(TableInfo {
        id,
        name,
        schema,
        rows,
        root,
    })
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
fn decode_row(schema: &Schema, id: u64, mut b: &[u8]) -> Result<Row> {
    if take(&mut b, 8)? != ROW_MAGIC {
        return Err(Error::Corrupt("row format"));
    }
    let mut values = Vec::with_capacity(schema.columns.len());
    for c in &schema.columns {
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
                Type::Text | Type::Blob => {
                    let n = get_u32(&mut b)? as usize;
                    if n > MAX_VALUE {
                        return Err(Error::Corrupt("row byte limit"));
                    }
                    let data = take(&mut b, n)?;
                    if c.data_type == Type::Text {
                        Value::Text(
                            std::str::from_utf8(data)
                                .map_err(|_| Error::Corrupt("row UTF8"))?
                                .to_owned(),
                        )
                    } else {
                        Value::Blob(data.to_vec())
                    }
                }
            },
            _ => return Err(Error::Corrupt("NULL marker or constraint")),
        };
        values.push(v)
    }
    if !b.is_empty() {
        return Err(Error::Corrupt("row trailing bytes"));
    }
    Ok(Row { id, values })
}
fn lookup(db: &mut Db, m: Meta, name: &str) -> Result<TableInfo> {
    let name = ident(name)?;
    let mut result = None;
    if m.root != 0 {
        db.walk(m.root, m.pages, 0, 0, u64::MAX, &mut |k, v| {
            let t = cat_decode(k, v, m.root, m.pages)?;
            if t.name == name {
                result = Some(t);
                return Ok(false);
            }
            Ok(true)
        })?;
    }
    result.ok_or(Error::NotFound)
}
fn table_meta(m: Meta, t: &TableInfo) -> Meta {
    Meta {
        root: t.root,
        count: t.rows,
        ..m
    }
}
pub struct RelDb {
    pub(crate) db: Db,
}
impl RelDb {
    pub fn create(path: impl AsRef<Path>, ps: u32) -> Result<Self> {
        Ok(Self {
            db: Db::create_mode(path, ps, REL_VERSION)?,
        })
    }
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let db = Db::open_mode(path, REL_VERSION)?;
        if db.m.count > MAX_TABLES {
            return Err(Error::Corrupt("catalog size"));
        }
        Ok(Self { db })
    }
    pub fn create_encrypted(path:impl AsRef<Path>,ps:u32,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        Ok(Self{db:Db::create_encrypted_mode(path,ps,REL_VERSION,password,key)?})
    }
    pub fn open_encrypted(path:impl AsRef<Path>,password:&[u8],key:Option<&[u8;32]>)->Result<Self>{
        let db=Db::open_encrypted_mode(path,REL_VERSION,password,key)?;
        if db.m.count>MAX_TABLES{return Err(Error::Corrupt("catalog size"));}
        Ok(Self{db})
    }
    pub fn stats(&self) -> Result<crate::Stats> {
        self.db.stats()
    }
    pub fn configure_buffers(&mut self, read: usize, dirty: usize) -> Result<()> {
        self.db.configure_buffers(read, dirty)
    }
    pub fn table(&mut self, name: &str) -> Result<TableInfo> {
        self.db.usable()?;
        {
            let m = self.db.m;
            lookup(&mut self.db, m, name)
        }
    }
    pub fn list_tables(&mut self, mut f: impl FnMut(&TableInfo) -> Result<bool>) -> Result<()> {
        self.db.usable()?;
        let m = self.db.m;
        if m.root != 0 {
            self.db.walk(m.root, m.pages, 0, 0, u64::MAX, &mut |k, v| {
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
            .map(|v| decode_row(&t.schema, id, &v))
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
                f(decode_row(&t.schema, k, v)?)
            })?;
        }
        Ok(())
    }
    pub fn transaction(&mut self) -> Result<RelTx<'_>> {
        Ok(RelTx {
            tx: self.db.transaction()?,
            failed: false,
        })
    }
    pub fn check(&mut self) -> Result<(u64, u64)> {
        self.db.usable()?;
        let m = self.db.m;
        if m.count > MAX_TABLES {
            return Err(Error::Corrupt("catalog size"));
        }
        let mut tables = Vec::new();
        let n = self.db.verify_each(|id, b| {
            tables.push(cat_decode(id, b, m.root, m.pages)?);
            Ok(())
        })?;
        let mut names = BTreeSet::new();
        let mut roots = BTreeSet::new();
        let mut total = 0u64;
        for t in tables {
            if !names.insert(t.name) || t.root != 0 && !roots.insert(t.root) {
                return Err(Error::Corrupt("duplicate catalog name/root"));
            }
            let rows = if t.root == 0 {
                0
            } else {
                self.db
                    .verify_tree(t.root, 0, None, None, &mut |k, v| {
                        decode_row(&t.schema, k, v)?;
                        Ok(())
                    })?
                    .0
            };
            if rows != t.rows {
                return Err(Error::Corrupt("table count mismatch"));
            }
            total = total
                .checked_add(rows)
                .ok_or(Error::Corrupt("total row overflow"))?;
        }
        Ok((n, total))
    }
}
pub struct RelTx<'a> {
    tx: Tx<'a>,
    failed: bool,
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
    fn fail<T>(&mut self, r: Result<T>) -> Result<T> {
        if r.is_err() {
            self.failed = true;
        }
        r
    }
    fn find(&mut self, name: &str) -> Result<TableInfo> {
        self.ensure()?;
        self.tx.flush_staged()?;
        let m = self.tx.m;
        lookup(self.tx.db, m, name)
    }
    pub fn create_table(&mut self, name: &str, mut schema: Schema) -> Result<u64> {
        self.ensure()?;
        let result = (|| {
            let name = ident(name)?;
            schema.validate()?;
            for c in &mut schema.columns {
                c.name = ident(&c.name)?
            }
            self.tx.flush_staged()?;
            let m = self.tx.m;
            if m.count >= MAX_TABLES {
                return Err(Error::Invalid("active table limit 65536"));
            }
            let mut max = 0u64;
            if m.root != 0 {
                self.tx
                    .db
                    .walk(m.root, m.pages, 0, 0, u64::MAX, &mut |id, b| {
                        let t = cat_decode(id, b, m.root, m.pages)?;
                        if t.name == name {
                            return Err(Error::Exists);
                        }
                        max = max.max(id);
                        Ok(true)
                    })?;
            }
            let id = max
                .checked_add(1)
                .ok_or(Error::Invalid("table ID exhausted"))?;
            let t = TableInfo {
                id,
                name,
                schema,
                rows: 0,
                root: 0,
            };
            self.tx.insert(id, &cat_encode(&t)?)?;
            self.tx.flush_staged()?;
            Ok(id)
        })();
        self.fail(result)
    }
    fn with_table<T>(
        &mut self,
        name: &str,
        op: impl FnOnce(&mut Tx<'_>, &Schema) -> Result<T>,
    ) -> Result<T> {
        self.ensure()?;
        let result = (|| {
            let mut t = self.find(name)?;
            let cat = self.tx.m;
            self.tx.m = table_meta(cat, &t);
            let out = op(&mut self.tx, &t.schema)?;
            self.tx.flush_staged()?;
            t.root = self.tx.m.root;
            t.rows = self.tx.m.count;
            let pages = self.tx.m.pages;
            self.tx.m = Meta { pages, ..cat };
            self.tx.put(t.id, &cat_encode(&t)?)?;
            self.tx.flush_staged()?;
            Ok(out)
        })();
        self.fail(result)
    }
    pub fn insert(&mut self, name: &str, row: Row) -> Result<()> {
        self.with_table(name, |tx, schema| {
            tx.insert(row.id, &encode_row(schema, &row.values)?)
        })
    }
    pub fn insert_many(
        &mut self,
        name: &str,
        rows: impl IntoIterator<Item = Result<Row>>,
    ) -> Result<u64> {
        self.with_table(name, |tx, schema| {
            let mut n = 0u64;
            for row in rows {
                let r = row?;
                tx.insert(r.id, &encode_row(schema, &r.values)?)?;
                n = n.checked_add(1).ok_or(Error::Invalid("count overflow"))?;
            }
            Ok(n)
        })
    }
    pub fn bulk_insert_sorted(
        &mut self,
        name: &str,
        rows: impl IntoIterator<Item = Result<Row>>,
    ) -> Result<u64> {
        self.with_table(name, |tx, schema| {
            tx.bulk_load_sorted(rows.into_iter().map(|r| {
                let r = r?;
                Ok((r.id, encode_row(schema, &r.values)?))
            }))
        })
    }
    pub fn update(&mut self, name: &str, row: Row) -> Result<()> {
        self.with_table(name, |tx, schema| {
            tx.update(row.id, &encode_row(schema, &row.values)?)
        })
    }
    pub fn delete(&mut self, name: &str, id: u64) -> Result<bool> {
        self.with_table(name, |tx, _| tx.delete(id))
    }
    pub fn get(&mut self, name: &str, id: u64) -> Result<Option<Row>> {
        let t = self.find(name)?;
        let m = table_meta(self.tx.m, &t);
        self.tx
            .db
            .get_at(m, id)?
            .map(|b| decode_row(&t.schema, id, &b))
            .transpose()
    }
    pub fn table(&mut self, name: &str) -> Result<TableInfo> {
        self.find(name)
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
                f(decode_row(&t.schema, k, v)?)
            })?;
        }
        Ok(())
    }
    pub fn rollback(self) {
        self.tx.rollback()
    }
    pub fn commit(self) -> Result<()> {
        self.ensure()?;
        self.tx.commit()
    }
}
#[cfg(test)]
mod tests {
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
}

/// Build a packed logical relational copy without retaining table row collections.
/// IDs, catalog schema and opaque validated row bytes are preserved exactly.
pub(crate) fn build_packed(source: &mut RelDb, destination: &mut RelDb) -> Result<(u64,u64)> {
    let source_meta = source.db.m;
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
        let count = tx.bulk_load_sorted(source.db.cursor_at(table_meta(source_meta, &table))?)?;
        if count != table.rows { return Err(Error::Corrupt("relational compaction row count mismatch")); }
        total = total.checked_add(count).ok_or(Error::Corrupt("relational compaction count overflow"))?;
        roots.push((id, tx.m.root, count));
    }
    // Catalog catalog IDs and schemas come from the same source; only physical roots change.
    tx.m = Meta { pages: tx.m.pages, ..catalog };
    let mut mappings = roots.into_iter();
    let rows = source.db.cursor()?.map(|row| {
        let (id, bytes) = row?;
        let (expected_id, root, count) = mappings.next().ok_or(Error::Corrupt("missing compacted table root"))?;
        if id != expected_id { return Err(Error::Corrupt("compacted catalog order mismatch")); }
        let mut table = cat_decode(id, &bytes, source_meta.root, source_meta.pages)?;
        if table.rows != count { return Err(Error::Corrupt("compacted catalog count mismatch")); }
        table.root = root;
        Ok((id, cat_encode(&table)?))
    });
    let tables = tx.bulk_load_sorted(rows)?;
    if tables != source_meta.count || mappings.next().is_some() {
        return Err(Error::Corrupt("compacted catalog length mismatch"));
    }
    tx.commit()?;
    Ok((tables,total))
}

/// Compare exactly the visible logical catalog and every raw encoded row.
/// The physical roots necessarily differ in a compacted copy.
pub(crate) fn compare_packed(source: &mut RelDb, destination: &mut RelDb) -> Result<()> {
    let source_meta = source.db.m;
    let dest_meta = destination.db.m;
    if source_meta.count != dest_meta.count { return Err(Error::Corrupt("compacted table count mismatch")); }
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
        if a.id != b.id || a.name != b.name || a.schema != b.schema || a.rows != b.rows {
            return Err(Error::Corrupt("compacted table schema or identity mismatch"));
        }
        crate::compact::compare_cursors(
            source.db.cursor_at(table_meta(source_meta, &a))?,
            destination.db.cursor_at(table_meta(dest_meta, &b))?,
        )?;
    }
    Ok(())
}
