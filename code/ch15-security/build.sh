#!/bin/sh
# Build chapter 15's programs into the shared code/target folder.
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
for p in ringprobe ringfetch ringfence ringjail; do (cd $p && cargo build -q --release); done
cd ../target/release && ls -l ringprobe ringfetch ringfence ringjail
