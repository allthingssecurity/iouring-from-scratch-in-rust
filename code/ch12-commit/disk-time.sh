#!/bin/sh
# Does a sync get slower after minutes of them (a burst, then a throttle)?
# 4 KiB writes with a sync after each, on a 64 MiB file that is written and
# synced once first (so every write overwrites a block that exists), as
# back-to-back 10-second fio runs: IOPS and sync p50/p99 for each 10 s.
# Usage: disk-time.sh DIR fsync|fdatasync [SECONDS]
cd "$(dirname "$0")"
F=${1:?DIR}/ch12-time.dat; SYNC=${2:?fsync|fdatasync}; SECS=${3:-180}
dd if=/dev/zero of=$F bs=1M count=64 conv=fsync status=none
echo "== $1, --$SYNC=1, $SECS s in 10 s runs"
t=0
while [ $t -lt $SECS ]; do
  fio --name=t --filename=$F --rw=write --bs=4k --size=64m \
    --ioengine=sync --$SYNC=1 --runtime=10 --time_based |
    awk -v t=$t '
      /IOPS=/ { split($2, a, "[=,]"); iops = a[2] }
      /sync \(usec\)/ { s = 1 }
      s && /50.00th/ { gsub(/[\[\],]/, " "); p50 = $(NF - 2) }
      s && /99.00th/ { gsub(/[\[\],]/, " "); p99 = $3; s = 0 }
      END { printf "  %4d-%4d s: %5s writes/s, sync p50 %5s us, " \
            "p99 %5s us\n", t, t + 10, iops, p50, p99 }'
  t=$((t + 10))
done
rm -f $F
