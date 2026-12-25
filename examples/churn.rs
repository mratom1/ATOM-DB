//! Reproduce offline compaction with 100k records, recurrent updates and deletes.
use atomdb::{Db, Error, Result};
use std::time::Instant;
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 3 {
        return Err(Error::Invalid("churn SOURCE_NEW.atomdb COMPACT_NEW.atomdb"));
    }
    let mut db = Db::create(&args[1], 4096)?;
    let n = 100000u64;
    let t = Instant::now();
    for round in 0..5u8 {
        for start in (0..n).step_by(1000) {
            let mut tx = db.transaction()?;
            for key in start..(start + 1000).min(n) {
                if round == 4 && key % 2 == 0 {
                    tx.delete(key)?;
                } else {
                    let mut v = [round; 64];
                    v[..8].copy_from_slice(&key.to_le_bytes());
                    tx.put(key, &v)?;
                }
            }
            tx.commit()?;
        }
    }
    let seconds = t.elapsed().as_secs_f64();
    let start = Instant::now();
    let report = atomdb::compact::copy_to_new(&mut db, &args[2])?;
    let compact_sec = start.elapsed().as_secs_f64();
    let mut output = Db::open(&args[2])?;
    let mut key = 1u64;
    let checked = output.verify_each(|k, v| {
        if k != key || v.len() != 64 || v[..8] != k.to_le_bytes() || v[8..].iter().any(|&x| x != 4)
        {
            return Err(Error::Corrupt("churn result mismatch"));
        }
        key += 2;
        Ok(())
    })?;
    assert_eq!(checked, n / 2);
    println!(
        "{{\"records_inserted\":{n},\"records_live\":{checked},\"churn_seconds\":{seconds:.6},\"compaction_seconds\":{compact_sec:.6},\"original_bytes\":{},\"compacted_bytes\":{},\"verified_records\":{checked}}}",
        report.source_bytes, report.destination_bytes
    );
    Ok(())
}
