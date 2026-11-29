#!/bin/sh
# Watch one cold scan: what the disk sees (iostat), who sends the block
# requests and how big they are (bpftrace), and PostgreSQL's own list of
# I/Os in flight (pg_aios).  Usage: ./pg-look.sh CONFIG   (as in pg-scan.sh)
cd "$(dirname "$0")"; . ./pg-env.sh
pg_start
cfg=$1
$PSQL -c "alter system reset all"
for kv in $(echo "$cfg" | tr , ' '); do
  $PSQL -c "alter system set ${kv%%=*} = '${kv#*=}'"
done
cold
echo "== $cfg"
MM=$(cat /sys/block/$PGDEV/dev)  # major:minor; the kernel's dev_t is
DEVT=$(( (${MM%:*} << 20) | ${MM#*:} ))  # major << 20 | minor
sudo bpftrace -q -e '
tracepoint:block:block_rq_issue /args.dev == '$DEVT' &&
  (args.rwbs == "R" || args.rwbs == "RA")/ {
  @kib = hist(args.bytes / 1024); @reqs[pid, comm] = count(); }
tracepoint:io_uring:io_uring_submit_req { @sqes[pid, comm] = count(); }
tracepoint:io_uring:io_uring_queue_async_work { @iowq = count(); }
' > /tmp/ch09-bt.txt 2>&1 &
sleep 3
iostat -x -y -d $PGDEV 1 > /tmp/ch09-iostat.txt &
rm -f /tmp/ch09-pid
$PSQL > /tmp/ch09-scan.txt 2>&1 <<EOF &
\pset tuples_only on
\pset format unaligned
select pg_backend_pid() \g /tmp/ch09-pid
select count(*) from big;
EOF
scan=$!
until [ -s /tmp/ch09-pid ]; do sleep 0.1; done
pid=$(cat /tmp/ch09-pid)
sleep 8
for i in 1 2 3; do
  $PSQL -c "select pid, io_id, state, operation, off, length,
    target_desc, f_sync, f_buffered from pg_aios order by io_id limit 12"
  # kernel io-wq workers appear as threads of the backend (iou-wrk-PID)
  echo "backend $pid: $(ps -L -o comm= -p $pid | grep -c iou-wrk)" \
    "iou-wrk threads; postgres processes: $(pgrep -c -x postgres)"
  sleep 1
done
wait $scan; echo "scanning backend: pid $pid"
pkill -x iostat
sudo pkill -INT -x bpftrace; sleep 1
echo "-- iostat during the scan (middle three seconds)"
awk '/^Device/ {for (i = 1; i <= NF; i++) h[$i] = i; hdr = 1; next}
  $1 == dev {n++; line[n] = sprintf("%8s %8s %8s %8s %8s", $h["r/s"],
    ("rMB/s" in h) ? $h["rMB/s"] : $h["rkB/s"] / 1024, $h["rareq-sz"],
    $h["r_await"], $h["aqu-sz"])}
  END {print "     r/s    rMB/s rareq-sz  r_await   aqu-sz";
    for (i = int(n / 2) - 1; i <= int(n / 2) + 1; i++) print line[i]}' \
  dev=$PGDEV /tmp/ch09-iostat.txt
echo "-- bpftrace"
cat /tmp/ch09-bt.txt
echo "-- who is who"
$PSQL -c "select pid, backend_type from pg_stat_activity
  where backend_type in ('client backend', 'io worker') order by 2, 1"
pg_stop
