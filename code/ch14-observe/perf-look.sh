#!/bin/sh
# perf and io_uring: count the tracepoints for one command, and what
# perf trace shows of it.
cd "$(dirname "$0")"
T=../target/release
D=$HOME/ch14tmp; mkdir -p $D; F=$D/ch14.dat
head -c 67108864 /dev/urandom > $F; cat $F > /dev/null
EV=io_uring:io_uring_submit_req,io_uring:io_uring_complete
EV=$EV,io_uring:io_uring_queue_async_work,io_uring:io_uring_poll_arm
echo "== perf list: $(sudo perf list 'io_uring:*' 2>/dev/null |
  grep -c 'Tracepoint event') io_uring tracepoints"
for cmd in "$T/quietread $F" "$T/quietread --sqpoll $F" \
           "$T/ucp -q 8 -b 64 $F $D/ch14.copy"; do
  echo "== perf stat -e ... $cmd"
  sudo perf stat -x, -e "$EV" $cmd 2>&1 >/dev/null |
    awk -F, '{printf "  %10s %s\n", $1, $3}'
  echo "-- the same, perf stat -a (every CPU, every process)"
  sudo perf stat -a -x, -e "$EV" $cmd 2>&1 >/dev/null |
    awk -F, '{printf "  %10s %s\n", $1, $3}'
done
echo "== perf trace -s $T/quietread $F (syscall summary)"
sudo perf trace -s $T/quietread $F 2>&1 >/dev/null | grep -E 'syscall|io_uring|read |write ' | head -8
echo "== perf trace with the tracepoints, first events"
sudo perf trace --no-syscalls -e io_uring:io_uring_submit_req \
  -e io_uring:io_uring_complete $T/quietread $F 2>&1 >/dev/null | head -6
sudo rm -f $F $D/ch14.copy # perf ran ucp as root
