#!/bin/sh
# Build chapter 13's programs, and kvring-threads (the supervised worker).
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
for p in opprobe kvsuper shardhop ringtee sockcmd; do
  (cd $p && cargo build -q --release)
done
(cd ../kvring/kvring-threads && cargo build -q --release)
