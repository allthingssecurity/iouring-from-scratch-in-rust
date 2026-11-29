#!/bin/sh
# Dragonfly under redis-benchmark, with and without the timeline tracer:
# what its rings look like (fdinfo), where its requests wait, and what the
# tracing costs. Port 6399, so it can't meet another chapter's server.
# Usage: ./df-tl.sh [requests]
cd "$(dirname "$0")"
N=${1:-400000}
. ../ch09-copy/nolock.sh
D=/tmp/ch14df; rm -rf $D; mkdir -p $D
/usr/local/bin/dragonfly --port 6399 --proactor_threads 2 --dir $D \
  --dbfilename ch14 --maxmemory 2gb --logtostderr > $D/log 2>&1 &
until redis-cli -p 6399 ping 2>/dev/null | grep -q PONG; do sleep 0.2; done
pid=$(pgrep -f 'dragonfly --port 6399')
bench() {
  redis-benchmark -p 6399 -t set,get -n "$N" -c 50 -r 100000 -q 2>/dev/null |
    tr '\r' '\n' | grep 'requests per second' | sed 's/^/  /'
}
echo "== dragonfly $pid: threads and rings"
ps -L -o tid=,comm= -p "$pid" | awk '{print $2}' | sort | uniq -c |
  sed 's/^/  /'
for fd in $(ls -l /proc/$pid/fd | awk '/io_uring/ {print $9}'); do
  echo "-- /proc/$pid/fdinfo/$fd"
  grep -E '^(SqMask|SqHead|SqTail|CqMask|CqHead|CqTail|SqThread|UserFiles|UserBufs)' /proc/$pid/fdinfo/$fd |
    tr '\n' ' ' | sed 's/\t/ /g; s/^/  /'; echo
done
echo "== redis-benchmark, no tracing (3 runs)"
for r in 1 2 3; do bench; done
echo "== redis-benchmark with uringtl.bt attached"
sudo BPFTRACE_PERF_RB_PAGES=4096 BPFTRACE_MAX_MAP_KEYS=65536 \
  bpftrace uringtl.bt "$pid" 600 > /tmp/ch14-tl.txt 2>&1 &
until grep -q tracing /tmp/ch14-tl.txt; do sleep 0.2; done
bench
sudo pkill -INT -f 'bpftrace uringtl.bt'; sleep 2
../target/release/uringtl --timeline 16 --from 2000 /tmp/ch14-tl.txt
redis-cli -p 6399 shutdown nosave > /dev/null 2>&1; wait
