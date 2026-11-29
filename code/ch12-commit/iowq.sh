#!/bin/sh
# Count kvring-group's SQEs by opcode (23 = WRITE, 3 = FSYNC), and how many
# of them the kernel handed to an io-wq worker, during 20,000 SETs from 32
# clients. Usage: iowq.sh [DIR]
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
D=${1:-$HOME}/ch12-iowq; rm -rf $D; mkdir -p $D
../target/release/kvring-group --sync fdatasync 127.0.0.1:6392 $D/log \
  2>/dev/null &
KV=$!
until redis-cli -p 6392 ping >/dev/null 2>&1; do sleep 0.1; done
sudo bpftrace iowq.bt > $D/bt 2>&1 &
sleep 3
redis-benchmark -p 6392 -t set -n 20000 -c 32 -r 100000 -q | tr "\r" "\n" |
  grep "per second"
redis-cli -p 6392 aofstats
sudo pkill -INT -x bpftrace; sleep 1
cat $D/bt
kill $KV; wait $KV
rm -rf $D
