#!/bin/sh
# Build chapter 4's programs (ownfail is built by run.sh: it must fail).
set -e
cd "$(dirname "$0")"
. ~/.cargo/env
for p in ooorder cqflood shortread uafdemo ownread owncost; do
  (cd $p && cargo build -q --release)
done
