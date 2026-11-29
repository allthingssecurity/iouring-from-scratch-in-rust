# Sourced by commit.sh and getlat.sh: start one durable server on an empty
# log in $D and set PORT and PID. Every config makes each write durable
# before its reply.
#   final      kvring-final: one thread, group commit on its own ring
#   final-all  the same, but every reply waits for all earlier writes
#   final2     kvring-final with two threads, each owning half the keys
#   group      chapter 12's kvring-group (thread per client), preallocated
#   redis      Redis 7.0, appendonly yes, appendfsync always
T=$(cd "$(dirname "$0")/.." && pwd)/target/release
start() {
  rm -rf $D; mkdir -p $D
  case $1 in
  final) PORT=6405; $T/kvring-final 127.0.0.1:$PORT $D/final.aof \
      >/dev/null 2>&1 & ;;
  final-all) PORT=6405; $T/kvring-final 127.0.0.1:$PORT $D/final.aof \
      --wait-all >/dev/null 2>&1 & ;;
  final2) PORT=6405; $T/kvring-final 127.0.0.1:$PORT $D/final.aof -t 2 \
      >/dev/null 2>&1 & ;;
  group) PORT=6392; $T/kvring-group --sync fdatasync --prealloc 64 \
      127.0.0.1:$PORT $D/log >/dev/null 2>&1 & ;;
  redis) PORT=6379; redis-server --port $PORT --dir $D --save "" \
      --appendonly yes --appendfsync always --daemonize no \
      --logfile $D/redis.log >/dev/null & ;;
  esac
  PID=$!
  until redis-cli -p $PORT ping >/dev/null 2>&1; do sleep 0.1; done
}
stop() {
  if [ $1 = redis ]; then redis-cli -p $PORT shutdown nosave >/dev/null
  else kill $PID; fi
  wait $PID 2>/dev/null
}
ticks() { awk '{print $14+$15}' /proc/$PID/stat; }
