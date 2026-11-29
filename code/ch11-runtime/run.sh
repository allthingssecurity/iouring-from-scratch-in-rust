#!/bin/sh
# Chapter 11's measurements, on the server VM: kvring-rt next to chapter
# 10's epoll and io_uring servers in the same session, with chapter 10's
# scripts. Groups of steps, each holding the VM lock (under ~16 minutes).
# Usage: CLIENT=10.128.0.20 nohup ./run.sh ["STEP ..." ...] &
cd "$(dirname "$0")"
: "${CLIENT:?set CLIENT to the client VM internal IP}"
export CLIENT OUT=$HOME/ch11-out; mkdir -p $OUT
[ $# -gt 0 ] || set -- "demo rt-1acc epoll uring" "rt rt-nopin mem"
for g in "$@"; do
  flock -o $HOME/.vm.lock sh -c "./build.sh > $OUT/build.txt 2>&1 &&
    ../ch10-server/build.sh >> $OUT/build.txt 2>&1 &&
    for s in $g; do case \$s in
      demo) ./demo.sh > $OUT/demo.txt 2>&1 ;;
      mem) for n in rt epoll uring; do ../ch10-server/mem.sh \$n; done \
             > $OUT/mem.txt 2>&1 ;;
      *) ../ch10-server/run.sh --steps \$s ;;
    esac; echo \"done \$s\" >> $OUT/progress.txt; done"
done
