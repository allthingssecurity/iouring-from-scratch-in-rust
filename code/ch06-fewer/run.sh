#!/bin/sh
# Chapter 6: ns per operation for each way of driving a ring, 3 runs each.
# The benchmark runs on CPU 1; cyclictest (and the SQPOLL thread) on CPU 0.
cd "$(dirname "$0")"
./build.sh >/dev/null || exit 1
O=$(realpath ../target/release/opcost)
. ./measure.sh
for w in ${WORKS:-nop read echo armed}; do
  for b in 1 32; do
    for s in syscall ring files bufs regring coop single defer sqpoll; do
      [ $s = syscall ] && [ $b != 1 ] && continue # no batching without a ring
      [ $w = nop ] && { [ $s = files ] || [ $s = bufs ]; } && continue
      # 7.0 has no fixed-buffer recv; armed needs a ring (its recvs wait)
      [ $s = bufs ] && [ $w != read ] && [ $w != nop ] && continue
      [ $s = syscall ] && [ $w = armed ] && continue
      for r in 1 2 3; do measure taskset -c 1 "$O" $w $s $b; done
    done
  done
done
