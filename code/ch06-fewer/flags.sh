#!/bin/bash
# Chapter 6: the setup flags and registrations PostgreSQL 18 and Dragonfly
# choose, caught when they create their rings; then io_uring_enter calls
# and SQEs per request under load.
cd "$(dirname "$0")"
# Never leave the servers running for the next person on the VM.
trap 'pkill -x dragonfly; sudo pg_ctlcluster 18 main stop 2>/dev/null' EXIT
echo "io_method = 'io_uring'" |
  sudo tee /etc/postgresql/18/main/conf.d/ch06.conf >/dev/null
sudo pg_ctlcluster 18 main stop 2>/dev/null
pkill -x dragonfly; sleep 1
sudo bpftrace -q rings.bt 12 > /tmp/ch06-rings.txt & BT=$!
sleep 4
sudo pg_ctlcluster 18 main start
mkdir -p /tmp/ch06-df
# --maxmemory: next to PostgreSQL on the 1 GB e2-micro, Dragonfly would find
# less than the 256 MiB per thread it wants and exit (chapter 2.8).
/usr/local/bin/dragonfly --port 6381 --dir /tmp/ch06-df --proactor_threads 2 \
  --maxmemory=512mb --logtostderr >/tmp/ch06-df.log 2>&1 &
wait $BT
echo "== rings created and registrations (comm, flags, sq, cq)"
grep -v '^$' /tmp/ch06-rings.txt
echo "== ring fds and fdinfo"
P=$(head -1 /var/run/postgresql/18-main.pid)
echo "postmaster $P: $(sudo ls -l /proc/$P/fd | grep -c io_uring) rings"
D=$(pgrep -x dragonfly)
echo "dragonfly $D: $(ls -l /proc/$D/fd | grep -c io_uring) rings"
F=$(ls -l /proc/$D/fd | grep io_uring | head -1 | awk '{print $9}')
grep -E "SqThread|UserFiles|UserBufs" /proc/$D/fdinfo/$F
echo "== per request: PostgreSQL pgbench -S (4 clients, 10 s)"
sudo bpftrace -q perreq.bt 15 > /tmp/ch06-pq.txt & BT=$!
sleep 3
sudo -u postgres pgbench -n -S -c 4 -j 2 -T 10 ch05 2>&1 |
  grep -E "^tps|processed"
wait $BT; grep -v '^$' /tmp/ch06-pq.txt
echo "== per request: PostgreSQL sequential scans (10 s)"
sudo bpftrace -q perreq.bt 15 > /tmp/ch06-ps.txt & BT=$!
sleep 3
end=$((SECONDS + 9)); n=0
while [ $SECONDS -lt $end ]; do
  sudo -u postgres psql -qtAc "SELECT sum(abalance) FROM pgbench_accounts" \
    ch05 >/dev/null; n=$((n + 1))
done
echo "scans: $n"; wait $BT; grep -v '^$' /tmp/ch06-ps.txt
echo "== per request: Dragonfly, redis-benchmark GET+SET (50 clients)"
sudo bpftrace -q perreq.bt 25 > /tmp/ch06-dq.txt & BT=$!
sleep 3
redis-benchmark -p 6381 -c 50 -n 200000 -t set,get -q 2>&1 |
  tr '\r' '\n' | grep -E "^(SET|GET):" | grep -v "rps="
wait $BT; grep -v '^$' /tmp/ch06-dq.txt
pkill -x dragonfly
sudo pg_ctlcluster 18 main stop
