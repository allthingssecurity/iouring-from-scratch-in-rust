#!/bin/sh
# How many transactions a second can pgbench get at all on this disk? The
# polite-backup test then runs it at a fixed rate well below that.
# Usage: ./pgbench-max.sh [seconds] [runs]
cd "$(dirname "$0")"; . ./pg-env.sh
pg_start
for r in $(seq 1 "${2:-3}"); do
  cyc_start
  out=$($PGBIN/pgbench -n -c 4 -j 2 -T "${1:-30}" bench 2>&1)
  m=$(cyc_stop)
  echo "run $r: $(echo "$out" | grep -E 'latency average|^tps' | tr '\n' ' ')" \
    "max pause $m us"
done
pg_stop
