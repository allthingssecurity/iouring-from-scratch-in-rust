#!/bin/sh
# Chapter 6: what the SQPOLL thread does with its CPU on a 2-vCPU VM.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
. ./measure.sh
O=$(realpath ../target/release/opcost)
Q=$(realpath ../target/release/sqidle)
echo "## 1. Busy, idle, asleep: sqidle with sq_thread_idle 1000 ms and 100 ms"
taskset -c 1 "$Q" 1000
taskset -c 1 "$Q" 100
echo "## 2. pidstat -t while opcost read sqpoll runs"
taskset -c 1 "$O" read sqpoll 32 12000000 > /tmp/ch06-sq.out &
sleep 2
pidstat -t -p $! 1 2 | grep -E "Average.*(TID|iou-sqp|opcost)"
wait; cat /tmp/ch06-sq.out
echo "## 3. Who else wants the CPU: app on CPU 1 (3 runs each)"
hogged() { # run "$@" while a busy loop holds CPU 0
  taskset -c 0 sh -c 'while :; do :; done' & H=$!
  "$@"; kill $H
}
for s in defer sqpoll; do
  for r in 1 2 3; do
    echo "alone, SQPOLL thread on CPU 0:"
    measure taskset -c 1 "$O" read $s 32
    echo "busy loop on CPU 0:"
    measure hogged taskset -c 1 "$O" read $s 32 1000000
  done
done
for r in 1 2 3; do
  echo "SQPOLL thread on CPU 1 with the app, app spins on the CQ:"
  measure env SQCPU=1 taskset -c 1 "$O" read sqpoll 32 64000
  echo "SQPOLL thread on CPU 1 with the app, app waits in io_uring_enter:"
  measure env SQCPU=1 SQWAIT=1 taskset -c 1 "$O" read sqpoll 32 1000000
done
echo "## 4. Two copies of the app, one per CPU (3 runs each)"
two() {
  SQCPU=1 taskset -c 0 "$O" read $1 32 > /tmp/ch06-a & A=$!
  SQCPU=0 taskset -c 1 "$O" read $1 32 > /tmp/ch06-b
  wait $A
  echo "two apps: $(cat /tmp/ch06-a)"; echo "two apps: $(cat /tmp/ch06-b)"
}
for s in defer sqpoll; do
  for r in 1 2 3; do measure two $s; done
done
