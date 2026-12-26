#!/bin/sh
set -eu
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="$PWD/target"
mkdir -p "$CARGO_TARGET_DIR" artifacts
cc -O2 -fPIC -c guards.c -o "$CARGO_TARGET_DIR/guards.o"
export ATOMDB_GUARDS_OBJECT="$CARGO_TARGET_DIR/guards.o"
export RUSTC_WRAPPER="$PWD/rustc-wrapper.sh"
# Limits apply to the campaign process; caller controls build time separately.
cargo build --release --locked --offline
ulimit -c 0
ulimit -v 2097152
timeout "${ATOMDB_FUZZ_TIMEOUT:-300}" "$CARGO_TARGET_DIR/release/atomdb-coverage-fuzz" "$@"
