#!/bin/sh
# rawring vs the io-uring crate, ns per op, 3 runs pinned to CPU 1, with
# cyclictest on CPU 0 recording the VM's worst scheduling pause.
cd "$(dirname "$0")"
./build.sh > /dev/null || exit 1
head -c 1048576 /dev/urandom > /tmp/ch03.bin
cat /tmp/ch03.bin > /dev/null # into the page cache
for i in 1 2 3; do
  echo "== run $i"
  sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q -D 25 > /tmp/ch03-ct.txt &
  sleep 1
  taskset -c 1 ../target/release/ringcost /tmp/ch03.bin
  wait
  echo "cyclictest worst pause: $(grep -o 'Max: *[0-9]*' /tmp/ch03-ct.txt) us"
done
