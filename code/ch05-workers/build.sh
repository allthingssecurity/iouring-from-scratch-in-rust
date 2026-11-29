#!/bin/sh
# Build chapter 5's programs into the shared code/target folder.
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
for p in whereruns wrkcount; do (cd $p && cargo build -q --release); done
ls -l ../target/release/whereruns ../target/release/wrkcount
