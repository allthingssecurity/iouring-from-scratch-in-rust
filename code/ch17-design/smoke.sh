#!/bin/sh
# kvring-final answers, makes SETs durable and replays them after kill -9,
# with one thread and with two (where half the keys live on the other one).
cd "$(dirname "$0")"
T=../target/release; L=/tmp/ch17-smoke.aof
for t in 1 2; do
  echo "== -t $t"
  rm -f $L.*
  $T/kvring-final 127.0.0.1:6405 $L -t $t 2>&1 & PID=$!
  # Wait until it answers: a 64 MiB log per thread is written first, and
  # redis-benchmark started before the listener hangs for good.
  until redis-cli -p 6405 ping >/dev/null 2>&1; do sleep 0.1; done
  for k in a b c d; do redis-cli -p 6405 set $k 1 >/dev/null; done
  redis-cli -p 6405 incr a; redis-cli -p 6405 mget a b; redis-cli -p 6405 dbsize
  redis-benchmark -p 6405 -t set,get -n 20000 -c 32 -r 1000 -q |
    tr '\r' '\n' | grep -v overall
  redis-cli -p 6405 aofstats
  kill -9 $PID; wait $PID 2>/dev/null
  $T/kvring-final 127.0.0.1:6405 $L -t $t 2>&1 & PID=$!
  until redis-cli -p 6405 ping >/dev/null 2>&1; do sleep 0.1; done
  redis-cli -p 6405 get a; redis-cli -p 6405 get d
  kill $PID; wait $PID 2>/dev/null; rm -f $L.*
done
