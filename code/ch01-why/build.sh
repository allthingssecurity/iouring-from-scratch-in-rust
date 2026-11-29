#!/bin/sh
# Build chapter 1's programs into the shared code/target folder.
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
for p in ucat syscost; do (cd $p && cargo build -q --release); done
ls -l ../target/release/ucat ../target/release/syscost
