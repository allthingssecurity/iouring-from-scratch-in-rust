#!/bin/sh
# Redis 7.0 with appendfsync always and everysec, then kvring-aof, under the
# same load: redis-benchmark, 50 clients, SET with random keys, 3 runs each.
# Every server starts on an empty log in DIR/ch07-aof (default: ~, on the
# pd-standard boot disk; /mnt/fast is a pd-balanced disk).
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
D=${1:-$HOME}/ch07-aof   # usage: aof-bench.sh [DIR]
bench() { # port requests
  ./pauses.sh redis-benchmark -p $1 -t set -n $2 -c 50 -r 100000 --csv |
    grep -v '"test"' | tr -d '"' |
    awk -F, '/pause/ {print; next} {printf "  %s/s, avg %s ms, p50 %s ms, " \
      "p99 %s ms, max %s ms\n", $2, $3, $5, $7, $8}'
}
redis() { # policy
  rm -rf $D; mkdir -p $D
  redis-server --port 6379 --dir $D --save "" --appendonly yes \
    --appendfsync $1 --daemonize no --logfile $D/redis.log &
  until redis-cli -p 6379 ping >/dev/null 2>&1; do sleep 0.1; done
}
for policy in always everysec; do
  for run in 1 2 3; do
    echo "== Redis appendfsync $policy, run $run"
    redis $policy
    if [ $policy = always ]; then bench 6379 50000; else bench 6379 200000; fi
    redis-cli -p 6379 shutdown nosave >/dev/null; wait
  done
done
for run in 1 2 3; do
  echo "== kvring-aof, run $run"
  rm -rf $D; mkdir -p $D
  ../target/release/kvring-aof 127.0.0.1:6391 $D/kvring.aof 2>/dev/null &
  until redis-cli -p 6391 ping >/dev/null 2>&1; do sleep 0.1; done
  bench 6391 4000
  kill $!; wait
done
rm -rf $D
