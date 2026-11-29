#!/bin/sh
# kvring-group: 32 clients, then the log survives a kill -9.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
D=${1:-$HOME}/ch12-smoke; rm -rf $D; mkdir -p $D
start() {
  ../target/release/kvring-group "$@" 127.0.0.1:6392 $D/log &
  until redis-cli -p 6392 ping >/dev/null 2>&1; do sleep 0.1; done
}
for mode in "--sync fdatasync" "--sync fdatasync --prealloc 64"; do
  echo "== kvring-group $mode"
  start $mode
  redis-benchmark -p 6392 -t set -n 20000 -c 32 -r 1000 -q |
    tr "\r" "\n" | grep "per second"
  redis-cli -p 6392 aofstats
  echo "keys: $(redis-cli -p 6392 dbsize)"
  kill -9 $!; wait 2>/dev/null
  start $mode
  echo "keys after kill -9 and restart: $(redis-cli -p 6392 dbsize)"
  kill $!; wait 2>/dev/null
  rm -f $D/log
done
rm -rf $D
