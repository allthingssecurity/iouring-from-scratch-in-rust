#!/bin/sh
# Start kvring-threads, talk to it with redis-cli, then a short redis-benchmark
# next to Redis itself on the same machine. Both use the loopback interface.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
../target/release/kvring-threads 127.0.0.1:6390 2>/dev/null &
KV=$!
sudo systemctl start redis-server
sleep 1
redis-cli -p 6390 SET hello world; redis-cli -p 6390 GET hello
redis-cli -p 6390 INCR n; redis-cli -p 6390 INCR n; redis-cli -p 6390 DBSIZE
for port in 6390 6379; do
  echo "== redis-benchmark port $port (50 clients, 100000 requests)"
  redis-benchmark -p $port -t set,get -n 100000 -c 50 -q | tr "\r" "\n" |
    grep "per second"
done
kill $KV; sudo systemctl stop redis-server
