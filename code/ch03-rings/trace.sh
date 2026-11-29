#!/bin/sh
# Watch rawring's SQEs and CQEs from outside, started on CPU 0 then CPU 1.
cd "$(dirname "$0")"
T=../target/release
sudo bpftrace bt/watch.bt > /tmp/ch03-bt.txt 2>&1 &
sleep 4 # bpftrace needs a moment to attach
taskset -c 0 $T/rawring /etc/os-release > /dev/null
taskset -c 1 $T/rawring /etc/os-release > /dev/null
sleep 1
sudo pkill -INT -x bpftrace; wait
cat /tmp/ch03-bt.txt
