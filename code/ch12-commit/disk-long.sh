#!/bin/sh
# Does the pd-standard disk slow down after a while (a burst running out)?
# Eight 15-second fio runs back to back, fdatasync after every 4 KiB write.
F=${1:-$HOME}/ch12-long.dat
for i in 1 2 3 4 5 6 7 8; do
  fio --name=long --filename=$F --rw=write --bs=4k --size=64m \
    --ioengine=sync --fdatasync=1 --runtime=15 --time_based |
    grep -o "IOPS=[0-9.k]*" | sed "s/^/  $((i * 15 - 15))-$((i * 15)) s: /"
done
rm -f $F
