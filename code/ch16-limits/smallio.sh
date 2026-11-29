#!/bin/sh
# Cached 4 KiB reads and 64-byte writes on one file: pread/pwrite against
# io_uring at queue depth 1 and with 32 SQEs per enter. Pinned to CPU 1;
# cyclictest on CPU 0 records the worst pause of each run.
# Usage: ./smallio.sh [RUNS]
cd "$(dirname "$0")"
. ../ch02-lab/pause.sh
RUNS=${1:-5}
./build.sh >/dev/null || exit 1
echo "# $(hostname -s), $(nproc) vCPUs, kernel $(uname -r), $(date -u +%F)"
T=../target/release
F=/var/tmp/ch16-256m.bin
[ -f $F ] || head -c 268435456 /dev/urandom > $F
cat $F > /dev/null # into the page cache
echo "filesystems: $(stat -f -c %T /var/tmp) for /var/tmp," \
  "$(stat -f -c %T /dev/shm) for /dev/shm"
for i in $(seq 1 $RUNS); do
  pause_start
  taskset -c 1 $T/smallio read $F 200000
  echo "  pause $(pause_stop)"
done
for dir in /var/tmp /dev/shm; do
  for i in $(seq 1 $RUNS); do
    pause_start
    taskset -c 1 $T/smallio write $dir/ch16-small.out 100000
    echo "  pause $(pause_stop)"
  done
  rm -f $dir/ch16-small.out
done
