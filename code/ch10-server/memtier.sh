#!/bin/sh
# Runs on the server VM: a second opinion from memtier_benchmark at 5,000
# connections (2 threads x 2,500), SET:GET 1:1, 64-byte values, 10 s per run.
# Usage: CLIENT=10.128.0.20 ./memtier.sh [RUNS] [SERVERS...]
cd "$(dirname "$0")"
RUNS=${1:-3}; [ $# -gt 0 ] && shift
[ $# -gt 0 ] || set -- epoll uring redis dragonfly dragonfly-epoll
: "${CLIENT:?set CLIENT to the client VM internal IP}"
ME=$(hostname -I | awk '{print $1}')
SSH="ssh -i $HOME/.ssh/bench_ed25519 -o BatchMode=yes $CLIENT"
ulimit -n 65536
. ./servers.sh
echo "== memtier on $(hostname), $(date -u +%FT%TZ)"
echo "# server P run: Totals ops/s hits/s misses/s avg_ms p50_ms p99_ms" \
  "p99.9_ms KB/s | cyclictest max"
for s in "$@"; do
  set -- $(start_server $s) || exit 1
  PORT=$1; PID=$2
  for p in 1 16; do for r in $(seq 1 $RUNS); do
    sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q -D 600 >/tmp/ct.txt &
    CT=$!; sleep 0.2
    tot=$($SSH "ulimit -n 65536; memtier_benchmark -s $ME -p $PORT \
      --protocol=redis -t 2 -c 2500 --pipeline=$p --ratio=1:1 \
      --data-size=64 --key-maximum=100000 --test-time=10 \
      --hide-histogram 2>/dev/null | grep ^Totals")
    sudo pkill -INT -x cyclictest; wait $CT 2>/dev/null
    ct=$(grep -o "Max: *[0-9]*" /tmp/ct.txt | awk '{print $2}')
    echo "$s P=$p run=$r: $tot | pause $ct us"
  done; done
  stop_server $PID
done
