#!/bin/sh
# Chapter 12, in the order the chapter uses the results. Each step takes
# minutes; run them one at a time if the VM is shared (bench.sh with all
# nine configurations takes about a quarter of an hour per disk).
# Usage: run.sh [DIR...]   (default: $HOME and /mnt/fast)
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
[ $# -gt 0 ] || set -- $HOME /mnt/fast
./disk.sh "$@"
./pgfsync.sh "$@"
./disk-long.sh "$1"
for dir in "$@"; do
  ./disk-time-all.sh $dir
  ./bench.sh $dir aof fsync fdatasync fdatasync-prealloc odsync rwf-dsync \
    none syscalls redis > bench-$(basename $dir).txt
  ./summary.sh bench-$(basename $dir).txt
done
./iowq.sh "$1"
./pg.sh "$1" 350 > pg-$(basename $1).txt && ./pgsummary.sh pg-$(basename $1).txt
