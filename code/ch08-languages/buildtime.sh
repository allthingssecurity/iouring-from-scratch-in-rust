#!/bin/sh
# Time a clean release build of each version, with its dependencies, from
# sources already downloaded (cargo fetch), in a target folder of its own.
# Usage: buildtime.sh [RUNS] [PROGRAMS...]
cd "$(dirname "$0")"
. ~/.cargo/env
RUNS=${1:-3}; shift
P=${*:-qcp-sync qcp-uring qcp-rustix qcp-c qcp-tokio qcp-monoio qcp-compio}
for p in $P; do
  printf "%-11s" $p
  for r in $(seq $RUNS); do
    rm -rf /tmp/bt; mkdir -p /tmp/bt
    t0=$(date +%s.%N)
    if [ $p = qcp-c ]; then
      gcc -O2 -Wall -o /tmp/bt/qcp-c c/qcp-c.c -luring
    else
      (cd $p && CARGO_TARGET_DIR=/tmp/bt cargo build -q --offline --release)
    fi
    t1=$(date +%s.%N)
    printf " %6.1f s" $(echo "$t1 - $t0" | bc)
  done
  echo
done
rm -rf /tmp/bt
