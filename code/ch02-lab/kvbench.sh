#!/bin/sh
# Baselines: redis-benchmark against kvring-threads, Redis 7.0, Valkey 7.2
# and Dragonfly v2.1. Same client settings for all: 50 connections, 100,000
# random keys, SET then GET; once with one request in flight per connection
# (-P 1, 200,000 requests) and once with 16 (-P 16, 1,000,000 requests).
# The server runs on CPU 1, the client on CPU 0. Each line also shows how
# busy each CPU was and cyclictest's worst pause during the run.
# Usage: ./kvbench.sh [RUNS]
cd "$(dirname "$0")"
. ./pause.sh
RUNS=${1:-3}
../kvring/build.sh >/dev/null || exit 1
# Busy jiffies and total jiffies of cpu0 and cpu1, from /proc/stat.
snap() { awk "/^cpu[01] / {b = \$2+\$3+\$4+\$7+\$8+\$9;
  print b, b+\$5+\$6}" /proc/stat | tr "\n" " "; }
busy() { echo "$1 $2" | awk "{printf \"cpu0 %.0f%% cpu1 %.0f%%\",
  100*(\$5-\$1)/(\$6-\$2), 100*(\$7-\$3)/(\$8-\$4)}"; }
bench() { # $1 = name, $2 = port
  for p in 1 16; do
    n=200000; [ $p = 16 ] && n=1000000
    for i in $(seq 1 $RUNS); do
      redis-cli -p $2 FLUSHALL >/dev/null
      pause_start; s0=$(snap)
      r=$(taskset -c 0 redis-benchmark -p $2 -t set,get -n $n -c 50 \
          -P $p -r 100000 -q 2>/dev/null | tr "\r" "\n" |
          grep "per second" | sed -E "s/: ([0-9.]+) requests per second, \
p50=([0-9.]+) msec/ \1 \2/")
      s1=$(snap)
      echo "$1 -P $p run $i:" $r "|" "$(busy "$s0" "$s1")" \
        "| pause" $(pause_stop)
    done
  done
}
echo "# name: SET rps p50_ms GET rps p50_ms | CPU busy | cyclictest max"
taskset -c 1 ../target/release/kvring-threads 127.0.0.1:6390 2>/dev/null &
KV=$!; sleep 1; bench kvring-threads 6390; kill $KV
sudo systemctl start redis-server
sudo taskset -apc 1 "$(pidof redis-server)" >/dev/null
sleep 1; bench redis 6379; sudo systemctl stop redis-server
sudo systemctl start valkey-server
sudo taskset -apc 1 "$(pidof valkey-server)" >/dev/null
sleep 1; bench valkey 6380; sudo systemctl stop valkey-server
# Dragonfly does not answer CONFIG GET as redis-benchmark expects; it warns
# on stderr and goes on.
taskset -c 1 dragonfly --port 6381 --dir /tmp --dbfilename "" \
  --proactor_threads 1 --logtostderr > /tmp/df.log 2>&1 &
DF=$!; sleep 2; bench dragonfly 6381; kill $DF
