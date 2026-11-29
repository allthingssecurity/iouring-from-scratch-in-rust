#!/bin/sh
# SET throughput and latency with a durable log, at 1, 8, 32 and 128
# clients, 3 runs each, every run on a fresh, empty log in DIR. The configs
# are interleaved (run 1 of all of them, then run 2...), so a drift in the
# VM's speed during the session hits every config alike.
# Usage: bench.sh DIR CONFIG...
#   aof                 chapter 7's kvring-aof: one write + fsync per SET
#   fsync fdatasync odsync rwf-dsync none
#                       kvring-group with that way of syncing
#   syscalls            kvring-group, pwrite() + fdatasync() without io_uring
#   fdatasync-prealloc  kvring-group, fdatasync, log preallocated (64 MiB)
#   redis               Redis 7.0, appendonly yes, appendfsync always
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
DIR=${1:?usage: bench.sh DIR CONFIG...}; shift
D=$DIR/ch12-bench; T=../target/release
start() { # config -> sets PORT, starts the server on an empty log
  rm -rf $D; mkdir -p $D
  case $1 in
    aof) PORT=6391; $T/kvring-aof 127.0.0.1:$PORT $D/log 2>/dev/null & ;;
    redis) PORT=6379
      redis-server --port $PORT --dir $D --save "" --appendonly yes \
        --appendfsync always --daemonize no --logfile $D/redis.log & ;;
    fdatasync-prealloc) PORT=6392
      $T/kvring-group --sync fdatasync --prealloc 64 127.0.0.1:$PORT \
        $D/log 2>/dev/null & ;;
    *) PORT=6392
      $T/kvring-group --sync $1 127.0.0.1:$PORT $D/log 2>/dev/null & ;;
  esac
  until redis-cli -p $PORT ping >/dev/null 2>&1; do sleep 0.1; done
}
requests() { # config clients -> a run of a few seconds
  case $1 in
    aof) echo 2000 ;;
    none) echo 100000 ;;
    *) case $2 in 1) echo 2000;; 8) echo 10000;; 32) echo 30000;;
                  *) echo 60000;; esac ;;
  esac
}
for run in 1 2 3; do
  for c in 1 8 32 128; do
    for cfg in "$@"; do
      start $cfg
      n=$(requests $cfg $c)
      res=$(../ch07-chains/pauses.sh redis-benchmark -p $PORT -t set \
        -n $n -c $c -r 100000 --csv | grep -v '"test"' | tr -d '"')
      st=$(redis-cli -p $PORT aofstats 2>/dev/null)
      echo "$res" | awk -F, -v cfg=$cfg -v c=$c -v run=$run -v st="$st" '
        /pause/ { p = $0; sub(/.*run: /, "", p); next }
        { line = sprintf("%-18s c=%-3d run %d: %9s SET/s, p50 %7s ms," \
            " p99 %7s ms, max %7s ms", cfg, c, run, $2, $5, $7, $8) }
        END { split(st, a, " ")
              if (a[1] == "commits" && a[2] > 0)
                line = line sprintf(", %.1f per commit", a[4] / a[2])
              print line ", pause " p }'
      if [ $cfg = redis ]; then redis-cli -p $PORT shutdown nosave >/dev/null
      else kill $!; fi
      wait
    done
  done
done
rm -rf $D
