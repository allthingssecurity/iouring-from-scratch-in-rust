#!/bin/sh
# Cold sequential scans of the big table: for each configuration, empty the
# page cache and restart PostgreSQL, then time SELECT count(*).
# Usage: ./pg-scan.sh RUNS CONFIG...
#   CONFIG is settings joined by commas, e.g. io_method=worker,io_workers=1
cd "$(dirname "$0")"; . ./pg-env.sh
pg_start
RUNS=$1; shift
echo "# $(nproc) vCPUs, $(free -g | awk '/Mem/ {print $2}') GB RAM," \
  "big = $($PSQL -tAc "select pg_size_pretty(pg_relation_size('big'))")"
for cfg in "$@"; do
  $PSQL -c "alter system reset all"
  for kv in $(echo "$cfg" | tr , ' '); do
    $PSQL -c "alter system set ${kv%%=*} = '${kv#*=}'"
  done
  for r in $(seq 1 "$RUNS"); do
    cold
    cyc_start
    t0=$(date +%s.%N)
    n=$($PSQL -tAc "select count(*) from big")
    t1=$(date +%s.%N)
    m=$(cyc_stop)
    awk -v c="$cfg" -v r="$r" -v n="$n" -v a="$t0" -v b="$t1" \
      -v m="$m" \
      -v mb="$($PSQL -tAc "select pg_relation_size('big')")" \
      'BEGIN {printf "%-40s run %d: %d rows %6.2f s %6.1f MB/s, max pause %s us\n",
        c, r, n, b - a, mb / 1e6 / (b - a), m}'
  done
done
$PSQL -c "alter system reset all"
pg_stop
