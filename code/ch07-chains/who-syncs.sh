#!/bin/sh
# Who calls fsync, and how often? Redis's threads under strace (which
# slows Redis down a lot; we only count the calls), then kvring-aof's
# system calls.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
D=$HOME/ch07-who; rm -rf $D; mkdir -p $D
for policy in always everysec; do
  redis-server --port 6379 --dir $D --save "" --appendonly yes \
    --appendfsync $policy --daemonize no --logfile $D/redis.log &
  until redis-cli -p 6379 ping >/dev/null 2>&1; do sleep 0.1; done
  pid=$(pgrep -x redis-server)
  echo "== Redis appendfsync $policy: threads"
  for t in /proc/$pid/task/*; do echo "  ${t##*/} $(cat $t/comm)"; done
  sudo strace -f -qq -e trace=fsync,fdatasync -o $D/st \
    -p $pid &
  sleep 1
  redis-benchmark -p 6379 -t set -n 100000 -c 50 -r 100000 -q |
    tr "\r" "\n" | grep "per second"
  sleep 1.5; sudo pkill -INT -x strace; sleep 0.5
  echo "  sync calls per thread (100000 SETs):"
  awk '{print $1, $2}' $D/st | sed 's/(.*//' | sort | uniq -c |
    while read n tid call; do
      echo "  $n x $call by $tid $(cat /proc/$pid/task/$tid/comm)"
    done
  redis-cli -p 6379 shutdown nosave >/dev/null; wait
  rm -rf $D/*
done
echo "== kvring-aof, 4000 SETs from 50 clients: system calls"
../target/release/kvring-aof 127.0.0.1:6391 $D/kvring.aof 2>/dev/null &
until redis-cli -p 6391 ping >/dev/null 2>&1; do sleep 0.1; done
pid=$(pgrep -x kvring-aof)
sudo strace -f -qq -c -o $D/st -p $pid &
sleep 1
redis-benchmark -p 6391 -t set -n 4000 -c 50 -r 100000 -q >/dev/null
sleep 0.5; sudo pkill -INT -x strace; sleep 0.5
head -9 $D/st
kill $pid; wait
rm -rf $D
