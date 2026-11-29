#!/bin/sh
# Durability check: SETs through kvring-aof, kill -9, restart from the log.
# Then a torn record at the end of the log, as a crash mid-write leaves it.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
D=$HOME/ch07-crash; rm -rf $D; mkdir -p $D
start() {
  ../target/release/kvring-aof 127.0.0.1:6391 $D/kvring.aof &
  until redis-cli -p 6391 ping >/dev/null 2>&1; do sleep 0.1; done
}
start
redis-benchmark -p 6391 -t set -n 2000 -c 10 -r 1000 -q | tr "\r" "\n" |
  grep "per second"
redis-cli -p 6391 set greeting hello
echo "keys before the crash: $(redis-cli -p 6391 dbsize)"
kill -9 $!; wait 2>/dev/null
echo "log: $(stat -c %s $D/kvring.aof) bytes; the last record:"
tail -c 38 $D/kvring.aof | od -c | head -3
start
echo "keys after restart: $(redis-cli -p 6391 dbsize)," \
  "greeting = $(redis-cli -p 6391 get greeting)"
kill -9 $!; wait 2>/dev/null
printf '*3\r\n$3\r\nSET\r\n$8\r\ngre' >> $D/kvring.aof
start
echo "keys after the torn record: $(redis-cli -p 6391 dbsize)"
kill $!; wait 2>/dev/null
rm -rf $D
