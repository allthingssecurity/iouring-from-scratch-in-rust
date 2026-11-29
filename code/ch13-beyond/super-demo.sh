#!/bin/sh
# kvsuper with two kvring workers: kill one and watch it come back, then
# stop everything over the control port. strace counts kvsuper's own
# system calls (not its workers').
cd "$(dirname "$0")"
T=$(pwd)/../target/release
ctl() { echo "$ echo $1 | socat - TCP:127.0.0.1:7100"
        echo "$1" | socat - TCP:127.0.0.1:7100; }
st=$(mktemp)
strace -c -o $st $T/kvsuper $T/kvring-threads 2 6401 7100 &
sleep 1
echo "$ redis-cli -p 6401 PING"; redis-cli -p 6401 PING
ctl status
pid=$(pgrep -f "kvring-threads 127.0.0.1:6401")
echo "$ kill -9 $pid"; kill -9 $pid
sleep 1
ctl status
echo "$ redis-cli -p 6401 PING"; redis-cli -p 6401 PING
ctl stop
wait
echo "== strace -c, kvsuper only"
head -n 20 $st
rm -f $st
