#!/bin/sh
# Runs on the server VM: plain SEND against SEND_ZC (from the reply buffer,
# and from registered buffers) for values of 64 B to 64 KiB, 50 connections,
# no pipelining. Prints rate, server CPU per request, and how many SEND_ZC
# notifications said the kernel copied after all.
# Usage: CLIENT=10.128.0.20 ./zc.sh [RUNS]
cd "$(dirname "$0")"
RUNS=${1:-3}
: "${CLIENT:?set CLIENT to the client VM internal IP}"
ME=$(hostname -I | awk '{print $1}')
SSH="ssh -i $HOME/.ssh/bench_ed25519 -o BatchMode=yes $CLIENT"
T=../target/release
echo "== zc on $(hostname), $(uname -r), $(date -u +%FT%TZ)"
for mode in plain --zc --zc-fixed; do
  for d in 64 4096 16384 65536; do
    n=$((d <= 64 ? 400000 : d <= 4096 ? 200000 : d <= 16384 ? 100000 : 40000))
    for r in $(seq 1 $RUNS); do
      flag=$mode; [ $mode = plain ] && flag=
      $T/kvring-uring 0.0.0.0:6397 -t 2 $flag >/dev/null 2>/tmp/zc.log &
      PID=$!
      sleep 0.5
      sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q -D 600 >/tmp/ct.txt &
      CT=$!; sleep 0.2
      t0=$(awk '{print $14+$15}' /proc/$PID/stat)
      out=$($SSH "./bench-client.sh $ME 6397 50 1 $n $d")
      t1=$(awk '{print $14+$15}' /proc/$PID/stat)
      sudo pkill -INT -x cyclictest; wait $CT 2>/dev/null
      kill $PID; wait $PID 2>/dev/null
      ct=$(grep -o "Max: *[0-9]*" /tmp/ct.txt | awk '{print $2}')
      zc=$(grep -o "zc_notifs: [0-9]*, zc_copied: [0-9]*" /tmp/zc.log |
        awk '{n += $2; c += $4} END {printf "zc_notifs=%d zc_copied=%d", n, c}')
      echo "$out" | awk -F, -v m=$mode -v d=$d -v r=$r -v ct=$ct -v zc="$zc" \
        -v cpu=$((t1 - t0)) -v n=$n '
        /^"SET"|^"GET"/ { gsub(/"/, ""); printf "%s d=%s run=%s %s rps=%s p50=%s\n",
          m, d, r, $1, $2, $5 }
        /client_cpu_busy/ { busy = $0 }
        END { printf "%s d=%s run=%s server_cpu_us_per_req=%.2f " \
          "cyclictest_max_us=%s %s %s\n", m, d, r, cpu * 10000 / (2 * n), ct, zc, busy }'
    done
  done
done
