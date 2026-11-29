#!/bin/sh
# Build kvring-final and the servers this chapter measures again: chapter
# 10's kvring-uring and kvring-epoll, chapter 11's kvring-rt and chapter
# 12's kvring-group.
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
(cd kvring-final && cargo build -q --release)
for p in ../ch10-server/kvring-uring ../ch10-server/kvring-epoll \
    ../ch11-runtime/kvring-rt ../ch12-commit/kvring-group; do
  (cd $p && cargo build -q --release)
done
ls -l ../target/release/kvring-final ../target/release/kvring-uring \
  ../target/release/kvring-epoll ../target/release/kvring-rt \
  ../target/release/kvring-group | awk '{print $5, $9}'
