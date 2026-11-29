#!/bin/sh
# The nightly backup next to live traffic. pgbench sends transactions at a
# fixed rate for SECONDS while a copier copies the data directory; then we
# print pgbench's latency percentiles and how fast the copier went.
# Usage: ./polite.sh SECONDS TPS RUNS COPIER...
#   COPIER: none, cp, cp-idle, "ucp OPTIONS", "pg_basebackup OPTIONS"
# With ROUNDS=1 in the environment, each round runs every copier once, so
# the copiers share whatever drift the session has.
cd "$(dirname "$0")"; . ./pg-env.sh
pg_start
T=$1; TPS=$2; RUNS=$3; shift 3
UCP=$(realpath ../target/release/ucp)
B=$W/backup; L=/tmp/ch09pgb
BENCH=$PGDATA/base/$($PSQL -tAc \
  "select oid from pg_database where datname = 'bench'")
echo "# pgbench -R $TPS -c 4 -j 2 for $T s; data directory $(du -sh "$PGDATA" |
  cut -f1)"
echo "copier                     p50 ms  p99 ms p99.9 ms  max ms  tps" \
  "  read MB/s pause"
one() { # one pgbench window next to copier $1
  c=$1
  rm -rf "$B" "$L"; mkdir -p "$L"; sync
  echo 3 | sudo tee /proc/sys/vm/drop_caches >/dev/null
  cat "$BENCH"/* > /dev/null # pgbench's tables back in the page cache
  $PSQL -c checkpoint; sleep 2
  cyc_start
  # Sectors read from the disk during the window: pgbench's tables are
  # in the page cache, so this is the copier's progress. (Field 3 of
  # /sys/block/DEV/stat, 512-byte sectors.)
  r0=$(awk '{print $3}' /sys/block/$PGDEV/stat)
  case $c in
    none) pid= ;;
    cp) cp -a "$PGDATA" "$B" 2>/dev/null & pid=$! ;;
    # the idle I/O class: honoured by mq-deadline and BFQ, not by none
    cp-idle) ionice -c 3 cp -a "$PGDATA" "$B" 2>/dev/null & pid=$! ;;
    ucp*) $UCP ${c#ucp} "$PGDATA" "$B" >/dev/null 2>&1 & pid=$! ;;
    pg_basebackup*) $PGBIN/pg_basebackup -D "$B" -X stream -c fast \
                      ${c#pg_basebackup} 2>/dev/null & pid=$! ;;
  esac
  $PGBIN/pgbench -n -c 4 -j 2 -R "$TPS" -T "$T" -l --log-prefix=$L/l \
    bench > $L/summary 2>&1
  still=; if [ -n "$pid" ] && kill -0 $pid 2>/dev/null; then
    still=+; kill $pid; wait $pid 2>/dev/null
  fi
  m=$(cyc_stop)
  copied=$(( ($(awk '{print $3}' /sys/block/$PGDEV/stat) - r0) * 512 ))
  tps=$(grep -o 'tps = [0-9.]*' $L/summary | head -1 | cut -d' ' -f3)
  # Column 3 of pgbench's log: the transaction's latency in microseconds.
  cat $L/l.* | awk '{print $3}' | sort -n | awk -v c="$c" -v tps="$tps" \
    -v mb="$copied" -v t="$T" -v s="$still" -v m="$m" '
    {v[NR] = $1} END {
    printf "%-25s %7.1f %7.1f %8.1f %7.1f %4.0f %7.1f%s %5s\n", c,
      v[int(NR * .5)] / 1000, v[int(NR * .99)] / 1000,
      v[int(NR * .999)] / 1000, v[NR] / 1000, tps, mb / 1e6 / t, s, m}'
}
if [ -n "$ROUNDS" ]; then
  for r in $(seq 1 "$RUNS"); do
    echo "== round $r, $(date -u +%H:%M:%S) UTC"
    for c in "$@"; do one "$c"; done
  done
else
  for c in "$@"; do
    for r in $(seq 1 "$RUNS"); do one "$c"; done
  done
fi
rm -rf "$B" "$L"
pg_stop
