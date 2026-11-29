#!/bin/sh
# Runs on the client VM: one redis-benchmark run, plus how busy this
# machine's CPUs were (all, then each), so a client that is the bottleneck
# shows.
# Usage: bench-client.sh HOST PORT CLIENTS PIPELINE REQUESTS [VALUE_BYTES]
ulimit -n 65536
cpu() { # busy and total jiffies: all CPUs, then each
  awk '/^cpu/ {b = $2+$3+$4+$7+$8; printf "%d %d ", b, b+$5+$6}' /proc/stat; }
a=$(cpu)
redis-benchmark -h $1 -p $2 -c $3 -P $4 -n $5 -t set,get -r 100000 -d ${6:-64} \
  --threads 2 --csv 2>&1 | grep -v '^"test"'
b=$(cpu)
echo "$a $b" | awk '{ h = NF / 2
  printf "client_cpu_busy %.0f%%", 100*($(h+1)-$1)/($(h+2)-$2)
  for (i = 3; i < h; i += 2)
    printf " c%d=%.0f%%", (i-3)/2, 100*($(h+i)-$i)/($(h+i+1)-$(i+1))
  printf "\n" }'
