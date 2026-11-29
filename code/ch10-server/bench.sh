#!/bin/sh
# Runs on the server VM. For one server: 50, 500 and 5,000 connections,
# pipelining 1 and 16, SET and GET, RUNS runs each, driven by redis-benchmark
# on the client VM. Next to every run: the worst scheduling pause on this VM
# (cyclictest), the server's CPU time per request and its resident memory.
# Usage: CLIENT=10.128.0.20 ./bench.sh NAME [RUNS] [CONNS] [PIPES]
cd "$(dirname "$0")"
NAME=${1:?usage: bench.sh NAME [RUNS]}; RUNS=${2:-3}
CONNS=${3:-"50 500 5000"}; PIPES=${4:-"1 16"}
: "${CLIENT:?set CLIENT to the client VM internal IP}"
ME=$(hostname -I | awk '{print $1}')
SSH="ssh -i $HOME/.ssh/bench_ed25519 -o BatchMode=yes $CLIENT"
rm -f /tmp/kvu.log /tmp/kvrt.log
ulimit -n 65536   # 5,000 clients need 5,000 descriptors (default 1024)
. ./servers.sh
set -- $(start_server $NAME) || exit 1
PORT=$1; PID=$2
ticks() { awk '{print $14+$15}' /proc/$PID/stat; } # user+system, 1/100 s
# Per CPU: busy jiffies (user, nice, system, irq, softirq), softirq, total.
# Softirq (the network stack's receive work) is charged to whatever runs.
cpus() { awk '/^cpu[0-9]/ {b = $2+$3+$4+$7+$8; printf "%d %d %d ", b, $8,
  b+$5+$6}' /proc/stat; }
echo "== $NAME port $PORT on $(hostname), $(nproc) CPUs, $(date -u +%FT%TZ)"
for c in $CONNS; do for p in $PIPES; do
  n=$((p == 1 ? 400000 : 3000000))
  for r in $(seq 1 $RUNS); do
    sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q -D 600 >/tmp/ct.txt &
    CT=$!; sleep 0.2
    t0=$(ticks); s0=$(cpus)
    out=$($SSH "./bench-client.sh $ME $PORT $c $p $n")
    t1=$(ticks); s1=$(cpus)
    srv=$(echo "$s0 $s1" | awk '{ for (i = 0; i < 2; i++) {
      b = $(7 + 3*i) - $(1 + 3*i); si = $(8 + 3*i) - $(2 + 3*i)
      t = $(9 + 3*i) - $(3 + 3*i)
      printf "cpu%d=%.0f%%(si %.0f%%) ", i, 100*b/t, 100*si/t } }')
    sudo pkill -INT -x cyclictest; wait $CT 2>/dev/null
    ct=$(grep -o "Max: *[0-9]*" /tmp/ct.txt | awk '{print $2}')
    rss=$(awk '/VmHWM/{print $2}' /proc/$PID/status)
    echo "$out" | awk -F, -v c=$c -v p=$p -v r=$r -v ct=$ct -v rss=$rss \
      -v cpu=$((t1 - t0)) -v n=$n -v srv="$srv" '
      /^"SET"|^"GET"/ { gsub(/"/, ""); rps[$1] = $2;
        printf "c=%s P=%s run=%s %s rps=%s p50=%s p99=%s max=%s\n",
          c, p, r, $1, $2, $5, $7, $8 }
      /client_cpu_busy/ { busy = $0 }
      END { printf "c=%s P=%s run=%s server_cpu_us_per_req=%.2f " \
          "cyclictest_max_us=%s rss_peak_kib=%s %s server %s\n",
          c, p, r, cpu * 10000 / (2 * n), ct, rss, busy, srv }'
  done
done; done
stop_server $PID
[ -f /tmp/kvu.log ] && grep "^thread" /tmp/kvu.log | tail -4
true
