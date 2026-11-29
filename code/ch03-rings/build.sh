#!/bin/sh
# Build chapter 3's programs into the shared code/target folder.
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
for p in rawring spinbug ringcost; do (cd $p && cargo build -q --release); done
gcc -O2 -Wall -o ../target/release/ringlayout layout/layout.c
ls ../target/release/rawring ../target/release/spinbug \
   ../target/release/ringcost ../target/release/ringlayout
