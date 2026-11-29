#!/bin/bash
# PostgreSQL 18 with io_method=io_uring under pgbench and sequential scans:
# which requests go to io-wq, and how many iou-wrk threads appear.
# Usage: ./pg.sh warm|cold   (cold drops the page cache before the load)
cd "$(dirname "$0")"
MODE=${1:-warm}
PG="sudo -u postgres"
# Never leave the server running for the next person on the VM.
trap 'sudo pg_ctlcluster 18 main stop 2>/dev/null' EXIT
echo "io_method = 'io_uring'" |
  sudo tee /etc/postgresql/18/main/conf.d/ch05.conf >/dev/null
sudo pg_ctlcluster 18 main restart
$PG psql -qtAc "SHOW io_method"
if ! $PG psql -qtAc "SELECT 1 FROM pg_database WHERE datname='ch05'" |
    grep -q 1; then
  $PG createdb ch05
  $PG pgbench -q -i -s 20 ch05 2>&1 | tail -1
fi
$PG psql -qtAc "SELECT pg_size_pretty(pg_database_size('ch05'))" ch05
sudo pg_ctlcluster 18 main restart # empty shared_buffers
if [ "$MODE" = cold ]; then
  sync; echo 3 | sudo tee /proc/sys/vm/drop_caches >/dev/null
else
  $PG psql -qtAc "SELECT sum(abalance) FROM pgbench_accounts" ch05 >/dev/null
  sudo pg_ctlcluster 18 main restart # warm page cache, cold buffers
fi
peak() { # most iou-wrk threads alive at once, and how many tasks own them
  for i in $(seq 40); do
    w=$(ps -eLo comm | grep '^iou-wrk')
    echo "$(echo "$w" | grep -c .) workers, owned by" \
      "$(echo "$w" | sort -u | grep -c .) backends"
    sleep 0.5
  done | sort -n | tail -1
}
sudo bpftrace -q dbops.bt 20 > /tmp/ch05-pg.bt &
sleep 2
peak > /tmp/ch05-pg.peak &
$PG pgbench -n -S -c 4 -j 2 -T 18 ch05 2>&1 | grep -E "^tps|latency average" &
# Sequential scans of the heap (read streams: many reads in flight) for
# 18 s. count(*) would read the primary key index instead, with pread().
scans() {
  local n=0 end=$((SECONDS + 18))
  while [ $SECONDS -lt $end ]; do
    $PG env PGOPTIONS="-c statement_timeout=18s" psql -qtAc \
      "SELECT sum(abalance) FROM pgbench_accounts" ch05 >/dev/null 2>&1 &&
      n=$((n + 1))
  done
  echo "seq scans finished by one client: $n"
}
scans & scans &
wait
echo "most iou-wrk threads at once: $(cat /tmp/ch05-pg.peak)"
grep -v '^$' /tmp/ch05-pg.bt
sudo pg_ctlcluster 18 main stop
