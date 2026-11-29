# Sourced by the benchmark scripts: start one of the servers chapter 10 and
# 11 compare, with the settings the book states, and print "PORT PID".
# Redis, Valkey and Dragonfly run as children of this shell (not as systemd
# units) so they inherit our raised file limit. Every server's stdout goes
# to /dev/null: called as $(start_server ...), a server that kept the
# substitution's pipe open would make the caller wait for it to exit.
T=$(cd "$(dirname "$0")/.." && pwd)/target/release
start_server() { # NAME
  case $1 in
  threads) P=6390; $T/kvring-threads 0.0.0.0:$P >/dev/null 2>&1 & ;;
  epoll) P=6396; $T/kvring-epoll 0.0.0.0:$P -t 2 >/dev/null 2>&1 & ;;
  uring) P=6397; $T/kvring-uring 0.0.0.0:$P -t 2 >/dev/null 2>/tmp/kvu.log & ;;
  uring-zc) P=6397; $T/kvring-uring 0.0.0.0:$P -t 2 --zc >/dev/null \
      2>/tmp/kvu.log & ;;
  rt) P=6398; $T/kvring-rt 0.0.0.0:$P -t 2 >/dev/null 2>/tmp/kvrt.log & ;;
  rt-defer) P=6398; $T/kvring-rt 0.0.0.0:$P -t 2 --defer >/dev/null \
      2>/tmp/kvrt.log & ;;
  rt-1acc) P=6398; $T/kvring-rt 0.0.0.0:$P -t 2 --defer --acceptors 1 \
      >/dev/null \
      2>/tmp/kvrt.log & ;;
  rt-nopin) P=6398; $T/kvring-rt 0.0.0.0:$P -t 2 --defer --no-pin >/dev/null \
      2>/tmp/kvrt.log & ;;
  redis) P=6379; redis-server --port $P --bind 0.0.0.0 --protected-mode no \
      --save "" --appendonly no --maxclients 10000 --logfile "" >/dev/null & ;;
  valkey) P=6380; valkey-server --port $P --bind 0.0.0.0 --protected-mode no \
      --save "" --appendonly no --maxclients 10000 --logfile "" >/dev/null & ;;
  dragonfly) P=6399; /usr/local/bin/dragonfly --port $P --bind 0.0.0.0 \
      --dbfilename "" --proactor_threads 2 --logtostderr >/dev/null \
      2>/tmp/df.log & ;;
  dragonfly-epoll) P=6399; /usr/local/bin/dragonfly --port $P --bind 0.0.0.0 \
      --dbfilename "" --proactor_threads 2 --force_epoll \
      --logtostderr >/dev/null 2>/tmp/df.log & ;;
  *) echo "unknown server $1" >&2; return 1 ;;
  esac
  PID=$!
  for i in $(seq 1 50); do
    redis-cli -p $P PING 2>/dev/null | grep -q PONG && break; sleep 0.2
  done
  echo "$P $PID"
}
stop_server() { # PID: started inside $(...), the server is not our child,
  # so "wait" returns at once; wait until it has really gone, or the next
  # server on the same port (Dragonfly after Dragonfly) fails to bind.
  kill $1 2>/dev/null
  while kill -0 $1 2>/dev/null; do sleep 0.1; done
}
