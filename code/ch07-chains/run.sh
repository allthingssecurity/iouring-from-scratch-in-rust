#!/bin/sh
# Chapter 7: the demos, the linked-timeout trace, kvring-aof's crash test,
# the AOF benchmark against Redis on both disks, and who calls fsync.
# connect-wait.sh (two minutes of waiting) is left to run by hand.
cd "$(dirname "$0")"
./demos.sh && ./ltimeout.sh && ./crash.sh
./aof-bench.sh && ./aof-bench.sh /mnt/fast
./who-syncs.sh
