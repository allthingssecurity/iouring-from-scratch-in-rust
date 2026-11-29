#!/bin/sh
# Which of qcp-uring's SQEs does the kernel hand to io-wq worker threads?
# Counts SQEs submitted and SQEs queued for io-wq, by opcode, for one copy
# of a 64 MB file: tmpfs to tmpfs, then from the root disk (ext4, in the
# page cache) to ext4 and to /dev/null.
cd "$(dirname "$0")"
T=$(pwd)/../target/release
head -c 64M /dev/urandom > /dev/shm/qcp-src
cp /dev/shm/qcp-src ~/qcp-src
cat ~/qcp-src > /dev/null
for pair in /dev/shm/qcp-src:/dev/shm/qcp-dst ~/qcp-src:$HOME/qcp-dst \
            ~/qcp-src:/dev/null; do
  s=${pair%%:*}; d=${pair#*:}
  echo "== qcp-uring, 128 KiB blocks, $s to $d"
  sudo bpftrace -q -e '
    tracepoint:io_uring:io_uring_submit_req /comm == "qcp-uring"/ {
      @submitted[str(args.op_str)] = count(); }
    tracepoint:io_uring:io_uring_queue_async_work /comm == "qcp-uring"/ {
      @to_io_wq[str(args.op_str)] = count(); }' \
    -c "$T/qcp-uring $s $d 128 8" | grep .
  [ $d = /dev/null ] || sudo rm -f $d
done
rm -f /dev/shm/qcp-src ~/qcp-src
