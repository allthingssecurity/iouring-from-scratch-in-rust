#!/bin/sh
# Build chapter 12's server (chapter 7's kvring-aof is the baseline).
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
(cd ../ch07-chains/kvring-aof && cargo build -q --release)
(cd kvring-group && cargo build -q --release)
ls -l ../target/release/kvring-aof ../target/release/kvring-group
