#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
mkdir -p sdk/browser/dist/vendor
CARGO_TARGET_DIR=target/browser-reactor cargo rustc --release --locked --no-default-features --features browser-session --lib --target wasm32-wasip1 --crate-type cdylib
cp target/browser-reactor/wasm32-wasip1/release/atomdb.wasm sdk/browser/dist/atomdb-reactor.wasm
CARGO_TARGET_DIR=target/browser-cli cargo build --release --locked --no-default-features --features browser-opfs --bin atomdb --target wasm32-wasip1
mkdir -p sdk/browser/dist/vendor
cp target/browser-cli/wasm32-wasip1/release/atomdb.wasm sdk/browser/dist/
cp sdk/browser/{worker.mjs,client.mjs,offline-sw.js,index.html,storage-lock.mjs,session-worker.mjs,session.mjs,packed.mjs} sdk/browser/dist/
(cd sdk/browser && npm ci --ignore-scripts)
cp sdk/browser/node_modules/@bjorn3/browser_wasi_shim/dist/*.js sdk/browser/dist/vendor/
cp sdk/browser/node_modules/@bjorn3/browser_wasi_shim/LICENSE-* sdk/browser/dist/vendor/
cp LICENSE NOTICE sdk/browser/dist/

node --input-type=module - <<'JS'
import fs from 'node:fs';
for(const [file,need] of [['atomdb.wasm','_start'],['atomdb-reactor.wasm','atomdb_browser_bulk']]){const m=await WebAssembly.compile(fs.readFileSync('sdk/browser/dist/'+file));const names=new Set(WebAssembly.Module.exports(m).map(e=>e.name));if(!names.has(need)||file==='atomdb-reactor.wasm'&&(!names.has('atomdb_browser_read_packed')||!names.has('atomdb_browser_release_packed')))throw Error('incorrect module '+file);}
JS

python3 sdk/browser/licenses.py
