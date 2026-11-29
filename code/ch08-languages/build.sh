#!/bin/sh
# Build chapter 8's programs into the shared code/target folder.
# The C version links Ubuntu's liburing 2.5 (apt install liburing-dev).
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
P="qcp-sync qcp-uring qcp-rustix qcp-tokio qcp-monoio qcp-compio
   dropread-tokio dropread-monoio dropread-compio"
for p in $P; do (cd $p && cargo build -q --release); done
gcc -O2 -Wall -o ../target/release/qcp-c c/qcp-c.c -luring
