#!/bin/sh
# Build chapter 10's servers (and kvring-threads, the baseline) into the
# shared code/target folder.
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
(cd ../kvring/kvring-threads && cargo build -q --release)
for p in kvring-epoll kvring-uring; do (cd $p && cargo build -q --release); done
ls -l ../target/release/kvring-threads ../target/release/kvring-epoll \
  ../target/release/kvring-uring | awk '{print $5, $9}'
