#!/bin/sh
# Chapter 10's measurements, run on the server VM. Each argument is a group
# of steps that runs holding the VM lock (~/.vm.lock, the one lab/locked.sh
# takes), kept under about 15 minutes so other users of the VM get a turn
# in between. Results go to ~/ch10-out, one file per step.
# Usage: CLIENT=10.128.0.20 nohup ./run.sh ["STEP STEP ..." ...] &
#   steps: build, a server name (bench.sh), mem, zc, memtier
cd "$(dirname "$0")"
: "${CLIENT:?set CLIENT to the client VM internal IP}"
export CLIENT
OUT=${OUT:-$HOME/ch10-out}; mkdir -p $OUT
step() {
  case $1 in
  build) ./build.sh > $OUT/build.txt 2>&1 ;;
  mem) for n in threads epoll uring redis valkey dragonfly dragonfly-epoll
       do ./mem.sh $n; done > $OUT/mem.txt 2>&1 ;;
  zc) ./zc.sh > $OUT/zc.txt 2>&1 ;;
  memtier) ./memtier.sh > $OUT/memtier.txt 2>&1 ;;
  *) ./bench.sh $1 > $OUT/bench-$1.txt 2>&1 ;;
  esac
  echo "done $1 $(date -u +%T)" >> $OUT/progress.txt
}
if [ "$1" = --steps ]; then # one group, already holding the lock
  shift; for s in "$@"; do step $s; done; exit 0
fi
[ $# -gt 0 ] || set -- "build threads epoll uring" "redis valkey dragonfly" \
  "dragonfly-epoll mem" "zc memtier"
for g in "$@"; do
  flock -o $HOME/.vm.lock ./run.sh --steps $g
done
