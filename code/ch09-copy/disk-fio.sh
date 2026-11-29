#!/bin/sh
# What the disk itself can do, before any database or copier runs on it:
# sequential reads (1 MiB) and random 4 KiB reads at queue depth 1 and 32,
# with three fio engines. O_DIRECT, so the page cache is out of the picture.
# Usage: ./disk-fio.sh DIR [runs] [seconds per test] [qd1]
#   qd1: only the random 4 KiB reads at depth 1, the row that moves most
DIR=${1:?usage: disk-fio.sh DIR [runs] [secs] [qd1]}; RUNS=${2:-3}
SECS=${3:-15}; ONLY=$4; NT=10; [ "$ONLY" = qd1 ] && NT=3
F=$DIR/fio.dat
mkdir -p "$DIR"
# the disk under DIR (sda for the boot disk's partition, sdb for /mnt/fast)
P=$(readlink -f /sys/dev/block/$(findmnt -no MAJ:MIN -T "$DIR" | tr -d " "))
[ -f "$P/partition" ] && P=$(dirname "$P")
DEV=$(basename "$P")
[ -f "$F" ] || fio --name=fill --filename="$F" --size=2G --rw=write \
  --bs=1M --direct=1 --ioengine=libaio --iodepth=8 >/dev/null
Q=/sys/block/$DEV/queue
echo "# $DIR on $DEV: scheduler $(cat $Q/scheduler)," \
  "max request $(cat $Q/max_sectors_kb) KiB," \
  "device queue depth $(cat /sys/block/$DEV/device/queue_depth)"
t() { # name engine rw bs iodepth numjobs
  fio --name="$1" --filename="$F" --ioengine="$2" --rw="$3" --bs="$4" \
    --iodepth="$5" --numjobs="$6" --group_reporting --direct=1 \
    --time_based --runtime="$SECS" --ramp_time=2 --size=2G \
    --output-format=json 2>/dev/null |
  sed -n '/^{/,$p' | # psync at depth 8 prints a note before the JSON
  jq -r '.jobs[0].read | [.bw_bytes/1e6, .iops,
    .clat_ns.percentile["50.000000"]/1000,
    .clat_ns.percentile["99.000000"]/1000] | @tsv' |
  awk -v n="$1" -v e="$2" -v q="$5x$6" \
    '{printf "%-6s %-9s %-5s %7.1f %8.0f %8.0f %8.0f\n", n, e, q, $1, $2, $3, $4}'
}
for r in $(seq 1 "$RUNS"); do
  echo "== run $r"
  sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q -D $((SECS * NT + 30)) \
    > /tmp/ch09-cyc.txt 2>&1 &
  echo "test   engine    QDxN     MB/s     IOPS   p50 us   p99 us"
  for e in psync libaio io_uring; do
    [ "$ONLY" = qd1 ] || t seq "$e" read 1M 8 1
    t rand "$e" randread 4k 1 1
    [ "$ONLY" = qd1 ] || t rand "$e" randread 4k 32 1
  done
  [ "$ONLY" = qd1 ] || t rand psync randread 4k 1 32
  wait
  echo "cyclictest max pause: $(grep -o 'Max: *[0-9]*' /tmp/ch09-cyc.txt) us"
done
