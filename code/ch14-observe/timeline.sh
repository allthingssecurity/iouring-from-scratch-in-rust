#!/bin/sh
# Trace io_uring requests of one process (0: all) for some seconds, then
# print the timeline and the summary.
# Usage: ./timeline.sh PID SECONDS [uringtl options]
cd "$(dirname "$0")"
PID=$1; SECS=$2; shift 2
# A big perf buffer per CPU: a busy server makes 100,000 CQEs a second.
sudo BPFTRACE_PERF_RB_PAGES=4096 BPFTRACE_MAX_MAP_KEYS=65536 \
  bpftrace uringtl.bt "$PID" "$SECS" > /tmp/ch14-tl.txt 2>&1
cp /tmp/ch14-tl.txt /tmp/ch14-tl-$PID.txt # keep each run's raw trace
../target/release/uringtl "$@" /tmp/ch14-tl.txt
