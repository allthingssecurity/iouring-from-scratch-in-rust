#!/bin/sh
# How long does one fsync take on each disk? fio writes 4 KiB blocks to a
# 64 MiB file and syncs after every write: fsync, then fdatasync, 3 runs
# of 15 seconds each. Usage: disk.sh [DIR...]  (default: ~ and /mnt/fast)
# ~ is on the 30 GB pd-standard boot disk, /mnt/fast on a 50 GB pd-balanced.
cd "$(dirname "$0")"
[ $# -gt 0 ] || set -- $HOME /mnt/fast
for dir in "$@"; do
  F=$dir/ch12-fio.dat
  for sync in fsync fdatasync; do
    for run in 1 2 3; do
      echo "== $dir: fio --$sync=1, run $run"
      ../ch07-chains/pauses.sh fio --name=$sync --filename=$F --rw=write \
        --bs=4k --size=64m --ioengine=sync --$sync=1 --runtime=15 \
        --time_based --output-format=normal |
        grep -E "IOPS=|clat \(|sync \(|50.00th|99.00th|99.90th|pause"
    done
  done
  rm -f $F
done
