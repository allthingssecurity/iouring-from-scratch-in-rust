#!/bin/sh
# strace's whole table, not only the busiest five, for quietread with and
# without SQPOLL, alternating, RUNS times each: does io_uring_enter go away?
# Usage: ./strace-full.sh [runs]
cd "$(dirname "$0")"
T=../target/release
D=$HOME/ch14tmp; mkdir -p $D; F=$D/ch14.dat
head -c 67108864 /dev/urandom > $F
cat $F > /dev/null # from the page cache: we count calls, not disk time
for r in $(seq 1 "${1:-3}"); do
  for opt in "" --sqpoll; do
    echo "== run $r: strace -f -c -S calls quietread $opt"
    strace -f -c -S calls -o /tmp/ch14-strace $T/quietread $opt $F
    cat /tmp/ch14-strace
  done
done
echo "== the io_uring calls of one SQPOLL run, with their arguments"
strace -f -e trace=io_uring_setup,io_uring_enter $T/quietread --sqpoll $F
rm -f $F /tmp/ch14-strace
