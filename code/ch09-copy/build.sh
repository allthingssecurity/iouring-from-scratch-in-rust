#!/bin/sh
# Build chapter 9's program into the shared code/target folder.
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
(cd ucp && cargo build -q --release)
ls -l ../target/release/ucp
