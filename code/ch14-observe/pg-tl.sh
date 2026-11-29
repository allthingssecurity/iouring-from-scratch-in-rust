#!/bin/sh
# A PostgreSQL 18 query under the timeline: a cold count(*) of chapter 9's
# big table with io_method = io_uring. The scanning backend is pinned to one
# CPU, then the other, to check that the tracepoints see both.
# Usage: ./pg-tl.sh [seconds traced per run]
cd "$(dirname "$0")"
SECS=${1:-4}
cd ../ch09-copy && . ./pg-env.sh && cd ../ch14-observe
pg_start
$PSQL -c "alter system reset all" -c "alter system set io_method = io_uring"
for cpu in 1 0; do
  cold
  rm -f /tmp/ch14-pgpid
  $PSQL > /tmp/ch14-pg.txt 2>&1 <<EOF &
\pset tuples_only on
\pset format unaligned
select pg_backend_pid() \g /tmp/ch14-pgpid
select pg_sleep(2);
select count(*) from big;
EOF
  until [ -s /tmp/ch14-pgpid ]; do sleep 0.1; done
  pid=$(cat /tmp/ch14-pgpid)
  taskset -p -c $cpu "$pid" > /dev/null
  echo "== backend $pid pinned to CPU $cpu," \
    "$(ls -l /proc/$pid/fd | grep -c 'io_uring') io_uring fds open"
  sleep 4 # into the scan
  ./timeline.sh "$pid" "$SECS" --timeline 14
  for fd in $(ls -l /proc/$pid/fd | awk '/io_uring/ {print $9}'); do
    if grep -q 'SqTail:[[:space:]]*[1-9]' /proc/$pid/fdinfo/$fd; then
      echo "-- /proc/$pid/fdinfo/$fd (a ring this backend has used)"
      head -16 /proc/$pid/fdinfo/$fd
    fi
  done 2>/dev/null
  wait
done
$PSQL -c "alter system reset all"; pg_stop
