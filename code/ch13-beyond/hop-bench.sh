#!/bin/bash
# shardhop: 5 runs of 100,000 round trips per mode, client on CPU 0 and
# shard on CPU 1, with cyclictest's worst pause on CPU 0 for each batch.
cd "$(dirname "$0")"
T=../target/release
N=${1:-100000}; RUNS=${2:-5}
ctlog=$(mktemp)
for cfg in "futex-sys plain" "msgring plain" "msgring defer" "futex plain" \
           "futex defer" "eventfd plain" "msgring-spin plain"; do
  set -- $cfg
  sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q >"$ctlog" 2>&1 &
  sleep 0.3
  ns=$(for r in $(seq $RUNS); do $T/shardhop $1 $N $2; done |
       awk '{print $6}' | tr '\n' ' ')
  sudo pkill -INT -x cyclictest
  for i in $(seq 50); do grep -q Max "$ctlog" && break; sleep 0.1; done
  max=$(grep -o "Max: *[0-9]*" "$ctlog" | awk '{print $2}')
  printf "%-13s %-5s ns per round trip: %s  (cyclictest max %s us)\n" \
    $1 $2 "$ns" "$max"
done
echo "== eventfd without EFD_NONBLOCK, 10,000 round trips"
$T/shardhop eventfd-blocking 10000 plain
rm -f "$ctlog"
