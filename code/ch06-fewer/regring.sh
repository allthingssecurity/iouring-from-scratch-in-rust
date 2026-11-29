#!/bin/sh
# Chapter 6: is the registered ring fd really used? strace the first enters.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
O=$(realpath ../target/release/opcost)
for how in right lost; do
  echo "== register_ring_fd, the $how way: opcost nop regring 1"
  [ $how = lost ] && export REGRING_LOST=1
  strace -e trace=io_uring_register,io_uring_enter -o /tmp/ch06-st \
    "$O" nop regring 1 20000 >/dev/null
  grep -m1 io_uring_register /tmp/ch06-st
  grep -m2 io_uring_enter /tmp/ch06-st
done
