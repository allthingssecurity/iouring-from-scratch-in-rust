#!/bin/sh
# Build chapter 7's programs into the shared code/target folder.
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
for p in chains deadlines cancels kvring-aof; do
  (cd $p && cargo build -q --release)
done
cd ../target/release && ls -l chains deadlines cancels kvring-aof
