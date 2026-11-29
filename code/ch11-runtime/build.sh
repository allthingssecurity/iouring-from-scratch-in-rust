#!/bin/sh
# Build chapter 11's runtime, its demo and kvring-rt.
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
for p in rtdemo kvring-rt; do (cd $p && cargo build -q --release); done
ls -l ../target/release/rtdemo ../target/release/kvring-rt |
  awk '{print $5, $9}'
