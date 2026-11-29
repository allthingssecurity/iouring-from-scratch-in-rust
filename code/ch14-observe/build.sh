#!/bin/sh
# Build chapter 14's programs (and chapter 9's ucp, which we trace).
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
for p in quietread uringtl; do (cd $p && cargo build -q --release); done
(cd ../ch09-copy && ./build.sh >/dev/null)
ls -l ../target/release/quietread ../target/release/uringtl
