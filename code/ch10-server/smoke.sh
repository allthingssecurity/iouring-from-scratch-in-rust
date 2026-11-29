#!/bin/sh
# Start each kvring variant on this machine and check it answers like Redis:
# SET/GET/INCR, a pipelined batch, a value bigger than one 4 KiB receive
# buffer, and a short redis-benchmark over the loopback interface.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
T=../target/release
big=$(head -c 30000 /dev/zero | tr '\0' x)
check() { # NAME PORT
  printf "== %s: " "$1"
  redis-cli -p $2 SET k v >/dev/null; v=$(redis-cli -p $2 GET k)
  redis-cli -p $2 SET big "$big" >/dev/null
  n=$(redis-cli -p $2 GET big | wc -c)
  p=$(printf "INCR n\r\nINCR n\r\nINCR n\r\nGET n\r\n" | redis-cli -p $2 |
    tail -1)
  echo "GET k=$v, 30000-byte value: $((n - 1)) bytes, pipelined INCR x3: $p"
  redis-benchmark -p $2 -t set,get -n 100000 -c 50 -P 16 -q | tr "\r" "\n" |
    grep "per second"
}
$T/kvring-epoll 127.0.0.1:6396 & E=$!
$T/kvring-uring 127.0.0.1:6397 2>/tmp/ch10-uring.log & U=$!
sleep 1
check kvring-epoll 6396
check kvring-uring 6397
for m in --zc --zc-fixed --fixed; do
  kill $U; wait $U 2>/dev/null
  $T/kvring-uring 127.0.0.1:6397 $m 2>>/tmp/ch10-uring.log & U=$!
  sleep 1
  check "kvring-uring $m" 6397
done
kill $E $U
grep -v "^thread" /tmp/ch10-uring.log
grep "^thread" /tmp/ch10-uring.log | tail -2
