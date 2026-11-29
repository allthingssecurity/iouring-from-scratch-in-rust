#!/bin/sh
# Why shardhop eventfd-blocking hangs on DEFER_TASKRUN rings: trace one
# round trip's WRITE from submit to completion (3 round trips, then the
# stop message, which never arrives; timeout ends the run).
cd "$(dirname "$0")"
T=$(pwd)/../target/release
sudo bpftrace -q -e '
  tracepoint:io_uring:io_uring_submit_req /comm == "shardhop"/ {
    printf("%-14s %d submit      %s\n", comm, tid, str(args.op_str)); }
  tracepoint:io_uring:io_uring_poll_arm {
    printf("%-14s %d poll armed  %s\n", comm, tid, str(args.op_str)); }
  tracepoint:io_uring:io_uring_task_add {
    printf("%-14s %d task_work   %s\n", comm, tid, str(args.op_str)); }
  tracepoint:io_uring:io_uring_queue_async_work {
    printf("%-14s %d to io-wq    %s\n", comm, tid, str(args.op_str)); }
  tracepoint:io_uring:io_uring_complete {
    printf("%-14s %d complete    res %d\n", comm, tid, args.res); }' \
  -c "/usr/bin/timeout 3 $T/shardhop eventfd-blocking 3 defer"
