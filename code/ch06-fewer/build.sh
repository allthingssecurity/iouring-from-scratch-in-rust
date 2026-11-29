#!/bin/sh
# Build chapter 6's programs into the shared code/target folder.
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
for p in opcost sqidle; do (cd $p && cargo build -q --release); done
ls -l ../target/release/opcost ../target/release/sqidle
