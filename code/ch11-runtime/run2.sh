#!/bin/sh
# Chapter 11, second session: kvring-rt with its final settings (64 accepts
# in flight, COOP_TASKRUN instead of DEFER_TASKRUN), and memory per
# connection for it and chapter 10's servers. One locked group, ~12 min.
# Usage: CLIENT=10.128.0.20 nohup ./run2.sh &
cd "$(dirname "$0")"
: "${CLIENT:?set CLIENT to the client VM internal IP}"
export CLIENT OUT=$HOME/ch11-out
flock -o $HOME/.vm.lock sh -c "./build.sh > $OUT/build2.txt 2>&1 &&
  ../ch10-server/build.sh >> $OUT/build2.txt 2>&1 &&
  ../ch10-server/run.sh --steps rt &&
  for n in rt epoll uring dragonfly-epoll; do ../ch10-server/mem.sh \$n; done \
    > $OUT/mem2.txt 2>&1; echo done-run2 >> $OUT/progress.txt"
