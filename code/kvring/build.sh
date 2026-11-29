#!/bin/sh
# Build kvring's core (and run its tests) and the thread-per-connection server.
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
(cd kvcore && cargo test -q --release 2>&1 | grep -E "test result|FAILED|panicked")
(cd kvring-threads && cargo build -q --release)
ls -l ../target/release/kvring-threads
