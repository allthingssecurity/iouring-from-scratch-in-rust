#!/bin/sh
# kvsuper with one worker that ignores SIGTERM: the 2 s deadline (a
# TIMEOUT SQE) ends in SIGKILL.
cd "$(dirname "$0")"
T=$(pwd)/../target/release
$T/kvsuper $(pwd)/stubborn-worker.sh 1 6501 7101 &
sleep 1
t0=$(date +%s.%N)
echo "$ echo stop | socat - TCP:127.0.0.1:7101"
echo stop | socat - TCP:127.0.0.1:7101
wait
printf "stopped after %.1f s\n" $(echo "$(date +%s.%N) - $t0" | bc)
