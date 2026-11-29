#!/bin/sh
# Does a GET wait for someone else's fsync? One client sends GETs while 32
# others send durable SETs to the same server (same 100,000 keys). Prints
# the GET client's rate and latency, and the GET rate with no SET load.
# Usage: getlat.sh DIR RUNS CONFIG...   (CONFIG: see servers.sh)
cd "$(dirname "$0")"
DIR=${1:?usage: getlat.sh DIR RUNS CONFIG...}; RUNS=$2; shift 2
D=$DIR/ch17-getlat
. ./servers.sh
get() { redis-benchmark -p $PORT -t get -n $1 -c 1 -r 100000 --csv |
  grep -v '"test"' | tr -d '"' | awk -F, '{printf "%s GET/s, p50 %s ms," \
  " p99 %s ms, max %s ms", $2, $5, $7, $8}'; }
for run in $(seq 1 $RUNS); do
  for cfg in "$@"; do
    start $cfg
    redis-benchmark -p $PORT -t set -n 20000 -c 8 -r 100000 -q >/dev/null
    alone=$(get 20000)
    sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q -D 600 >$D/ct.txt &
    CT=$!
    redis-benchmark -p $PORT -t set -n 100000000 -c 32 -r 100000 -q \
      >/dev/null 2>&1 &
    LOAD=$!; sleep 1
    k0=$(redis-cli -p $PORT aofstats 2>/dev/null | awk '{print $4}')
    s0=$(date +%s.%N)
    busy=$(get 3000)
    s1=$(date +%s.%N)
    k1=$(redis-cli -p $PORT aofstats 2>/dev/null | awk '{print $4}')
    kill $LOAD; wait $LOAD 2>/dev/null
    sudo pkill -INT -x cyclictest; wait $CT 2>/dev/null
    ct=$(grep -o "Max: *[0-9]*" $D/ct.txt | awk '{print $2}')
    sets=$(echo "$k0 $k1 $s0 $s1" | awk '$1 != "" { printf "%.0f",
      ($2 - $1) / ($4 - $3) }')
    echo "$cfg run $run: alone: $alone"
    echo "$cfg run $run: with 32 SET clients: $busy;" \
      "SETs/s ${sets:-n/a}, pause $ct us"
    stop $cfg
  done
done
rm -rf $D
