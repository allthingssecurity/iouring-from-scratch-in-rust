#!/bin/bash
# Copy a file from the page cache with every version, pinned to CPU 1, while
# cyclictest watches CPU 0 for pauses. Three workloads:
#   to /dev/null, 4 KiB blocks:   ns per block (one read and one write)
#   to /dev/null, 128 KiB blocks: MB/s
#   to a new file on ext4, 128 KiB blocks: MB/s (the writes go to io-wq)
# First the time to start, copy 4 KiB and exit, which is taken off the rest.
# Usage: [DIR=dir] bench.sh [MB] [RUNS]   (defaults: home, 256 MB, 5 runs)
cd "$(dirname "$0")"
T=../target/release
MB=${1:-256}; RUNS=${2:-5}; QD=8
ALL="cp qcp-sync qcp-uring qcp-rustix qcp-c qcp-tokio qcp-monoio qcp-compio"
D=${DIR:-$HOME}
src=$D/qcp-src; tiny=$D/qcp-tiny; ctlog=$(mktemp)
head -c ${MB}M /dev/urandom > $src
head -c 4096 /dev/urandom > $tiny
cat $src > /dev/null # into the page cache

ct_start() {
  sudo cyclictest -m -p 99 -t 1 -a 0 -i 1000 -q >"$ctlog" 2>&1 &
  CT=$!; sleep 0.3
}
ct_stop() { # cyclictest prints its summary when interrupted
  sudo pkill -INT -x cyclictest
  for i in $(seq 50); do grep -q Max "$ctlog" && break; sleep 0.1; done
  grep -o "Max: *[0-9]*" "$ctlog" | awk '{print $2}'
}
# Run one copy and print its wall time in microseconds, less the time the
# program takes to start, copy 4 KiB and exit (measured first, in START).
# PROG may carry a queue depth: qcp-uring@1.
copy() { # prog src dst block_kib
  local p=${1%@*} qd=$QD
  [ $p = $1 ] || qd=${1#*@}
  [ $3 = /dev/null ] || rm -f $3
  local t0=$EPOCHREALTIME
  if [ $p = cp ]; then taskset -c 1 cp $2 $3
  else taskset -c 1 $T/$p $2 $3 $4 $qd; fi
  local t1=$EPOCHREALTIME
  echo $(( ${t1/./} - ${t0/./} - ${START[$1]:-0} ))
}
median() { sort -n | sed -n 11p; } # of 21

workload() { # title dst block_kib programs...
  local title=$1 dst=$2 bs=$3; shift 3
  declare -A res=()
  for p in "$@"; do copy $p $src $dst $bs >/dev/null; done # warm up
  ct_start
  for r in $(seq $RUNS); do # interleaved, so a slow moment hits all
    for p in "$@"; do res[$p]+="$(copy $p $src $dst $bs) "; done
  done
  local pause=$(ct_stop)
  echo "== $title"
  for p in "$@"; do
    printf "%-12s" $p
    for us in ${res[$p]}; do
      if [ $bs = 4 ]; then printf " %6.0f" $(echo "$us*1000/($MB*256)" | bc -l)
      else printf " %6.0f" $(echo "$MB*1048576/$us" | bc -l); fi
    done
    echo
  done
  echo "cyclictest worst pause on CPU 0: $pause us"
}

echo "# $MB MB file in $D (page cache), QD $QD, $RUNS runs, taskset -c 1"
declare -A START=()
echo "== start, copy 4 KiB to /dev/null, exit: median of 21 runs, us"
for p in $ALL qcp-uring@1; do
  START[$p]=$(for i in $(seq 21); do copy $p $tiny /dev/null 4; done | median)
  printf "%-11s %6d\n" $p ${START[$p]}
done
t=$(for i in $(seq 21); do
  t0=$EPOCHREALTIME; taskset -c 1 /bin/true; t1=$EPOCHREALTIME
  echo $(( ${t1/./} - ${t0/./} ))
done | median)
printf "%-11s %6d   (for scale)\n" /bin/true $t
echo "(the times below have each program's start time taken off)"
workload "to /dev/null, 4 KiB blocks: ns per block" /dev/null 4 ${ALL#cp }
workload "to /dev/null, 128 KiB blocks: MB/s" /dev/null 128 $ALL \
  qcp-uring@1
workload "to a file in $D, 128 KiB blocks: MB/s" $D/qcp-dst 128 $ALL
rm -f $D/qcp-dst

rm -f $src $tiny "$ctlog"
