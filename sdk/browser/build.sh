#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build --release --locked --no-default-features --features browser-opfs --bin atomdb --target wasm32-wasip1
mkdir -p sdk/browser/dist/vendor
cp target/wasm32-wasip1/release/atomdb.wasm sdk/browser/dist/
cp sdk/browser/{worker.mjs,client.mjs,offline-sw.js,index.html} sdk/browser/dist/
(cd sdk/browser && npm ci --ignore-scripts)
cp sdk/browser/node_modules/@bjorn3/browser_wasi_shim/dist/*.js sdk/browser/dist/vendor/
cp sdk/browser/node_modules/@bjorn3/browser_wasi_shim/LICENSE-* sdk/browser/dist/vendor/
cp LICENSE NOTICE sdk/browser/dist/
