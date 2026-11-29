#!/bin/sh
# ownring's cost against rawring: 5 runs pinned to CPU 1, cyclictest on
# CPU 0 recording the VM's worst scheduling pause.
cd "$(dirname "$0")"
./build.sh || exit 1
./files.sh
for i in 1 2 3 4 5; do
  echo "== run $i ($(cut -d" " -f1-3 /proc/loadavg), busiest: $(ps -eo pcpu,comm --sort=-pcpu | sed -n 2p))"
  sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q -D 12 > /tmp/ch04-ct.txt &
  sleep 1
  taskset -c 1 ../target/release/owncost /tmp/ch04-warm.bin
  wait
  echo "cyclictest worst pause: $(grep -o 'Max: *[0-9]*' /tmp/ch04-ct.txt) us"
done
