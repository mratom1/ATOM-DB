"""Independent JSON syntax reference corpus; standard Python library + rustc.
Run from repo root: python3 tools/json_reference.py
Compiles only the actual parser module in a temporary isolated harness."""
import json
import pathlib
import random
import subprocess
import tempfile

source = pathlib.Path(__file__).resolve().parents[1] / "src/json_type.rs"
rng = random.Random(590221)
chars = 'abcမြန်မာ🦜🌏\u0301\n\r\t"\\\u0000'

def value(depth=0):
    k = rng.randrange(8 if depth < 5 else 6)
    if k == 0:
        return None
    if k == 1:
        return bool(rng.randrange(2))
    if k == 2:
        return rng.randrange(-10**70, 10**70)
    if k == 3:
        return rng.random() * 1e120
    if k in (4, 5):
        return "".join(rng.choice(chars) for _ in range(rng.randrange(1, 24)))
    if k == 6:
        return [value(depth + 1) for _ in range(rng.randrange(6))]
    return {"".join(rng.choice(chars) for _ in range(rng.randrange(1, 12))):
            value(depth + 1) for _ in range(rng.randrange(6))}

cases, labels = [], []
for i in range(5000):
    raw = json.dumps(value(), ensure_ascii=bool(i % 2), allow_nan=False,
                     separators=(",", ":"))
    json.loads(raw)
    cases.extend((raw, raw + "x"))
    labels.extend(("1", "0"))

with tempfile.TemporaryDirectory(prefix="atomdb-json-reference-") as tmp:
    p = pathlib.Path(tmp)
    harness = p / "harness.rs"
    path_literal = json.dumps(str(source), ensure_ascii=False)
    harness.write_text(
        '#[derive(Debug)] pub enum Error {Invalid(&\'static str)}\n'
        'pub type Result<T>=std::result::Result<T,Error>;\n'
        f'#[path={path_literal}] mod json;\n'
        'use std::io::{self,BufRead,Write};\n'
        'fn main(){let stdin=io::stdin();let mut stdout=io::BufWriter::new(io::stdout());'
        'for line in stdin.lock().lines(){let line=line.unwrap();'
        'let accepted=json::Json::parse(&line).is_ok_and(|j|j.as_str()==line&&j.as_bytes()==line.as_bytes());'
        'writeln!(stdout,"{}",u8::from(accepted)).unwrap();}}',
        encoding="utf-8")
    binary = p / "harness"
    subprocess.run(["rustc", "--edition", "2024", "-O", str(harness), "-o", str(binary)], check=True)
    result = subprocess.run([str(binary)], input="\n".join(cases) + "\n",
                            encoding="utf-8", capture_output=True, check=True).stdout.splitlines()
    assert result == labels, (len(result), sum(a != b for a, b in zip(result, labels)))
print("5000 reference-valid inputs preserved exactly; 5000 malformed trailing-data inputs rejected")
