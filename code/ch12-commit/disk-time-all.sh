#!/bin/sh
# disk-time.sh with fsync, then fdatasync, 300 s each, on one disk.
cd "$(dirname "$0")"
./disk-time.sh ${1:-$HOME} fsync 300
./disk-time.sh ${1:-$HOME} fdatasync 300
