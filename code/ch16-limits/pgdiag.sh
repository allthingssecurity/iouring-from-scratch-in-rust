#!/bin/sh
# Where do PostgreSQL's io_uring reads run on a warm cache, during pgbench -S
# and during a sequential scan, SELECT sum(abalance)?
# Counts io_uring submissions, hand-offs to io-wq and io-wq threads during
# each run. Uses pgwarm.sh's database (run that first).
# Usage: ./pgdiag.sh [RUNS]
cd "$(dirname "$0")"
RUNS=${1:-3}
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
B=/usr/lib/postgresql/18/bin
D=/var/tmp/ch16-pg
PG="sudo -u postgres"
PORT=5441
$PG $B/pg_ctl -D $D -o "-p $PORT -k /tmp -c io_method=io_uring" \
  -l /tmp/ch16-pg.log -w start >/dev/null
Q="$PG $B/psql -h /tmp -p $PORT -X -q -t -A postgres"
for i in 1 2; do $Q -c "SELECT sum(abalance) FROM pgbench_accounts" >/dev/null; done
for q in "count(*)" "sum(abalance)"; do
  echo "plan for $q: $($Q -c "EXPLAIN (COSTS OFF) SELECT $q FROM pgbench_accounts" |
    tr "\n" " ")"
done
for i in $(seq 1 $RUNS); do
  sudo bpftrace -q -e '
    tracepoint:io_uring:io_uring_submit_req { @submit[str(args.op_str)] = count(); }
    tracepoint:io_uring:io_uring_queue_async_work { @to_io_wq = count(); }
    interval:s:30 { exit(); }' > /tmp/ch16-diag.txt &
  BT=$!
  sleep 8 # let bpftrace attach first
  tps=$($PG $B/pgbench -h /tmp -p $PORT -S -c 2 -j 2 -T 20 postgres 2>/dev/null |
    grep -E "^tps" | cut -d" " -f1-3)
  echo "run $i: $tps, io-wq threads now: $(ps -eLo comm | grep -c iou-wrk)"
  wait $BT
  grep -v "^$" /tmp/ch16-diag.txt | sed "s/^/  /"
done
for i in $(seq 1 $RUNS); do
  sudo bpftrace -q -e '
    tracepoint:io_uring:io_uring_submit_req { @submit[str(args.op_str)] = count(); }
    tracepoint:io_uring:io_uring_queue_async_work { @to_io_wq = count(); }
    interval:s:15 { exit(); }' > /tmp/ch16-diag.txt &
  BT=$!
  sleep 8 # let bpftrace attach before the 0.6-second query starts
  t=$(printf "\\\\timing on\nSELECT sum(abalance) FROM pgbench_accounts;\n" |
    $Q | grep Time)
  echo "sum(abalance) run $i: $t, io-wq threads now: $(ps -eLo comm | grep -c iou-wrk)"
  wait $BT
  grep -v "^$" /tmp/ch16-diag.txt | sed "s/^/  /"
done
# Which system calls do the postgres processes make for one sum(abalance)?
# x86_64: 17 pread64, 295 preadv, 327 preadv2, 426 io_uring_enter.
sudo bpftrace -q -e '
  tracepoint:raw_syscalls:sys_enter /comm == "postgres" &&
    (args.id == 17 || args.id == 295 || args.id == 327 || args.id == 426)/ {
    @calls[args.id] = count(); }
  interval:s:15 { exit(); }' > /tmp/ch16-diag.txt &
BT=$!
sleep 8
t=$(printf "\\\\timing on\nSELECT sum(abalance) FROM pgbench_accounts;\n" | $Q | grep Time)
echo "sum(abalance) under syscall count: $t"
wait $BT
grep -v "^$" /tmp/ch16-diag.txt | sed "s/^/  /"
$PG $B/pg_ctl -D $D -w stop >/dev/null
