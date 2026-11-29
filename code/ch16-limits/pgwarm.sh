#!/bin/sh
# PostgreSQL 18 on a warm cache: io_method sync, worker and io_uring.
# A pgbench database of scale 50 (about 750 MB) that fits in the page cache
# but not in shared_buffers (128 MB). Two workloads: pgbench -S (select-only,
# 2 clients, 20 s) and a sequential scan, SELECT sum(abalance), timed by psql.
# (count(*) would be an index-only scan of the 107 MB primary key, which
# fits in shared_buffers and reads nothing.) SCAN_ONLY=1 skips pgbench.
# Usage: ./pgwarm.sh [RUNS] [METHODS]   (default: "sync worker io_uring")
cd "$(dirname "$0")"
. ../ch02-lab/pause.sh
RUNS=${1:-3}
METHODS=${2:-sync worker io_uring}
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
B=/usr/lib/postgresql/18/bin
D=/var/tmp/ch16-pg
PG="sudo -u postgres"
PORT=5441
# Time some task was stalled waiting for I/O (PSI "full"), in microseconds:
# near zero when the database really is in the page cache.
iowait_us() { sed -n "s/^full.*total=//p" /proc/pressure/io; }
sudo systemctl stop postgresql 2>/dev/null
if ! sudo test -f $D/PG_VERSION; then
  sudo install -d -o postgres -m 700 $D
  $PG $B/initdb -D $D >/dev/null
  $PG $B/pg_ctl -D $D -o "-p $PORT -k /tmp" -l /tmp/ch16-pg.log -w start >/dev/null
  $PG $B/pgbench -h /tmp -p $PORT -i -s 50 -q postgres 2>&1 | tail -1
  $PG $B/pg_ctl -D $D -w stop >/dev/null
fi
$PG $B/postgres --version
for m in $METHODS; do
  $PG $B/pg_ctl -D $D -o "-p $PORT -k /tmp -c io_method=$m" \
    -l /tmp/ch16-pg.log -w start >/dev/null
  Q="$PG $B/psql -h /tmp -p $PORT -X -q -t -A postgres"
  echo "== io_method = $($Q -c "SHOW io_method")," \
    "shared_buffers = $($Q -c "SHOW shared_buffers")," \
    "db $($Q -c "SELECT pg_size_pretty(pg_database_size(current_database()))")," \
    "parallel workers per gather $($Q -c "SHOW max_parallel_workers_per_gather")"
  # warm the page cache (every file of the cluster) and the plan
  sudo find $D -type f -exec cat {} + > /dev/null
  for i in 1 2; do $Q -c "SELECT sum(abalance) FROM pgbench_accounts" >/dev/null; done
  $Q -c "EXPLAIN (COSTS OFF) SELECT sum(abalance) FROM pgbench_accounts" | tr "\n" " "
  echo
  [ -n "$SCAN_ONLY" ] || for i in $(seq 1 $RUNS); do
    io0=$(iowait_us)
    pause_start
    tps=$($PG $B/pgbench -h /tmp -p $PORT -S -c 2 -j 2 -T 20 postgres 2>/dev/null |
      grep -E "^tps|latency average" | tr "\n" " ")
    echo "pgbench -S run $i: $tps pause $(pause_stop)," \
      "stalled on I/O $(( ($(iowait_us) - io0) / 1000 )) ms"
  done
  for i in $(seq 1 $RUNS); do
    pause_start
    t=$(printf "\\\\timing on\nSELECT sum(abalance) FROM pgbench_accounts;\n" |
      $PG $B/psql -h /tmp -p $PORT -X -q -t -A postgres | grep Time)
    echo "sum(abalance) run $i: $t pause $(pause_stop)"
  done
  $PG $B/pg_ctl -D $D -w stop >/dev/null
done
