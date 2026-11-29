#!/bin/sh
# Where one request's server CPU goes. Each server runs alone on CPU 1
# (one thread); redis-benchmark runs on CPU 0 with 50 connections, no
# pipelining, SET then GET, 64-byte values. Per run: one plain run for the
# rate and the CPU time per request (the server's own ticks, and CPU 1's
# busy time from /proc/stat), then the same run under `perf record -C 1`,
# its samples sorted into buckets by classify.awk. cyclictest watches CPU 0.
# Usage: perfcpu.sh RUNS SERVER...   (SERVER: uring epoll rt redis)
cd "$(dirname "$0")"
RUNS=${1:?usage: perfcpu.sh RUNS SERVER...}; shift
T=$(cd .. && pwd)/target/release
N=400000
start() { # name -> PORT PID
  case $1 in
  uring) P=6397; taskset -c 1 $T/kvring-uring 127.0.0.1:$P -t 1 \
      >/dev/null 2>/tmp/ch17-srv.log & ;;
  epoll) P=6396; taskset -c 1 $T/kvring-epoll 127.0.0.1:$P -t 1 \
      >/dev/null 2>&1 & ;;
  rt) P=6398; taskset -c 1 $T/kvring-rt 127.0.0.1:$P -t 1 --no-pin \
      >/dev/null 2>/tmp/ch17-srv.log & ;;
  final) P=6405; rm -f /tmp/ch17-none.aof*
    taskset -c 1 $T/kvring-final 127.0.0.1:$P /tmp/ch17-none.aof \
      --sync none --prealloc 0 >/dev/null 2>&1 & ;;
  redis) P=6379; taskset -c 1 redis-server --port $P --save "" \
      --appendonly no --logfile "" >/dev/null & ;;
  esac
  PID=$!
  for i in $(seq 1 50); do
    redis-cli -p $P PING 2>/dev/null | grep -q PONG && break; sleep 0.2
  done
}
ticks() { awk '{print $14+$15}' /proc/$PID/stat; }
cpu1() { awk '/^cpu1 / {print $2+$3+$4+$7+$8}' /proc/stat; }
bench() { taskset -c 0 redis-benchmark -p $P -t set,get -n $N -c 50 \
  -r 100000 -d 64 --csv | grep -v '"test"' | tr -d '"'; }
echo "== $(hostname), $(uname -r), $(date -u +%FT%TZ)"
for r in $(seq 1 $RUNS); do for s in "$@"; do
  start $s
  redis-benchmark -p $P -t set -n 20000 -c 50 -r 100000 -q >/dev/null
  sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q -D 600 >/tmp/ch17-ct.txt &
  CT=$!; sleep 0.2
  t0=$(ticks); c0=$(cpu1)
  out=$(bench)
  t1=$(ticks); c1=$(cpu1)
  sudo pkill -INT -x cyclictest; wait $CT 2>/dev/null
  ct=$(grep -o "Max: *[0-9]*" /tmp/ch17-ct.txt | awk '{print $2}')
  echo "$out" | awk -F, -v s=$s -v r=$r '{ printf "%s run %d: %s rps=%s " \
    "p50=%s p99=%s\n", s, r, $1, $2, $5, $7 }'
  # Ticks are 10 ms; two tests of N requests each.
  echo "$s run $r: server_cpu_us_per_req=$(echo "$t0 $t1" | awk -v n=$N \
    '{printf "%.2f", ($2-$1)*10000/(2*n)}') cpu1_busy_us_per_req=$(echo \
    "$c0 $c1" | awk -v n=$N '{printf "%.2f", ($2-$1)*10000/(2*n)}')" \
    "cyclictest_max_us=$ct"
  f=/tmp/ch17-perf-$s.data
  sudo perf record -q -C 1 -F 1999 -o $f -- sh -c \
    "taskset -c 0 redis-benchmark -p $P -t set,get -n $N -c 50 \
     -r 100000 -d 64 -q >/dev/null" 2>/dev/null
  echo "$s run $r perf:"
  V=0; [ $r = 1 ] && V=1
  sudo perf report -i $f --stdio --no-children --sort dso,sym \
    --percent-limit 0 -q 2>/dev/null | awk -v VERBOSE=$V -f classify.awk
  if [ $s = redis ]; then redis-cli -p $P shutdown nosave >/dev/null
  else kill $PID; fi
  wait $PID 2>/dev/null
  # kvring-uring's own counters (enters, CQEs) for the last test it served
  [ $s = uring ] && grep "^thread" /tmp/ch17-srv.log | tail -1
  sudo rm -f $f
done; done
