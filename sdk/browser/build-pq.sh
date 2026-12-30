#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
: "${WASI_SDK_PATH:?Install verified WASI SDK and set WASI_SDK_PATH}"
export PATH="$WASI_SDK_PATH/bin:$PATH"
# A C-library-bearing WASI cdylib must be a real reactor; its _initialize
# runs C constructors once. Command export wrappers call destructors per call.
crt="$(rustc --print sysroot)/lib/rustlib/wasm32-wasip1/lib/self-contained/crt1-reactor.o"
test -f "$crt"
target_dir="${ATOMDB_PQ_TARGET_DIR:-target/browser-pq-reactor}"
features=browser-session,pq-identity
if [ "${ATOMDB_ADAPTIVE_PQ:-0}" = 1 ]; then features="$features,experimental-relational-lz4"; fi
CARGO_TARGET_DIR="$target_dir" cargo rustc --release --locked --no-default-features --features "$features" --lib --target wasm32-wasip1 --crate-type cdylib -- -C link-arg="$crt" -C link-arg=--export=_initialize
mkdir -p sdk/browser/dist
cp "$target_dir/wasm32-wasip1/release/atomdb.wasm" sdk/browser/dist/atomdb-pq-reactor.wasm
node --input-type=module - <<'JS'
import fs from 'node:fs';const m=await WebAssembly.compile(fs.readFileSync('sdk/browser/dist/atomdb-pq-reactor.wasm'));for(const name of ['_initialize','atomdb_pq_owner_keypair','atomdb_pq_only_open_anchored','atomdb_browser_bulk','atomdb_browser_read_packed','atomdb_browser_release_packed'])if(!WebAssembly.Module.exports(m).some(x=>x.name===name))throw Error('missing PQ reactor export: '+name);
JS

python3 sdk/browser/licenses.py --pq
