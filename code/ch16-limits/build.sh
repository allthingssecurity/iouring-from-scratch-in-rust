#!/bin/sh
# Build chapter 16's programs (and kvring-threads, which it measures).
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
for p in kvring-uring-basic smallio kvping; do (cd $p && cargo build -q --release); done
(cd ../kvring/kvring-threads && cargo build -q --release)
cd ../target/release && ls -l kvring-uring-basic smallio kvping kvring-threads
