use atomdb::{
    Error, Result,
    relational::{Column, RelDb, Row, Schema, Type, Value},
};
use std::time::Instant;
fn schema() -> Schema {
    Schema {
        columns: vec![
            Column {
                name: "label".into(),
                data_type: Type::Text,
                nullable: false,
            },
            Column {
                name: "amount".into(),
                data_type: Type::Unsigned,
                nullable: false,
            },
        ],
    }
}
fn output(id: u64, factor: u64) -> Row {
    Row {
        id,
        values: vec![Value::Text("မြန်မာ".into()), Value::Unsigned(id * factor)],
    }
}
fn main() -> Result<()> {
    let a: Vec<_> = std::env::args().collect();
    if a.len() != 3 {
        return Err(Error::Invalid(
            "relational_bench NEW_FILE RECORDS_PER_TABLE",
        ));
    }
    let n = a[2].parse::<u64>().map_err(|_| Error::Invalid("n"))?;
    if n == 0 || n > u64::MAX / 3 {
        return Err(Error::Invalid("n range"));
    }
    let mut db = RelDb::create(&a[1], 4096)?;
    let t = Instant::now();
    let mut tx = db.transaction()?;
    tx.create_table("alpha", schema())?;
    tx.create_table("beta", schema())?;
    tx.bulk_insert_sorted("alpha", (0..n).map(|i| Ok(output(i, 2))))?;
    tx.bulk_insert_sorted("beta", (0..n).map(|i| Ok(output(i, 3))))?;
    tx.commit()?;
    let sec = t.elapsed().as_secs_f64();
    let bytes = db.stats()?.file_bytes;
    drop(db);
    let mut db = RelDb::open(&a[1])?;
    let t = Instant::now();
    let counts = db.check()?;
    let mut seen = 0u64;
    for (table, factor) in [("alpha", 2), ("beta", 3)] {
        let mut key = 0;
        db.scan(table, 0, u64::MAX, |r| {
            if r != output(key, factor) {
                return Err(Error::Corrupt("row mismatch"));
            }
            key += 1;
            Ok(true)
        })?;
        if key != n {
            return Err(Error::Corrupt("count mismatch"));
        }
        seen += key;
    }
    let scan = t.elapsed().as_secs_f64();
    let mut times = Vec::new();
    let mut x = 12345u64;
    for i in 0..10000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let k = x % n;
        let (table, factor) = if i % 2 == 0 {
            ("alpha", 2)
        } else {
            ("beta", 3)
        };
        let t = Instant::now();
        let r = db.get(table, k)?.ok_or(Error::Corrupt("missing"))?;
        times.push(t.elapsed().as_nanos());
        if r != output(k, factor) {
            return Err(Error::Corrupt("lookup mismatch"));
        }
    }
    times.sort_unstable();
    let p95 = times[9499] as f64 / 1000.;
    println!(
        "{{\"tables\":{},\"rows\":{},\"atomic_load_seconds\":{sec:.6},\"full_exact_verify_seconds\":{scan:.6},\"lookup_p95_us\":{p95:.3},\"file_bytes\":{bytes},\"verified_values\":{seen}}}",
        counts.0, counts.1
    );
    Ok(())
}
