#!/bin/sh
set -eu
rustc="$1"; shift
instrument=0
prev=
for arg in "$@"; do
    if [ "$prev" = "--crate-name" ] && [ "$arg" = atomdb ]; then instrument=1; fi
    prev="$arg"
done
if [ "$instrument" = 1 ]; then
    exec "$rustc" "$@" -C passes=sancov-module -C llvm-args=-sanitizer-coverage-level=3 -C llvm-args=-sanitizer-coverage-trace-pc-guard -C "link-arg=$ATOMDB_GUARDS_OBJECT"
else
    exec "$rustc" "$@"
fi
