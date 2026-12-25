use atomdb::{Db, Error};
use std::{
    env,
    io::{self, Write},
    path::Path,
    time::Instant,
};
fn invalid(s: &'static str) -> Error {
    Error::Invalid(s)
}
fn num(s: Option<&String>) -> atomdb::Result<u64> {
    s.ok_or(invalid("missing number"))?
        .parse()
        .map_err(|_| invalid("expected unsigned integer"))
}
fn arg<'a>(a: &'a [String], i: usize) -> atomdb::Result<&'a str> {
    a.get(i)
        .map(String::as_str)
        .ok_or(invalid("missing argument"))
}
fn output(k: u64, b: &[u8]) -> atomdb::Result<()> {
    let stdout = io::stdout();
    let mut w = stdout.lock();
    write!(w, "{k}\t")?;
    for x in b {
        write!(w, "{x:02x}")?;
    }
    writeln!(w)?;
    Ok(())
}
fn bench(path: &str, n: u64, batch: u64, queries: u64) -> atomdb::Result<()> {
    if n == 0 || batch == 0 || queries == 0 || queries > 1_000_000 {
        return Err(invalid("positive records/batch, queries <= 1000000"));
    }
    let mut db = Db::create(path, 4096)?;
    let started = Instant::now();
    if batch == u64::MAX {
        let mut tx = db.transaction()?;
        tx.bulk_load_sorted((0..n).map(|k| {
            let mut val = [0u8; 64];
            val[..8].copy_from_slice(&k.to_le_bytes());
            Ok((k, val))
        }))?;
        tx.commit()?;
    } else {
        let mut key = 0;
        while key < n {
            let mut tx = db.transaction()?;
            let end = key.saturating_add(batch).min(n);
            while key < end {
                let mut val = [0u8; 64];
                val[..8].copy_from_slice(&key.to_le_bytes());
                tx.put(key, &val)?;
                key += 1;
            }
            tx.commit()?;
        }
    }
    let elapsed = started.elapsed().as_secs_f64();
    let stats = db.stats()?;
    drop(db);
    let opened = Instant::now();
    let mut db = Db::open(path)?;
    let reopen_us = opened.elapsed().as_micros();
    let mut state = 0x9e3779b97f4a7c15u64;
    let mut samples = Vec::with_capacity(queries as usize);
    for _ in 0..queries {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let k = state % n;
        let t = Instant::now();
        let v = db
            .get(k)?
            .ok_or(Error::Corrupt("benchmark missing record"))?;
        samples.push(t.elapsed().as_nanos());
        if v.len() != 64 || v[..8] != k.to_le_bytes() || v[8..].iter().any(|b| *b != 0) {
            return Err(Error::Corrupt("benchmark incorrect record"));
        }
    }
    samples.sort_unstable();
    let pct = |p: usize| samples[((samples.len() * p).div_ceil(100)).saturating_sub(1)];
    let cached = db.stats()?;
    let t = Instant::now();
    let mut key = 0u64;
    let verified = db.verify_each(|k, v| {
        if k != key || v.len() != 64 || v[..8] != k.to_le_bytes() || v[8..].iter().any(|x| *x != 0)
        {
            return Err(Error::Corrupt("full benchmark value mismatch"));
        }
        key += 1;
        Ok(())
    })?;
    if key != n || verified != n {
        return Err(Error::Corrupt("full benchmark count mismatch"));
    }
    let scan_sec = t.elapsed().as_secs_f64();
    println!(
        "records={n}\nrecord_bytes=64\npage_size=4096\nbatch={batch}\nqueries={queries}\ninsert_seconds={elapsed:.6}\ninserts_per_second={:.2}\nlookup_p50_us={:.3}\nlookup_p95_us={:.3}\nlookup_p99_us={:.3}\nlookup_max_us={:.3}\nreopen_us={reopen_us}\nverified_records={verified}\nverify_scan_seconds={scan_sec:.6}\ncommitted_bytes={}\nfile_bytes={}\ncommits={}\ncache_hits={}\ncache_misses={}\ncached_pages={}\n",
        n as f64 / elapsed,
        pct(50) as f64 / 1000.,
        pct(95) as f64 / 1000.,
        pct(99) as f64 / 1000.,
        *samples.last().unwrap() as f64 / 1000.,
        stats.committed_bytes,
        stats.file_bytes,
        stats.generation,
        cached.cache_hits,
        cached.cache_misses,
        cached.cached_pages
    );
    Ok(())
}
fn run(a: &[String]) -> atomdb::Result<()> {
    let cmd = arg(a, 1)?;
    if cmd == "help" || cmd == "--help" {
        println!(
            "ATOM DB 0.4.0 (experimental)\ncreate FILE [PAGE_SIZE]\nrel-create FILE [PAGE_SIZE]\nrel-check FILE\nsql FILE SQL_SCRIPT\nsql-file FILE SCRIPT_PATH\nput FILE KEY UTF8_VALUE\nget FILE KEY\ndelete FILE KEY\nscan FILE START END [LIMIT]\ncheck FILE\nexport FILE NEW_STREAM\nimport NEW_FILE STREAM\ncompact FILE NEW_FILE\nbackup FILE NEW_ARCHIVE PASSWORD_FILE [KEY_FILE]\nrel-backup FILE NEW_ARCHIVE PASSWORD_FILE [KEY_FILE]\nrestore NEW_FILE ARCHIVE PASSWORD_FILE [KEY_FILE]\nverify-backup ARCHIVE PASSWORD_FILE [KEY_FILE]\nstats FILE\nbench NEW_FILE RECORDS BATCH QUERIES (BATCH=18446744073709551615 for sorted bulk)\nValues in get/scan are printed as hex."
        );
        return Ok(());
    }
    let file = arg(a, 2)?;
    if cmd != "verify-backup" && Path::new(file).extension().and_then(|s| s.to_str()) != Some("atomdb") {
        return Err(invalid("expected .atomdb extension"));
    }
    match cmd {
        "backup" | "rel-backup" | "restore" | "verify-backup" => {
            use std::io::Read;
            use zeroize::Zeroizing;
            let verify = cmd == "verify-backup";
            let offset = if verify { 0 } else { 1 };
            if a.len() != 4+offset && a.len() != 5+offset {
                return Err(invalid("expected database, archive, password file and optional key file"));
            }
            let archive = if verify { file } else { arg(a,3)? };
            let mut password = Zeroizing::new(Vec::with_capacity(1025));
            std::fs::File::open(arg(a, 3+offset)?)?.take(1025).read_to_end(&mut password)?;
            if password.is_empty() || password.len() > 1024 {
                return Err(invalid("password file must contain 1..1024 exact bytes"));
            }
            let mut key = Zeroizing::new([0;32]);
            let key_file = if let Some(name) = a.get(4+offset) {
                let mut f = std::fs::File::open(name)?;
                f.read_exact(&mut *key)?;
                let mut extra = Zeroizing::new([0u8;1]);
                if f.read(&mut *extra)? != 0 { return Err(invalid("key file must contain exactly 32 bytes")); }
                Some(&*key)
            } else { None };
            if verify {
                let (mode, bytes) = atomdb::backup::verify(archive, &password, key_file)?;
                println!("verified_backup_format={mode} database_bytes={bytes}");
                return Ok(());
            }
            let result = match cmd {
                "backup" => atomdb::backup::raw(&mut Db::open(file)?, archive, &password, key_file)?,
                "rel-backup" => atomdb::backup::relational(&mut atomdb::relational::RelDb::open(file)?, archive, &password, key_file)?,
                _ => atomdb::backup::restore(archive, file, &password, key_file)?,
            };
            println!("{result:#?}");
        }
        "rel-create" => {
            let ps = a
                .get(3)
                .map(|s| s.parse::<u32>())
                .transpose()
                .map_err(|_| invalid("page size"))?
                .unwrap_or(4096);
            atomdb::relational::RelDb::create(file, ps)?;
            println!("created relational database {file}");
        }
        "rel-check" => {
            let mut db = atomdb::relational::RelDb::open(file)?;
            let (t, r) = db.check()?;
            println!("verified_tables={t} verified_rows={r}");
        }
        "sql" | "sql-file" => {
            use std::io::Read;
            let mut db = atomdb::relational::RelDb::open(file)?;
            let script = if cmd == "sql" {
                arg(a, 3)?.to_owned()
            } else {
                let mut text = String::new();
                std::fs::File::open(arg(a, 3)?)?
                    .take(1024 * 1024 + 1)
                    .read_to_string(&mut text)?;
                text
            };
            let stdout = io::stdout();
            let mut out = stdout.lock();
            atomdb::sql::execute_script(&mut db, &script, |ev| {
                use atomdb::relational::Value;
                use atomdb::sql::Event;
                match ev {
                    Event::Columns(c) => writeln!(out, "{}", c.join("\t"))?,
                    Event::Affected(n) => writeln!(out, "affected={n}")?,
                    Event::Transaction(s) => writeln!(out, "transaction={s}")?,
                    Event::Row(v) => {
                        for (i, v) in v.into_iter().enumerate() {
                            if i > 0 {
                                write!(out, "\t")?;
                            }
                            match v {
                                Value::Null => write!(out, "NULL")?,
                                Value::Integer(x) => write!(out, "{x}")?,
                                Value::Unsigned(x) => write!(out, "{x}")?,
                                Value::Real(x) => write!(out, "{x}")?,
                                Value::Boolean(x) => write!(out, "{x}")?,
                                Value::Text(s) => write!(
                                    out,
                                    "{}",
                                    s.replace('\\', "\\\\")
                                        .replace('\t', "\\t")
                                        .replace('\n', "\\n")
                                        .replace('\r', "\\r")
                                )?,
                                Value::Blob(b) => {
                                    write!(out, "0x")?;
                                    for x in b {
                                        write!(out, "{x:02x}")?;
                                    }
                                }
                            }
                        }
                        writeln!(out)?;
                    }
                }
                Ok(())
            })?;
        }
        "create" => {
            let ps = a
                .get(3)
                .map(|s| s.parse::<u32>())
                .transpose()
                .map_err(|_| invalid("page size"))?
                .unwrap_or(4096);
            Db::create(file, ps)?;
            println!("created {file}");
        }
        "import" => {
            let src = std::fs::File::open(arg(a, 3)?)?;
            let mut db = Db::create(file, 4096)?;
            let n = atomdb::record_stream::import(&mut db, io::BufReader::new(src))?;
            println!("imported_records={n}");
        }
        "bench" => bench(file, num(a.get(3))?, num(a.get(4))?, num(a.get(5))?)?,
        _ => {
            let mut db = Db::open(file)?;
            if db.stats()?.header_degraded {
                eprintln!(
                    "WARNING: only one valid superblock; prior snapshot may have been recovered; inspect/backup before writing."
                );
            }
            match cmd {
                "put" => {
                    db.put(num(a.get(3))?, arg(a, 4)?.as_bytes())?;
                    println!("committed")
                }
                "get" => {
                    let key = num(a.get(3))?;
                    output(key, &db.get(key)?.ok_or(Error::NotFound)?)?
                }
                "delete" => println!("deleted={}", db.delete(num(a.get(3))?)?),
                "scan" => {
                    let mut n = 0u64;
                    let limit = if a.get(5).is_some() {
                        num(a.get(5))?
                    } else {
                        100
                    };
                    if limit > 0 {
                        db.scan(num(a.get(3))?, num(a.get(4))?, |k, v| {
                            output(k, v)?;
                            n += 1;
                            Ok(n < limit)
                        })?;
                    }
                }
                "export" => {
                    if db.stats()?.header_degraded {
                        return Err(invalid(
                            "degraded header; use Rust API after explicit recovery decision",
                        ));
                    }
                    let mut dest = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(arg(a, 3)?)?;
                    let n = atomdb::record_stream::export(&mut db, io::BufWriter::new(&mut dest))?;
                    dest.sync_all()?;
                    println!("exported_records={n}");
                }
                "compact" => {
                    let dest = arg(a, 3)?;
                    if Path::new(dest).extension().and_then(|s| s.to_str()) != Some("atomdb") {
                        return Err(invalid("expected .atomdb extension"));
                    }
                    let result = atomdb::compact::copy_to_new(&mut db, dest)?;
                    println!("{result:#?}");
                }
                "check" => println!("verified_records={}", db.check()?),
                "stats" => println!("{:#?}", db.stats()?),
                _ => return Err(invalid("unknown command; use help")),
            }
        }
    }
    Ok(())
}
fn main() {
    let a: Vec<_> = env::args().collect();
    if let Err(e) = run(&a) {
        eprintln!("ATOM DB: {e}");
        std::process::exit(1)
    }
}
